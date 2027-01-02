//! Per-tab local socket: typed request/response, NDJSON framing, bind/connect.
//!
//! `LAURA_TAB` holds a namespaced socket name, one per tab; a producer reaches a tab by connecting to it. Scoping is a consequence of addressing, not a security boundary.
//!
//! The socket is **one request → one response**: a client writes one `Message`, the run loop (which owns live layout state) writes back one `Response`. Dropping the reply unsent is a clean EOF the client reads as `Ok`.

use std::io::{BufRead, BufReader, Write};
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;

use anyhow::Result;
use interprocess::local_socket::{GenericNamespaced, ListenerOptions, Stream, prelude::*};
use serde::{Deserialize, Serialize};

/// Per-tab pane handle. Minted on `open`, stable for the pane's lifetime; PTY is always `0`.
pub type PaneId = u64;

/// The shell pane: reserved, always present, never closed.
pub const PTY_PANE: PaneId = 0;

/// Split orientation. `Horizontal` = side-by-side, `Vertical` = stacked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum, Default)]
#[serde(rename_all = "lowercase")]
pub enum Dir {
    #[default]
    #[value(alias = "h")]
    Horizontal,
    #[value(alias = "v")]
    Vertical,
}

/// Which side of a new split the *new* pane lands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum, Default)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    First,
    #[default]
    Second,
}

/// Whether a pane hosts the shell, a file panel, an editor pane (Neovim over a file panel), or a
/// browser pane (a page in Laura's browser).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaneKind {
    Pty,
    Panel,
    Editor,
    Browser,
}

/// A single request sent to a tab. Internally tagged so the JSON is a stable wire contract (`{"type":"open","path":"…"}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Message {
    /// Open `path` in a new panel, splitting `split` (or the focused pane). Back-compat: only `path` is required.
    Open {
        /// A file path, or an `http(s)://` URL for a browser pane.
        path: String,
        /// Pane to split; `None` splits the focused pane, or the first other pane while the shell
        /// has the focus.
        #[serde(default)]
        split: Option<PaneId>,
        #[serde(default)]
        dir: Option<Dir>,
        /// Percent given to the new panel, 1..=99. `None` → inferred.
        #[serde(default)]
        ratio: Option<u16>,
        #[serde(default)]
        side: Option<Side>,
        /// Move focus into the new panel. Defaults true so an older `{"type":"open"}` still focuses.
        #[serde(default = "default_true")]
        focus: bool,
        /// Autoscroll: pin the cursor to the last line on open and every reload (tail-style).
        #[serde(default)]
        follow: bool,
        /// Opened by `laura tail`: the pane can pause and shows the log icon.
        #[serde(default)]
        tail: bool,
        /// Report the would-be layout without committing.
        #[serde(default)]
        dry_run: bool,
        /// Highlight this line range (1-based, inclusive) once the panel is open.
        /// `None` = open with no highlight; the second value defaults to the first.
        #[serde(default)]
        highlight: Option<(u32, u32)>,
        /// Open straight into the inline diff view (vs HEAD). Ignored (with a warning)
        /// if there's nothing to diff — no `git`, or a clean/untracked file.
        #[serde(default)]
        diff: bool,
        /// Replace this pane's content in place (same id, rect, focus) instead of splitting.
        /// The PTY and absent ids error; split/dir/ratio/side are ignored when set.
        #[serde(default)]
        panel: Option<PaneId>,
        /// Run Neovim on the file (experimental editor pane). Never takes focus; with `panel`,
        /// attaches to that pane in place, keeping its threads when the path matches. Errors with
        /// `highlight` or `diff`: editor panes show neither.
        #[serde(default)]
        edit: bool,
    },
    /// Close a pane. `None` = the focused panel; `all` returns to shell-only. The PTY can't close.
    Close {
        #[serde(default)]
        pane: Option<PaneId>,
        #[serde(default)]
        all: bool,
    },
    /// Focus a pane by stable id.
    Focus { pane: PaneId },
    /// Highlight a line range (1-based, inclusive) in a file pane, or an element in a browser
    /// pane, and scroll it into view. `pane` defaults to the focused panel; neither `range` nor
    /// `selector` clears the highlight.
    Highlight {
        #[serde(default)]
        pane: Option<PaneId>,
        /// A file pane's `(start, end)`.
        #[serde(default)]
        range: Option<(u32, u32)>,
        /// A browser pane's CSS selector.
        #[serde(default)]
        selector: Option<String>,
    },
    /// Toggle (or set) the inline diff view on a panel. `pane` defaults to the
    /// focused panel; `on` = `None` toggles, `Some(b)` sets. Refused (error) when
    /// there's nothing to diff — no `git`, or a clean/untracked file — or on an editor pane.
    DiffView {
        #[serde(default)]
        pane: Option<PaneId>,
        #[serde(default)]
        on: Option<bool>,
    },
    /// Write to a line's thread (agent side), or an element's in a browser pane. `body` starts a
    /// thread or appends a reply, `author` labels it. An empty/absent `body` is a typed error.
    Comment {
        #[serde(default)]
        pane: Option<PaneId>,
        /// A file pane's 1-based source line the thread hangs on.
        #[serde(default)]
        line: Option<u32>,
        /// A browser pane's CSS selector.
        #[serde(default)]
        selector: Option<String>,
        #[serde(default)]
        body: Option<String>,
        #[serde(default)]
        author: Option<String>,
    },
    /// Query the current layout + per-pane geometry/overflow.
    Layout,
    /// Mark the tab as hosting an agent; enables inline review submission. Optionally names the
    /// journal `session`, the `agent` and the session label (`title`); the reply carries the
    /// journal path. A `ready` without `title` keeps the workspace's label. A `ready` without
    /// `agent` for the same `session` keeps the session's agent name.
    Ready {
        #[serde(default)]
        session: Option<String>,
        #[serde(default)]
        agent: Option<String>,
        #[serde(default)]
        title: Option<String>,
    },
    /// Append a meta-signal to the journal: how well Laura/the agent performed
    /// (layout, render quality, a missing tool) — not inline review content.
    Feedback {
        /// `"+"` positive, `"-"` negative.
        sentiment: String,
        #[serde(default)]
        body: Option<String>,
    },
    /// The agent's words to the user, in markdown. Laura journals them and shows them on the
    /// shell button; the TUI shows their first line as a notice.
    Say { body: String },
    /// A Claude Code hook (`laura hook`): `event` is its `hook_event_name`, `session` its
    /// `session_id`, `source` a `SessionStart`'s `source`, `reason` a `SessionEnd`'s `reason`,
    /// `call` a hash of the tool call or the question it is about, `text` the user's prompt of a
    /// `UserPromptSubmit`, the agent's response of a `Stop`, or the label of a `PreToolUse`'s,
    /// `PostToolUse`'s or `PostToolUseFailure`'s tool. Laura keeps the agent's turn from it, for the shell button and the hold on a paste,
    /// and journals the text; `serve` forwards it apart from the other requests, so it never waits
    /// for the user.
    Hook {
        event: String,
        #[serde(default)]
        session: Option<String>,
        #[serde(default)]
        source: Option<String>,
        #[serde(default)]
        reason: Option<String>,
        #[serde(default)]
        call: Option<u64>,
        #[serde(default)]
        text: Option<String>,
    },
    /// Reserved re-render nudge; not yet emitted.
    Update { path: String },
}

/// The tab's answer to a request. Internally tagged; a dropped (unsent) reply reads as `Ok`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Response {
    /// Mutation succeeded, nothing to report.
    Ok,
    /// `open` succeeded; carries the new pane id and any non-fatal nudges.
    Opened {
        pane: PaneId,
        #[serde(default)]
        warnings: Vec<String>,
    },
    /// Answers `Layout` and dry-run `Open`.
    Report(LayoutReport),
    /// `ready` succeeded; carries the session's journal path, the experimental features on in this
    /// tab (`"editor"`), and the layout — everything a fresh agent needs to orient.
    Ready {
        journal: String,
        #[serde(default)]
        experimental: Vec<String>,
        /// `None` from a host older than this field (upgraded while running).
        #[serde(default)]
        layout: Option<LayoutReport>,
        /// `LAURA_BROWSER_URL`, for the agent's browser tools; `None` unless `browser` is listed.
        #[serde(default)]
        browser_url: Option<String>,
        /// True in the web app; false in the TUI, and from a host older than this field.
        #[serde(default)]
        web_app: bool,
    },
    /// The request succeeded, with a nudge for the agent.
    Warning { message: String },
    /// The request failed.
    Error { message: String },
}

/// Geometry + overflow for every pane at the current terminal size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutReport {
    pub area: RectDto,
    pub panes: Vec<PaneReport>,
}

/// One pane's placement and whether its content fits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneReport {
    pub id: PaneId,
    pub kind: PaneKind,
    pub path: Option<String>,
    pub rect: RectDto,
    /// Wrapped content height; `None` for the PTY (its grid always fits its rect).
    pub content_rows: Option<usize>,
    pub visible_rows: usize,
    /// `content_rows - visible_rows`, floored at 0.
    pub overflow_rows: usize,
    /// Content overflows, or the rect is too small to be usable.
    pub clipped: bool,
    /// A browser pane's page title, so the agent can match the pane to its browser tools' pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The user paused the pane, so the user doesn't see its new output (#127).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    /// The user collapsed the shell in the web app: the user doesn't see it, the other panes fill
    /// the workspace, and its `rect` is the whole area (#455).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collapsed: bool,
    /// The user dragged a split that sizes this pane, and Laura keeps that size (#211).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
}

/// Serializable mirror of a ratatui `Rect` (which isn't `Serialize`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RectDto {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl From<ratatui::layout::Rect> for RectDto {
    fn from(r: ratatui::layout::Rect) -> Self {
        RectDto {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        }
    }
}

fn default_true() -> bool {
    true
}

/// Client: connect to `tab`, write one request, read the one response line. A clean EOF (reply dropped unsent) reads as `Ok`.
pub fn request(tab: &str, msg: &Message) -> Result<Response> {
    let name = tab.to_ns_name::<GenericNamespaced>()?;
    let conn = Stream::connect(name)?;
    let mut line = serde_json::to_string(msg)?;
    tracing::debug!(
        kind = kind(&line),
        bytes = line.len(),
        "request to the workspace"
    );
    line.push('\n');
    let mut reader = BufReader::new(conn);
    reader.get_mut().write_all(line.as_bytes())?;
    let mut resp = String::new();
    if reader.read_line(&mut resp)? == 0 {
        tracing::debug!("the workspace closed with no reply");
        return Ok(Response::Ok); // clean EOF
    }
    tracing::debug!(
        kind = kind(&resp),
        bytes = resp.len(),
        "reply from the workspace"
    );
    Ok(serde_json::from_str(resp.trim_end())?)
}

/// A request's or a reply's `type`, for the log: never its content.
fn kind(line: &str) -> String {
    serde_json::from_str::<serde_json::Value>(line)
        .ok()
        .and_then(|v| v["type"].as_str().map(str::to_string))
        .unwrap_or_else(|| "?".into())
}

/// A held connection the run loop answers a request on. Sending (or dropping) it consumes it.
pub struct Reply {
    stream: Option<Stream>,
}

impl Reply {
    /// Write one `Response` line back to the client.
    pub fn send(mut self, resp: &Response) {
        if let Some(mut s) = self.stream.take()
            && let Ok(mut line) = serde_json::to_string(resp)
        {
            tracing::debug!(kind = kind(&line), bytes = line.len(), "reply");
            line.push('\n');
            if let Err(e) = s.write_all(line.as_bytes()) {
                tracing::debug!(error = %e, "the reply didn't go out");
            }
        }
    }
}

/// One request on `conn`, and the reply that answers it; `None` after an event for a request that
/// Laura can't read.
fn read_request(conn: Stream) -> Option<(Message, Reply)> {
    let mut reader = BufReader::new(conn);
    let mut line = String::new();
    if let Err(e) = reader.read_line(&mut line) {
        tracing::debug!(error = %e, "no request");
        return None;
    }
    let msg = serde_json::from_str::<Message>(line.trim_end())
        .inspect_err(
            |e| tracing::debug!(error = %e, bytes = line.len(), "a request Laura can't read"),
        )
        .ok()?;
    tracing::debug!(kind = kind(&line), bytes = line.len(), "request");
    let reply = Reply {
        stream: Some(reader.into_inner()),
    };
    Some((msg, reply))
}

/// The requests that `serve` forwards to the run loop.
pub type Requests = Receiver<(Message, Reply)>;

/// Server: bind `tab` synchronously (bind errors surface here), then accept on a background thread, forwarding each `(Message, Reply)` on the returned channels: a `hook` on the second, every other request on the first. One request per connection; the run loop holds the reply and answers.
/// The thread's handle comes back too: the thread ends, and drops the listener, once a request finds its channel closed.
pub fn serve(tab: &str) -> Result<(Requests, Requests, JoinHandle<()>)> {
    let name = tab.to_ns_name::<GenericNamespaced>()?;
    let listener = ListenerOptions::new().name(name).create_sync()?;
    let (tx, rx) = mpsc::channel();
    let (hook_tx, hook_rx) = mpsc::channel();

    let thread = crate::log::spawn("tab-socket", move || {
        for conn in listener.incoming().filter_map(crate::log::accepted) {
            let Some(req) = read_request(conn) else {
                continue;
            };
            let sent = match req {
                hook @ (Message::Hook { .. }, _) => hook_tx.send(hook).map_err(|_| ()),
                req => tx.send(req).map_err(|_| ()),
            };
            if sent.is_err() {
                tracing::debug!("the workspace ended: the socket stops");
                return;
            }
        }
    });

    Ok((rx, hook_rx, thread))
}
