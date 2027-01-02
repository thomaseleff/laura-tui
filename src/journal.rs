//! The journal: one append-only NDJSON file per session, with the agent's `laura` commands, says,
//! replies and inline reviews, and the chat's prompts and responses, so the user can read a session
//! after it ends. `read_events` reads them back for `laura journal`, and `sessions` and `session`
//! for the Laura server's Sessions page, with each record's name and HTML.
//!
//! Files live at `~/.laura/sessions/<session>.ndjson`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::browser;
use crate::panel::{REPLY_HEAD, REVIEW_HEAD};
use crate::platform::{data_dir, private_file, runtime_dir, strip_verbatim};
use crate::protocol::{PTY_PANE, PaneId};
use crate::render::{escape, markdown_html, user_markdown_html};

/// Where every session's journal lives.
pub fn sessions_dir() -> PathBuf {
    data_dir().join("sessions")
}

/// The per-session NDJSON path. `session` is sanitized to a safe file stem.
pub fn session_path(session: &str) -> PathBuf {
    sessions_dir().join(format!("{}.ndjson", sanitize(session)))
}

/// Whether `path` is a spool directly in `runtime_dir` (so `close` may delete it).
/// An exact parent match: a prefix check would also match `<runtime>/../x`, since Unix `absolute` keeps `..`.
pub fn is_runtime_temp(path: &str) -> bool {
    Path::new(path).parent() == Some(runtime_dir().as_path())
}

/// Keep session ids to a safe file stem: alphanumerics, `-`, `_`, `.`; everything else → `_`.
fn sanitize(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "session".into()
    } else {
        cleaned
    }
}

/// One journaled event, written as `{"type": "<variant>", …}`. The field names and values are
/// public: `laura journal` filters on them and `docs/cli.md` lists them; change both together.
/// An absent flag or optional value leaves its key out, except where a `null` says "none". The
/// Laura server's Sessions page reads a command's line back into its event (`session`).
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub(crate) enum Event {
    /// The agent named its session. `title` and `root` are `null` when unknown.
    Ready {
        pid: u32,
        title: Option<String>,
        root: Option<String>,
    },
    Open {
        pane: PaneId,
        path: String,
        #[serde(default, skip_serializing_if = "is_false")]
        replaced: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        edit: bool,
    },
    /// One pane, or every pane with `all`.
    Close {
        #[serde(skip_serializing_if = "Option::is_none")]
        pane: Option<PaneId>,
        #[serde(default, skip_serializing_if = "is_false")]
        all: bool,
    },
    Focus {
        pane: PaneId,
    },
    /// Lines (`start`, `end`), an element (`selector`), or no highlight (`cleared`).
    Highlight {
        pane: PaneId,
        #[serde(skip_serializing_if = "Option::is_none")]
        start: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        end: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        selector: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        cleared: bool,
    },
    Diff {
        pane: PaneId,
        on: bool,
    },
    /// The agent's comment, on a line or an element.
    Comment {
        pane: PaneId,
        #[serde(skip_serializing_if = "Option::is_none")]
        line: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        selector: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        body: Option<String>,
    },
    /// The agent's words to the user (`laura say`).
    Say {
        body: String,
    },
    /// The shell began a wait: it rang the bell or sent a notification. `said`: a say came since
    /// the user last sent a message.
    Wait {
        said: bool,
    },
    /// `body` and `pane` are `null` when absent.
    Feedback {
        sentiment: String,
        body: Option<String>,
        pane: Option<PaneId>,
    },
    /// A submitted inline review: `body` is the review body, `block` the whole block that Laura
    /// wrote into the chat; `error` when it didn't reach the shell.
    Review {
        pane: PaneId,
        path: String,
        comments: usize,
        body: String,
        block: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// The user's reply to a say, from the shell button; `error` when it didn't reach the shell.
    Reply {
        body: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// The user's prompt in the agent's chat, but not a block that Laura wrote (`own_record`).
    Prompt {
        body: String,
    },
    /// The agent's response at the end of its turn.
    Response {
        body: String,
    },
    /// Laura's browser didn't start.
    Browser {
        error: String,
        output: String,
    },
}

impl Event {
    /// The pane that a command's event names.
    pub(crate) fn pane(&self) -> Option<PaneId> {
        match self {
            Event::Close { pane, .. } => *pane,
            Event::Focus { pane }
            | Event::Highlight { pane, .. }
            | Event::Diff { pane, .. }
            | Event::Comment { pane, .. } => Some(*pane),
            _ => None,
        }
    }

    /// The command's name, as the agent types it.
    pub(crate) fn verb(&self) -> &'static str {
        match self {
            Event::Open { .. } => "open",
            Event::Close { .. } => "close",
            Event::Focus { .. } => "focus",
            Event::Highlight { .. } => "highlight",
            Event::Diff { .. } => "diff",
            Event::Comment { .. } => "comment",
            _ => "",
        }
    }

    /// What the command acted on: the file's name, with its lines, its element, or the state it set.
    pub(crate) fn target(&self, path: Option<&str>) -> String {
        let name = match (path, self.pane()) {
            (Some(p), _) => file_name(p),
            (None, Some(n)) => format!("pane #{n}"),
            (None, None) => String::new(),
        };
        match self {
            Event::Close { all: true, .. } => "every pane".into(),
            Event::Focus { pane } if *pane == PTY_PANE => "the shell".into(),
            Event::Highlight { cleared: true, .. } => format!("{name} · cleared"),
            Event::Highlight {
                selector: Some(s), ..
            }
            | Event::Comment {
                selector: Some(s), ..
            } => format!("{name} {s}"),
            Event::Highlight { start, end, .. } => format!("{name}:{}", lines(*start, *end)),
            Event::Comment { line, .. } => format!("{name}:{}", lines(*line, *line)),
            Event::Diff { on, .. } => format!("{name} · {}", if *on { "on" } else { "off" }),
            _ => name,
        }
    }
}

/// A prompt that Laura journals as its own event, or none: an inline review's or a reply's block,
/// which Laura wrote into the chat, or Claude Code's notice that a background task ended.
pub(crate) fn own_record(prompt: &str) -> bool {
    const OWN: [&str; 3] = [REVIEW_HEAD, REPLY_HEAD, "<task-notification>"];
    let prompt = prompt.trim_start();
    OWN.iter().any(|o| prompt.starts_with(o))
}

/// `L40` or `L40–52`.
fn lines(start: Option<u32>, end: Option<u32>) -> String {
    let (s, e) = (start.unwrap_or_default(), end.or(start).unwrap_or_default());
    if e > s {
        format!("L{s}–{e}")
    } else {
        format!("L{s}")
    }
}

/// A file's name, or a URL as it is.
pub(crate) fn file_name(path: &str) -> String {
    if browser::is_url(path) {
        return path.into();
    }
    Path::new(path)
        .file_name()
        .map_or_else(|| path.into(), |n| n.to_string_lossy().into_owned())
}

fn is_false(b: &bool) -> bool {
    !b
}

/// An append-only session log. The file is created lazily on the first `log`, so naming a
/// session (which returns its path) never writes until there's an event to record.
pub struct Journal {
    path: PathBuf,
    session: String,
    agent: Option<String>,
}

impl Journal {
    /// Name a journal for `session` (defaulting a blank one) and optional `agent`. No file yet.
    pub fn open(session: &str, agent: Option<String>) -> Journal {
        Journal {
            path: session_path(session),
            session: sanitize(session),
            agent,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The agent name this session was `ready`'d with, if any.
    pub fn agent(&self) -> Option<String> {
        self.agent.clone()
    }

    /// Append one event, stamping `ts` (unix ms), `session`, `agent`, and `path`: the file or URL
    /// of the pane that the event names, where the event has none of its own, and `by: "user"` on
    /// a command that the user ran. Best-effort: a write error is dropped — journaling must never
    /// crash the run loop.
    pub(crate) fn log(&self, event: &Event, path: Option<&str>, by: Actor) {
        let Ok(Value::Object(mut obj)) = serde_json::to_value(event) else {
            return;
        };
        stamp(&mut obj, "ts", Value::from(now_ms()));
        if let Some(p) = path {
            stamp(&mut obj, "path", Value::from(p));
        }
        if by == Actor::User {
            stamp(&mut obj, "by", Value::from("user"));
        }
        stamp(&mut obj, "version", Value::from(build_version()));
        stamp(&mut obj, "session", Value::from(self.session.clone()));
        if let Some(a) = &self.agent {
            stamp(&mut obj, "agent", Value::from(a.clone()));
        }
        let Ok(mut line) = serde_json::to_string(&Value::Object(obj)) else {
            return;
        };
        line.push('\n');
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
            // An older Laura created the folder readable by others. A private folder hides each
            // journal in it, also a journal that Laura never writes again. A failed chmod leaves
            // the mode as it was, and the event still goes in.
            #[cfg(unix)]
            let _ =
                std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700));
        }
        // The journal holds the chat's text: only the user can read it.
        if let Ok(mut f) = private_file().create(true).append(true).open(&self.path) {
            use std::io::Write;
            // An older Laura created the file readable by others. A failed chmod leaves the mode
            // as it was, and the event still goes in.
            #[cfg(unix)]
            let _ = f.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600));
            let _ = f.write_all(line.as_bytes());
        }
    }
}

/// Every journaled event across sessions matching `filters` and newer than `since_ms`, oldest
/// first. A repeated field ORs, different fields AND. Unreadable files and bad lines are skipped:
/// the host may be mid-write.
// ponytail: reads every journal in full per call; read the newest files first if session count makes it slow.
pub fn read_events(filters: &[(String, String)], since_ms: Option<u64>) -> Vec<Value> {
    let cutoff = since_ms.map_or(0, |ms| now_ms().saturating_sub(ms));
    let mut events: Vec<Value> = journals()
        .flat_map(|s| {
            s.lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .filter(Value::is_object) // a bare `5` parses but isn't an event
                .collect::<Vec<_>>()
        })
        .filter(|v| ts(v) >= cutoff && matches(v, filters))
        .collect();
    events.sort_by_key(ts);
    events
}

/// Whether the user ever submitted an inline review, in any folder: a `review` event without an
/// `error`.
/// Stops at the first one, and parses only the lines that can hold one.
pub(crate) fn reviewed() -> bool {
    journals().any(|s| {
        s.lines()
            .filter(|l| l.contains("\"review\""))
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .any(|e| e["type"] == "review" && e.get("error").is_none())
    })
}

/// A session in a folder, for the start canvas: its session label, its newest event in Unix ms,
/// the files it opened or reviewed that still exist, newest first, and its submitted inline reviews.
#[derive(Serialize)]
pub(crate) struct Recent {
    label: Option<String>,
    ts: u64,
    files: Vec<String>,
    reviews: usize,
}

/// The most files a recent session lists.
const RECENT_FILES: usize = 4;

/// The `n` newest sessions in the canonical folder `root`. A session belongs to `root` when its
/// last `ready` names `root`, or, from an older Laura without `root`, when it opened or reviewed a
/// file below `root`.
// shortcut: reads every journal in full, as `read_events` does; read the newest files first if session count makes it slow.
pub(crate) fn recent(root: &Path, n: usize) -> Vec<Recent> {
    let root = strip_verbatim(root.to_path_buf());
    let mut sessions: Vec<Recent> = journals().filter_map(|s| session_in(&s, &root)).collect();
    sessions.sort_by_key(|r| std::cmp::Reverse(r.ts));
    sessions.truncate(n);
    sessions
}

/// One journal's session, when it belongs to `root`.
fn session_in(text: &str, root: &Path) -> Option<Recent> {
    let events = events(text);
    let kind = |e: &Value, t: &[&str]| t.iter().any(|t| e["type"] == *t);
    let ready = events.iter().rev().find(|e| kind(e, &["ready"]))?;
    // Before any `canonicalize`: a session in another folder costs no file system call.
    if ready["root"].as_str().is_some_and(|r| Path::new(r) != root) {
        return None;
    }
    // Each file below `root`, relative, newest first, and whether it still exists. A file that is
    // gone since is below `root` when its folder is, so the session still belongs to `root`.
    let below = |e: &Value| {
        let p = Path::new(e["path"].as_str()?);
        let full = p
            .canonicalize()
            .ok()
            .or_else(|| Some(p.parent()?.canonicalize().ok()?.join(p.file_name()?)))?;
        let rel = strip_verbatim(full).strip_prefix(root).ok()?.to_path_buf();
        Some((rel.to_string_lossy().replace('\\', "/"), p.exists()))
    };
    let opened: Vec<(String, bool)> = events
        .iter()
        .rev()
        .filter(|e| kind(e, &["open", "review"]))
        .filter_map(below)
        .collect();
    // A journal from before `root` belongs to the folder where it opened a file.
    if ready["root"].as_str().is_none() && opened.is_empty() {
        return None;
    }
    let mut files: Vec<String> = vec![];
    for (f, _) in opened.into_iter().filter(|(_, exists)| *exists) {
        if !files.contains(&f) && files.len() < RECENT_FILES {
            files.push(f);
        }
    }
    Some(Recent {
        label: events
            .iter()
            .rev()
            .find_map(|e| kind(e, &["ready"]).then(|| e["title"].as_str()).flatten())
            .map(str::to_string),
        ts: events.iter().map(ts).max().unwrap_or(0),
        files,
        reviews: events
            .iter()
            .filter(|e| kind(e, &["review"]) && e.get("error").is_none())
            .count(),
    })
}

/// Each session with a record, newest first by its last record, as the Sessions page lists it: its
/// id, session label, folder, agent, first and last record in Unix ms, and the count of its
/// records. With a query `q`, only the sessions whose label, folder or a record's text holds `q`,
/// each with a `snippet` around the first record's hit.
// shortcut: reads every journal in full on each request, and `q` ignores case in ASCII only; read the newest files first if session count makes it slow, and fold case in Unicode if a user searches in another script.
pub(crate) fn sessions(q: &str) -> Vec<Value> {
    let q = q.trim().to_ascii_lowercase();
    let mut list: Vec<Value> = journal_files()
        .filter_map(|p| {
            let id = p.file_stem()?.to_str()?.to_string();
            let events = events(&std::fs::read_to_string(&p).ok()?);
            let records = records(&events);
            if records.is_empty() {
                return None;
            }
            let mut s = head(&id, &events, &records);
            if !q.is_empty() {
                let hits = |t: &str| t.to_ascii_lowercase().contains(&q);
                let snippet = records.iter().find_map(|r| snippet(&r.text(), &q));
                let named = [&s["label"], &s["root"]]
                    .iter()
                    .any(|v| v.as_str().is_some_and(hits));
                if snippet.is_none() && !named {
                    return None;
                }
                s["snippet"] = snippet.into();
            }
            Some(s)
        })
        .collect();
    list.sort_by_key(|s| std::cmp::Reverse(s["end"].as_u64()));
    list
}

/// Session `id`'s head, as `sessions` lists it, and its records in the journal's order, each with
/// `at`, `by` (`agent` or `user`), `kind` and what the page paints: a command's `verb` and
/// `target`, a review's `path` and `comments`, and Laura's `html` of a text.
// shortcut: reads the journal in full on each request; read only the new lines if a long session makes it slow.
pub(crate) fn session(id: &str) -> Option<Value> {
    let events = events(&std::fs::read_to_string(session_path(id)).ok()?);
    let records = records(&events);
    let mut s = head(&sanitize(id), &events, &records);
    s["records"] = records.iter().map(Record::json).collect();
    Some(s)
}

/// What a session's list row and page heading show: the time of its first and last record, and
/// its label and folder from the latest ready that names them, the folder as the page shows it.
fn head(id: &str, events: &[Value], records: &[Record]) -> Value {
    let last = |key: &str| events.iter().rev().find_map(|e| e[key].as_str());
    json!({
        "id": id,
        "label": latest_ready(events, "title"),
        "root": latest_ready(events, "root").map(|r| crate::platform::shown_root(Path::new(r))),
        "agent": last("agent"),
        "start": records.iter().map(|r| r.at).min().unwrap_or(0),
        "end": records.iter().map(|r| r.at).max().unwrap_or(0),
        "records": records.len(),
    })
}

/// The `key` of the latest ready that holds it: a later ready without `--title` keeps the label.
fn latest_ready<'a>(events: &'a [Value], key: &str) -> Option<&'a str> {
    events
        .iter()
        .rev()
        .filter(|e| e["type"] == "ready")
        .find_map(|e| e[key].as_str())
}

/// One record of a session: a `laura` command, a text of the agent's or the user's, or a submitted
/// inline review, at `at`.
struct Record {
    at: u64,
    kind: Kind,
}

enum Kind {
    /// A `laura` command: its name and what it acted on.
    Command { verb: String, target: String },
    /// A prompt, response, say or reply, as markdown.
    Text { text: Text, body: String },
    /// `threads`: the review's block after its head line and its review body.
    Review {
        path: String,
        comments: u64,
        body: String,
        threads: String,
    },
}

/// Who wrote a record or ran a command.
#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Actor {
    Agent,
    User,
}

#[derive(Clone, Copy)]
enum Text {
    Prompt,
    Response,
    Say,
    Reply,
}

impl Text {
    fn name(self) -> &'static str {
        match self {
            Text::Prompt => "prompt",
            Text::Response => "response",
            Text::Say => "say",
            Text::Reply => "reply",
        }
    }
}

impl Kind {
    /// Whose record it is: the user writes a prompt, an inline review and a reply.
    fn by(&self) -> Actor {
        match self {
            Kind::Text {
                text: Text::Prompt | Text::Reply,
                ..
            }
            | Kind::Review { .. } => Actor::User,
            Kind::Command { .. } | Kind::Text { .. } => Actor::Agent,
        }
    }
}

impl Record {
    /// The text that a search finds: a command's verb and target, a review's file name, review body
    /// and threads, and a text's markdown source without a paste's mark lines, which are Claude
    /// Code's.
    fn text(&self) -> String {
        match &self.kind {
            Kind::Command { verb, target } => format!("{verb} {target}"),
            Kind::Text { body, .. } => body
                .lines()
                .filter(|l| !is_paste_mark(l))
                .collect::<Vec<_>>()
                .join("\n"),
            Kind::Review {
                path,
                body,
                threads,
                ..
            } => format!("{}\n{body}\n{threads}", file_name(path)),
        }
    }

    fn json(&self) -> Value {
        let (at, by) = (self.at, self.kind.by());
        match &self.kind {
            Kind::Command { verb, target } => json!({
                "at": at, "by": by, "kind": "command", "verb": verb, "target": target,
            }),
            Kind::Text { text, body } => {
                // The user's text keeps each paste as it is.
                let html = match by {
                    Actor::User => paste_html(body),
                    Actor::Agent => markdown_html(body),
                };
                json!({"at": at, "by": by, "kind": text.name(), "html": html})
            }
            Kind::Review {
                path,
                comments,
                body,
                threads,
            } => {
                let mut html = user_markdown_html(body);
                if !threads.is_empty() {
                    html.push_str("<pre class=\"sthreads\">");
                    escape(&mut html, threads);
                    html.push_str("</pre>");
                }
                json!({
                    "at": at, "by": by, "kind": "review", "path": file_name(path),
                    "comments": comments, "html": html,
                })
            }
        }
    }
}

/// The records of a session's events, as the History shows them, with the chat's prompts and
/// responses: no wait, feedback or browser event, no command that the user ran, and no review or
/// reply that didn't reach the shell. As the History, one ready record, at the first ready, with
/// the latest title. A highlight or close from an older Laura has no `path`: the pane's last open names it.
fn records(events: &[Value]) -> Vec<Record> {
    let mut opened: HashMap<u64, String> = HashMap::new();
    let mut ready = false;
    let mut out = vec![];
    for e in events {
        let kind = e["type"].as_str().unwrap_or("");
        if let (Some(pane), Some(path)) = (e["pane"].as_u64(), e["path"].as_str())
            && kind == "open"
        {
            opened.insert(pane, path.to_string());
        }
        if e["by"] == "user" {
            continue;
        }
        let text = |text| Kind::Text {
            text,
            body: e["body"].as_str().unwrap_or("").to_string(),
        };
        let kind = match kind {
            "review" | "reply" if e.get("error").is_some() => continue,
            // Laura wrote the chat's message box as `message` before #276.
            "message" | "prompt" => text(Text::Prompt),
            "response" => text(Text::Response),
            "say" => text(Text::Say),
            "reply" => text(Text::Reply),
            "review" => review(e),
            "ready" if ready => continue,
            "ready" => {
                ready = true;
                Kind::Command {
                    verb: "ready".into(),
                    target: latest_ready(events, "title").unwrap_or("").to_string(),
                }
            }
            "open" | "close" | "focus" | "highlight" | "diff" | "comment" => {
                let path = e["path"].as_str().or_else(|| {
                    e["pane"]
                        .as_u64()
                        .and_then(|p| opened.get(&p))
                        .map(String::as_str)
                });
                match Event::deserialize(e) {
                    Ok(ev) => Kind::Command {
                        verb: ev.verb().into(),
                        target: ev.target(path),
                    },
                    Err(_) => Kind::Command {
                        verb: kind.into(),
                        target: String::new(),
                    },
                }
            }
            _ => continue,
        };
        out.push(Record { at: ts(e), kind });
    }
    out
}

/// A submitted inline review: its threads are its block without the head line and the review
/// body. A review from an older Laura has no block.
fn review(e: &Value) -> Kind {
    let body = e["body"].as_str().unwrap_or("").to_string();
    let block = e["block"].as_str().unwrap_or("");
    let rest = block.split_once('\n').map_or("", |(_, rest)| rest);
    let threads = if body.is_empty() {
        rest.to_string()
    } else {
        rest.replacen(&format!("\n{body}\n"), "", 1)
    };
    Kind::Review {
        path: e["path"].as_str().unwrap_or("").to_string(),
        comments: e["comments"].as_u64().unwrap_or(0),
        body,
        threads: threads.trim_matches('\n').to_string(),
    }
}

/// The user's text as HTML, with each paste as an escaped quote: Claude Code writes a paste
/// between a `<pasted_content id="…">` line and a `</pasted_content id="…">` line, and the paste
/// is text as the user copied it, not markdown. `user_markdown_html` alone shows the lines as text.
fn paste_html(body: &str) -> String {
    let mut html = String::new();
    let mut md = String::new();
    let mut paste: Option<String> = None;
    let quote = |html: &mut String, p: &str| {
        html.push_str("<blockquote class=\"paste\"><pre>");
        escape(html, p.trim_end_matches('\n'));
        html.push_str("</pre></blockquote>");
    };
    for line in body.lines() {
        match &mut paste {
            None if is_paste_mark(line) => {
                html.push_str(&user_markdown_html(&md));
                md.clear();
                paste = Some(String::new());
            }
            None => {
                md.push_str(line);
                md.push('\n');
            }
            Some(p) if is_paste_mark(line) => {
                quote(&mut html, p);
                paste = None;
            }
            Some(p) => {
                p.push_str(line);
                p.push('\n');
            }
        }
    }
    // A paste with no closing line: the rest of the text.
    if let Some(p) = paste {
        quote(&mut html, &p);
    }
    html.push_str(&user_markdown_html(&md));
    html
}

/// A line that Claude Code writes before or after a paste.
fn is_paste_mark(line: &str) -> bool {
    line.strip_prefix("</")
        .or_else(|| line.strip_prefix('<'))
        .is_some_and(|l| l.starts_with("pasted_content"))
}

/// About 70 characters of `text` around its first hit of the lowercase `q`, or `None`.
fn snippet(text: &str, q: &str) -> Option<String> {
    let at = text.to_ascii_lowercase().find(q)?;
    let start = text.floor_char_boundary(at.saturating_sub(24));
    let end = text.ceil_char_boundary((at + q.len() + 48).min(text.len()));
    let cut = |b: bool| if b { "…" } else { "" };
    Some(format!(
        "{}{}{}",
        cut(start > 0),
        text[start..end]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
        cut(end < text.len())
    ))
}

/// A journal's events, in the file's order. A bad line is skipped: the host may be mid-write.
fn events(text: &str) -> Vec<Value> {
    text.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(Value::is_object) // a bare `5` parses but isn't an event
        .collect()
}

/// The text of each session's journal. An unreadable file is skipped: the host may be mid-write.
fn journals() -> impl Iterator<Item = String> {
    journal_files().filter_map(|p| std::fs::read_to_string(p).ok())
}

/// Each session's journal file.
fn journal_files() -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(sessions_dir())
        .into_iter() // no sessions yet: no journals
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "ndjson"))
}

fn ts(v: &Value) -> u64 {
    v["ts"].as_u64().unwrap_or(0)
}

fn matches(v: &Value, filters: &[(String, String)]) -> bool {
    filters.iter().all(|(field, _)| {
        filters
            .iter()
            .filter(|(f, _)| f == field)
            .any(|(_, want)| match &v[field] {
                Value::String(s) => s == want,
                other => serde_json::from_str::<Value>(want).is_ok_and(|w| w == *other),
            })
    })
}

/// `X.Y.Z+abc1234` off a git checkout (commit set by build.rs), bare `X.Y.Z` off a tarball.
fn build_version() -> String {
    let commit = env!("LAURA_COMMIT");
    if commit.is_empty() {
        env!("CARGO_PKG_VERSION").to_string()
    } else {
        format!("{}+{}", env!("CARGO_PKG_VERSION"), commit)
    }
}

fn stamp(obj: &mut Map<String, Value>, key: &str, val: Value) {
    obj.entry(key.to_string()).or_insert(val);
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
