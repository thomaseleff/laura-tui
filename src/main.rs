//! `laura` — the terminal front-end that drives the engine ([`laura`] the library).
//!
//! Two modules split by concern: [`tui`] is the draw loop and its widgets (it hosts the workspace,
//! renders panes, routes input); [`keys`] turns a key event into the bytes a child expects on
//! stdin. `main` here is just args + dispatch: with no subcommand it hosts the web app (`--tui`: the
//! TUI), otherwise
//! it sends one request to the current workspace's socket and prints the reply. Nothing in the engine
//! depends on this crate.

mod keys;
mod mouse;
mod tui;

use std::io::IsTerminal;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use ratatui::crossterm::event::{DisableMouseCapture, EnableMouseCapture};
// Bracketed paste is a no-op stub on Windows (crossterm #962) that can taint pasted Enter events, so
// we only enable it on Unix and detect paste bursts manually on Windows (see tui::coalesce_paste_burst).
#[cfg(not(windows))]
use ratatui::crossterm::event::{DisableBracketedPaste, EnableBracketedPaste};
use ratatui::crossterm::execute;

use laura::protocol::{self, Dir, Message, PaneId, Response, Side};

/// Laura is a runtime for pair-programming with your coding agent. You run your agent and your
/// local apps inside Laura, and work together in a shared workspace, in your browser or your
/// terminal.
///
/// Agents: install the skill — `claude plugin marketplace add thomaseleff/laura-tui`.
///
/// Docs: https://thomaseleff.github.io/laura-tui/llms.txt
#[derive(Parser)]
#[command(
    version,
    about,
    args_conflicts_with_subcommands = true,
    after_help = "Experimental features (opt-in: set the variable before starting Laura; `laura ready` lists the ones on):\n  LAURA_EXPERIMENTAL_EDITOR=1  Editor panes: `laura open --edit <path>` runs Neovim in a pane (needs nvim on PATH)

Environment:
  LAURA_BROWSER=<path>         The Chrome or Edge that browser panes run and that Laura opens the workspace in (default: the installed one)
  LAURA_LOG=<filter>           Write Laura's log, for example LAURA_LOG=debug, or 1 (default: no log)
  LAURA_LOG_DIR=<path>         The folder of Laura's log (default: ~/.laura/logs)"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Cmd>,
    /// Program to host in the workspace (after `--`); defaults to your shell.
    #[arg(last = true)]
    program: Vec<String>,
    /// Show the workspace in a web browser (the default).
    #[arg(long)]
    web: bool,
    /// Show the workspace in the terminal instead of a web browser.
    #[arg(long, conflicts_with = "web")]
    tui: bool,
    /// Run the Laura server: one address that lists the workspaces and starts new ones.
    #[arg(long, conflicts_with_all = ["web", "tui"])]
    serve: bool,
    /// Open the Laura server in a web browser, and start it when it does not run.
    #[arg(long, requires = "serve")]
    open: bool,
    /// The port to listen on; `0` picks a free port (default: a free port, or 1989 with `--serve`).
    #[arg(long, conflicts_with = "tui")]
    port: Option<u16>,
    /// Write the Laura icon for this computer.
    #[arg(long, conflicts_with_all = ["web", "tui", "serve", "port"])]
    shortcut: bool,
}

#[derive(Subcommand)]
enum Cmd {
    /// Open a file, or an http(s) URL in a browser pane, in a new pane. Prints the new pane id.
    Open {
        /// A file, or an `http://` / `https://` URL (browser pane).
        path: String,
        /// Pane to split (default: the focused pane, or the first other pane while the shell has
        /// the focus).
        #[arg(long)]
        split: Option<PaneId>,
        /// Split orientation: `h` side-by-side, `v` stacked (default: inferred).
        #[arg(long, value_enum)]
        dir: Option<Dir>,
        /// Percent of the split given to the new pane, 1..=99 (default: inferred).
        #[arg(long)]
        ratio: Option<u16>,
        /// Which side the new pane lands on (default: inferred).
        #[arg(long, value_enum)]
        side: Option<Side>,
        /// Don't move focus into the pane. Without it, the focus stays in the shell while the
        /// shell has it and the user sees it.
        #[arg(long)]
        no_focus: bool,
        /// Autoscroll: keep the newest line in view as the file grows.
        #[arg(long)]
        follow: bool,
        /// Print the would-be overflow report without opening anything.
        #[arg(long)]
        dry_run: bool,
        /// Highlight a line range once open, e.g. `--highlight 40 52` (end defaults to start).
        #[arg(long, num_args = 1..=2, value_names = ["START", "END"])]
        highlight: Option<Vec<u32>>,
        /// Open straight into the inline diff view (vs git HEAD).
        #[arg(long)]
        diff: bool,
        /// Replace this pane's content in place (no new split). Ignores --split/--dir/--ratio/--side.
        #[arg(long, conflicts_with_all = ["split", "dir", "ratio", "side"])]
        panel: Option<PaneId>,
        /// Edit in Neovim (experimental: needs LAURA_EXPERIMENTAL_EDITOR=1 and nvim on PATH)
        #[arg(long)]
        edit: bool,
    },
    /// Close a pane (default: the focused one). `--all` returns to shell-only.
    Close {
        /// Pane id to close (default: the focused pane).
        id: Option<PaneId>,
        #[arg(long)]
        all: bool,
    },
    /// Focus a pane by id.
    Focus { id: PaneId },
    /// Highlight a line range in a pane, or an element in a browser pane, and scroll it into view; `--off` clears it.
    Highlight {
        /// First line to highlight (1-based), or a browser pane's CSS selector.
        #[arg(required_unless_present = "off", value_name = "START|SELECTOR")]
        start: Option<String>,
        /// Last line (default: same as start).
        end: Option<u32>,
        /// Clear the pane's highlight (default: set).
        #[arg(long)]
        off: bool,
        /// Pane to highlight (default: the focused pane).
        #[arg(long)]
        pane: Option<PaneId>,
    },
    /// Toggle the inline diff view (vs git HEAD) on a pane; `--off` turns it off.
    Diff {
        /// Pane to toggle (default: the focused pane).
        #[arg(long)]
        pane: Option<PaneId>,
        /// Turn the diff view off (default: toggle).
        #[arg(long)]
        off: bool,
    },
    /// Write to a line's thread, or an element's in a browser pane: start a thread or reply on it.
    Comment {
        /// 1-based source line the thread hangs on, or a browser pane's CSS selector.
        #[arg(value_name = "LINE|SELECTOR")]
        target: String,
        /// Comment body — starts a thread or appends a reply.
        #[arg(allow_hyphen_values = true)]
        body: String,
        /// Attribute the comment to this author (default: the session's `ready --agent` name, else `agent`).
        #[arg(long)]
        author: Option<String>,
        /// Pane to comment on (default: the focused pane).
        #[arg(long)]
        pane: Option<PaneId>,
    },
    /// Print the current layout tree + per-pane rects & overflow (JSON).
    Layout,
    /// Mark this workspace as hosting an agent (enables inline review submission). Prints the journal path, the experimental features on, and the layout (JSON).
    Ready {
        /// Name the journal session (default: `laura-<pid>-<nonce>-<n>`).
        #[arg(long)]
        session: Option<String>,
        /// Attribute journal events to this agent name, and name the shell after it.
        #[arg(long)]
        agent: Option<String>,
        /// Label the session in a few words in sentence case, such as "Flat elevation profile".
        #[arg(long)]
        title: Option<String>,
    },
    /// Append a feedback signal (layout/render quality, a missing tool) to the journal.
    Feedback {
        /// Positive signal.
        #[arg(long, conflicts_with = "negative")]
        positive: bool,
        /// Negative signal.
        #[arg(long)]
        negative: bool,
        /// Free-text body.
        #[arg(allow_hyphen_values = true)]
        body: Option<String>,
    },
    /// Say something to the user: Laura shows it in the shell button.
    /// Usage: `laura say "Done: the tests pass."`, or pipe the text in.
    Say {
        /// The text, in markdown (default: piped stdin).
        #[arg(allow_hyphen_values = true)]
        body: Option<String>,
    },
    /// Print journaled events across sessions (NDJSON, oldest first). Works outside a workspace.
    Journal {
        /// Match a top-level field, e.g. `type=feedback sentiment=+`. Repeat a field to match any of its values.
        #[arg(value_name = "FIELD=VALUE", value_parser = parse_filter)]
        filters: Vec<(String, String)>,
        /// Only events newer than this: `30m`, `24h`, `7d`.
        #[arg(long, value_parser = parse_since)]
        since: Option<u64>,
        /// Print the newest N matches; `-n 0` prints only the match count.
        #[arg(short = 'n', value_name = "N", default_value_t = 50)]
        limit: usize,
    },
    /// Spool piped stdin to an internal file and show it in a live, autoscrolling pane.
    /// Usage: `some-cmd | laura tail --follow`.
    Tail {
        /// Pane title (also names the spool file).
        #[arg(long)]
        title: Option<String>,
        /// Autoscroll to the newest line as output arrives.
        #[arg(long)]
        follow: bool,
        /// Pane to split (default: the focused pane, or the first other pane while the shell has
        /// the focus).
        #[arg(long)]
        split: Option<PaneId>,
        /// Split orientation: `h` side-by-side, `v` stacked.
        #[arg(long, value_enum, default_value_t = Dir::Horizontal)]
        dir: Dir,
        /// Percent of the split given to the new pane (1..=99).
        #[arg(long, default_value_t = 50)]
        ratio: u16,
    },
    /// Report a Claude Code hook to the workspace (the laura plugin's hooks run it).
    Hook,
}

/// A file pane's line (all digits), else a browser pane's CSS selector: no selector is all digits.
fn line_or_selector(s: String) -> Result<(Option<u32>, Option<String>)> {
    if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
        let line = s
            .parse()
            .with_context(|| format!("invalid line number: {s}"))?;
        return Ok((Some(line), None));
    }
    Ok((None, Some(s)))
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    laura::log::init(matches!(cli.command, Some(Cmd::Hook)).then_some(HOOK_LOG));
    match cli.command {
        Some(Cmd::Open {
            path,
            split,
            dir,
            ratio,
            side,
            no_focus,
            follow,
            dry_run,
            highlight,
            diff,
            panel,
            edit,
        }) => {
            // Absolutize against the caller's cwd, not the server's. `absolute` (not
            // `canonicalize`) touches no filesystem, so a missing file still surfaces its error.
            // A URL stays as typed.
            let path = if laura::browser::is_url(&path) {
                path
            } else {
                std::path::absolute(&path)?.to_string_lossy().into_owned()
            };
            // clap enforces 1..=2 values; `[start]` → single line, `[start, end]` → range.
            let highlight = highlight.map(|v| (v[0], *v.get(1).unwrap_or(&v[0])));
            client_request(Message::Open {
                path,
                split,
                dir,
                ratio,
                side,
                focus: !no_focus,
                follow,
                tail: false,
                dry_run,
                highlight,
                diff,
                panel,
                edit,
            })
        }
        Some(Cmd::Close { id, all }) => client_request(Message::Close { pane: id, all }),
        Some(Cmd::Focus { id }) => client_request(Message::Focus { pane: id }),
        Some(Cmd::Highlight {
            start,
            end,
            off,
            pane,
        }) => {
            let (mut range, mut selector) = (None, None);
            if !off {
                // `required_unless_present = "off"` makes bare `highlight` a clap error, so a
                // missing `start` here is an unreachable invariant, not runtime input.
                let start = start.expect("clap requires start unless --off");
                match line_or_selector(start)? {
                    (Some(s), _) => range = Some((s, end.unwrap_or(s))),
                    (_, Some(_)) if end.is_some() => bail!("a selector takes no end line"),
                    (_, sel) => selector = sel,
                }
            }
            client_request(Message::Highlight {
                pane,
                range,
                selector,
            })
        }
        Some(Cmd::Diff { pane, off }) => client_request(Message::DiffView {
            pane,
            on: off.then_some(false), // --off sets off; otherwise toggle
        }),
        Some(Cmd::Comment {
            target,
            body,
            author,
            pane,
        }) => {
            let (line, selector) = line_or_selector(target)?;
            client_request(Message::Comment {
                pane,
                line,
                selector,
                body: Some(body),
                author,
            })
        }
        Some(Cmd::Layout) => client_request(Message::Layout),
        Some(Cmd::Ready {
            session,
            agent,
            title,
        }) => client_request(Message::Ready {
            session,
            agent,
            title,
        }),
        Some(Cmd::Feedback {
            positive,
            negative,
            body,
        }) => {
            let sentiment = match (positive, negative) {
                (true, _) => "+",
                (_, true) => "-",
                _ => bail!("pass --positive or --negative"),
            };
            client_request(Message::Feedback {
                sentiment: sentiment.into(),
                body,
            })
        }
        Some(Cmd::Say { body }) => client_request(Message::Say {
            body: say_body(body)?,
        }),
        Some(Cmd::Journal {
            filters,
            since,
            limit,
        }) => {
            use std::io::Write;
            let events = laura::journal::read_events(&filters, since);
            let skip = events.len().saturating_sub(limit);
            if skip > 0 {
                eprintln!(
                    "showing {limit} of {} events; pass -n for more",
                    events.len()
                );
            }
            let mut out = std::io::stdout().lock();
            for v in &events[skip..] {
                if writeln!(out, "{v}").is_err() {
                    break; // reader closed the pipe
                }
            }
            Ok(())
        }
        Some(Cmd::Tail {
            title,
            follow,
            split,
            dir,
            ratio,
        }) => tail(title, follow, split, dir, ratio),
        Some(Cmd::Hook) => {
            hook();
            Ok(())
        }
        None if cli.tui => {
            let mut terminal = ratatui::init();
            abort_unguarded();
            // Capture the wheel so panes scroll and drags select; bracketed paste keeps a pasted
            // multi-line block one unit instead of a submit per newline. An error on any of these
            // four: the terminal lacks the mode, and the TUI works without it.
            let _ = execute!(std::io::stdout(), EnableMouseCapture);
            #[cfg(not(windows))]
            let _ = execute!(std::io::stdout(), EnableBracketedPaste);
            let result = tui::run(&mut terminal, cli.program);
            let _ = execute!(std::io::stdout(), DisableMouseCapture);
            #[cfg(not(windows))]
            let _ = execute!(std::io::stdout(), DisableBracketedPaste);
            ratatui::restore();
            result
        }
        None if cli.serve => {
            if !cli.program.is_empty() {
                bail!(
                    "--serve takes no program: start a workspace with a program on the Laura server's page"
                );
            }
            laura::serve::run(cli.port.unwrap_or(laura::serve::DEFAULT_PORT), cli.open)
        }
        None if cli.shortcut => {
            if !cli.program.is_empty() {
                bail!("--shortcut takes no program");
            }
            laura::shortcut::write()
        }
        None => web(cli.program, cli.port.unwrap_or(0)),
    }
}

/// Keep a caught render panic quiet; any other panic still ends Laura, as `panic = "abort"` did.
fn abort_unguarded() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |i| {
        if !laura::render::in_guard() {
            prev(i);
            std::process::abort();
        }
    }));
}

/// `laura` (or `laura --web`): host the workspace with no terminal UI until the shell exits with
/// no unsaved Neovim edits, or the user quits in the browser. `Ctrl+C` here skips `Tab`'s `Drop`
/// and the unsaved-edits check, as closing the TUI's terminal does.
/// ponytail: no signal handler; add one if leftover spools or lost Neovim edits get reported.
fn web(program: Vec<String>, port: u16) -> Result<()> {
    abort_unguarded();
    let mut web = laura::web::WebServer::bind(port)?;
    let area = laura::web::DEFAULT_AREA;
    let mut tab = tui::spawn_tab(&program, area.height, area.width, true)?;
    // After the program starts, so a program that Laura can't start leaves no record.
    let shown = if program.is_empty() {
        "shell".to_string()
    } else {
        program.join(" ")
    };
    let record = |web: &laura::web::WebServer, title: Option<&str>, status| {
        if let Err(e) = web.register(title, status, &shown) {
            eprintln!("couldn't write the workspace's record: {e}");
        }
    };
    let idle = laura::tab::Status::Idle;
    record(&web, None, idle);
    web.watch();
    let (mut title, mut status, mut visited) = (None, idle, web.visited());
    // The label goes to stderr, so stdout stays the URL alone for scripts.
    eprintln!("Open this URL in a web browser:");
    println!("{}", web.url());
    // From a pipe (a script or a test), the caller opens the URL itself.
    if std::io::stdout().is_terminal() {
        let opener = laura::platform::opener();
        if let Err(e) = web
            .open_page(&opener.dir)
            .and_then(|p| opener.open(&p).map_err(Into::into))
        {
            laura::platform::no_browser(e);
        }
    }
    let mut told = false;
    loop {
        let area = web.area().unwrap_or(laura::web::DEFAULT_AREA);
        let changed = tab.drain(area);
        tab.tick(area);
        let quit = !web.sync(&mut tab, changed);
        if quit || tab.shell_done() {
            break;
        }
        if tab.title != title || tab.status() != status || web.visited() != visited {
            (title, status, visited) = (tab.title.clone(), tab.status(), web.visited());
            record(&web, title.as_deref(), status);
        }
        // Past `shell_done`, an exited shell means unsaved edits: tell a user with no browser open.
        if tab.pty.has_exited() && !told {
            told = true;
            eprintln!("{}", laura::tab::SHELL_EXITED.trim_end());
        }
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
    web.unregister();
    web.close();
    Ok(())
}

/// `laura say`'s text: the argument, else piped stdin, without the trailing newline.
fn say_body(body: Option<String>) -> Result<String> {
    let body = match body {
        Some(b) => b,
        None if !std::io::stdin().is_terminal() => std::io::read_to_string(std::io::stdin())?,
        None => String::new(),
    };
    Ok(body.trim_end_matches(['\r', '\n']).to_string())
}

/// What `laura hook` prints when the workspace starts the chat's session after a context clear:
/// Claude Code adds a `SessionStart` hook's output to the new chat, which has no skill yet.
const CLEARED: &str = "This chat runs in a Laura workspace. After the clear, Laura ran laura ready \
for this chat: a new journal, and the laura plugin's hooks. Load the laura skill \
before you use a laura command. This is what laura ready printed for this chat:";

/// The target of `laura hook`'s events, which its log needs in `LAURA_LOG`: Claude Code runs
/// `laura hook` at each tool use, and a log file for each would fill the folder (#337).
const HOOK_LOG: &str = "laura::hook";

/// `laura hook`: the hook's JSON on stdin, sent to the workspace. Prints nothing and exits 0
/// outside a workspace and on any error: on `PermissionRequest`, Claude Code reads the output and
/// the exit code as an answer to the prompt. Only a `ready` answer, to a context clear's
/// `SessionStart`, prints: `CLEARED` and the JSON that `laura ready` prints for the new chat.
fn hook() {
    let Ok(tab) = std::env::var("LAURA_TAB") else {
        tracing::debug!(target: HOOK_LOG, "a hook outside a workspace");
        return;
    };
    match hook_message().and_then(|msg| protocol::request(&tab, &msg)) {
        Ok(r @ Response::Ready { .. }) => match ready_json(r) {
            Ok(json) => println!("{CLEARED}\n{json}"),
            Err(e) => {
                tracing::warn!(target: HOOK_LOG, error = %e, "the hook's ready answer isn't JSON")
            }
        },
        Ok(_) => {}
        Err(e) => {
            tracing::warn!(target: HOOK_LOG, error = %e, "the hook didn't reach the workspace")
        }
    }
}

/// The hook's `hook_event_name`, `session_id`, `source`, `reason`, call and text, from its JSON
/// on stdin. The call hashes the tool's name and input, or the question's server and id:
/// `PermissionRequest` has no `tool_use_id`, and each hook runs the same `laura`, so the hash of
/// one call matches.
fn hook_message() -> Result<Message> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    #[derive(serde::Deserialize)]
    struct Hook {
        hook_event_name: String,
        session_id: Option<String>,
        source: Option<String>,
        reason: Option<String>,
        tool_name: Option<String>,
        tool_input: Option<serde_json::Value>,
        mcp_server_name: Option<String>,
        elicitation_id: Option<serde_json::Value>,
        prompt: Option<String>,
        last_assistant_message: Option<String>,
    }
    let hook: Hook = serde_json::from_reader(std::io::stdin())?;
    // `StopFailure` also has a `last_assistant_message`: the API error's text, not a response.
    let text = match hook.hook_event_name.as_str() {
        "UserPromptSubmit" => hook.prompt,
        "Stop" => hook.last_assistant_message,
        "PreToolUse" | "PostToolUse" | "PostToolUseFailure" => hook
            .tool_name
            .as_deref()
            .map(|n| tool_label(n, hook.tool_input.as_ref())),
        _ => None,
    };
    let call = (hook.tool_name.is_some() || hook.mcp_server_name.is_some()).then(|| {
        let mut h = DefaultHasher::new();
        hook.tool_name.hash(&mut h);
        hook.tool_input.map(|v| v.to_string()).hash(&mut h);
        hook.mcp_server_name.hash(&mut h);
        hook.elicitation_id.map(|v| v.to_string()).hash(&mut h);
        h.finish()
    });
    Ok(Message::Hook {
        event: hook.hook_event_name,
        session: hook.session_id,
        source: hook.source,
        reason: hook.reason,
        call,
        text,
    })
}

/// The shell button's label of a tool call: the tool's `name` without an MCP server's
/// `mcp__<server>__` prefix, then the first line of the first of its `input`'s `command`,
/// `file_path`, `notebook_path`, `url`, `query`, `pattern`, `skill` and `description`, else of
/// its first string. A path gives its file name, since the shell button cuts an absolute path
/// before the name. Cut at 80 characters, so a large input stays off the socket.
fn tool_label(name: &str, input: Option<&serde_json::Value>) -> String {
    const MAX: usize = 80;
    const KEYS: [&str; 8] = [
        "command",
        "file_path",
        "notebook_path",
        "url",
        "query",
        "pattern",
        "skill",
        "description",
    ];
    let name = name
        .strip_prefix("mcp__")
        .and_then(|n| n.split_once("__"))
        .map_or(name, |(_, tool)| tool);
    let input = input.and_then(serde_json::Value::as_object);
    let arg = input
        .and_then(|i| {
            KEYS.iter()
                .find_map(|k| {
                    let v = i.get(*k)?.as_str()?;
                    Some(match *k {
                        "file_path" | "notebook_path" => std::path::Path::new(v)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or(v),
                        _ => v,
                    })
                })
                .or_else(|| i.values().find_map(serde_json::Value::as_str))
        })
        .and_then(|a| a.lines().map(str::trim).find(|l| !l.is_empty()));
    let label = arg.map_or_else(|| name.to_string(), |a| format!("{name} {a}"));
    if label.chars().count() <= MAX {
        return label;
    }
    label.chars().take(MAX - 1).chain(['…']).collect()
}

/// Send one request to the current workspace's socket ($LAURA_TAB) and print its response. Never touches ratatui.
fn client_request(msg: Message) -> Result<()> {
    let Ok(tab) = std::env::var("LAURA_TAB") else {
        bail!("not inside a Laura workspace (LAURA_TAB unset)");
    };
    match protocol::request(&tab, &msg)? {
        Response::Ok => {}
        Response::Opened { pane, warnings } => {
            for w in warnings {
                eprintln!("{w}");
            }
            println!("{pane}");
        }
        Response::Report(report) => println!("{}", serde_json::to_string_pretty(&report)?),
        ready @ Response::Ready { .. } => println!("{}", ready_json(ready)?),
        Response::Warning { message } => eprintln!("{message}"),
        Response::Error { message } => {
            eprintln!("{message}");
            std::process::exit(1);
        }
    }
    Ok(())
}

/// The JSON that `laura ready` prints, from the workspace's `ready` answer.
fn ready_json(response: Response) -> Result<String> {
    let Response::Ready {
        journal,
        experimental,
        layout,
        browser_url,
        web_app,
    } = response
    else {
        bail!("not a ready answer");
    };
    Ok(serde_json::to_string_pretty(&serde_json::json!({
        "journal": journal,
        "experimental": experimental,
        "web_app": web_app,
        "browser_url": browser_url,
        "layout": layout,
    }))?)
}

/// `FIELD=VALUE` → `(field, value)`.
fn parse_filter(s: &str) -> Result<(String, String), String> {
    s.split_once('=')
        .map(|(f, v)| (f.to_string(), v.to_string()))
        .ok_or_else(|| format!("expected FIELD=VALUE, got `{s}`"))
}

/// `30m` / `24h` / `7d` → milliseconds.
fn parse_since(s: &str) -> Result<u64, String> {
    [("m", 60_000), ("h", 3_600_000), ("d", 86_400_000)]
        .iter()
        .find_map(|&(unit, per)| {
            Some(
                s.strip_suffix(unit)?
                    .parse::<u64>()
                    .ok()?
                    .saturating_mul(per),
            )
        })
        .ok_or_else(|| format!("expected a duration like 30m, 24h, 7d, got `{s}`"))
}

/// `some-cmd | laura tail`: spool stdin to an internal file, show it as a live follow-pane,
/// then keep copying stdin → file until EOF. The file lives in `runtime_dir()` and is removed
/// when its pane closes or Laura quits; a crash leaves it in the temp dir.
///
/// ponytail: file-backed, not socket-streamed — deferred. One temp file per invocation.
fn tail(
    title: Option<String>,
    follow: bool,
    split: Option<PaneId>,
    dir: Dir,
    ratio: u16,
) -> Result<()> {
    use std::io::Read;

    let Ok(tab) = std::env::var("LAURA_TAB") else {
        bail!("not inside a Laura workspace (LAURA_TAB unset)");
    };
    let runtime = laura::platform::runtime_dir();
    std::fs::create_dir_all(&runtime)
        .with_context(|| format!("couldn't create {}", runtime.display()))?;
    let stem = title.as_deref().unwrap_or("tail");
    let stem: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let path = runtime.join(format!("{stem}-{}.txt", std::process::id()));
    let mut file = std::fs::File::create(&path)?;

    // Open the pane first (empty file is fine) so it appears immediately, then stream into it.
    match protocol::request(
        &tab,
        &Message::Open {
            path: path.to_string_lossy().into_owned(),
            split,
            dir: Some(dir),
            ratio: Some(ratio),
            side: None,
            focus: false,
            follow,
            tail: true,
            dry_run: false,
            highlight: None,
            diff: false,
            panel: None,
            edit: false,
        },
    )? {
        Response::Opened { pane, warnings } => {
            for w in warnings {
                eprintln!("{w}");
            }
            println!("{pane}");
        }
        Response::Error { message } => {
            eprintln!("{message}");
            std::process::exit(1);
        }
        _ => {}
    }

    let mut stdin = std::io::stdin().lock();
    let mut buf = [0u8; 8192];
    loop {
        match stdin.read(&mut buf)? {
            0 => break,
            n => {
                use std::io::Write;
                file.write_all(&buf[..n])?;
                file.flush()?;
            }
        }
    }
    Ok(())
}
