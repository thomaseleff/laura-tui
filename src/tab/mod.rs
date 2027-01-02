//! One workspace: a PTY, its panels, the split tree, the input modes, the wait, the agent's turn,
//! the History, and the socket that ties them together.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::Result;
use portable_pty::CommandBuilder;
use ratatui::layout::{Margin, Rect};

use serde::Deserialize;

use crate::browser::{self, Browser, Page};
use crate::cdp_proxy;
use crate::editor::{self, Nvim};
use crate::journal::{Actor, Event, Journal, is_runtime_temp, own_record, session_path};
use crate::layout::{Handle, Layout, MIN_PANE, rects, split_rect};
use crate::panel::{self, Panel, bracketed_paste};
use crate::platform::runtime_dir;
use crate::protocol::{self, Dir, Message, PTY_PANE, PaneId, Reply, Response};
use crate::pty::PtyTab;

mod act;
mod apply;
mod browsers;
mod history;
mod links;
mod mode;
mod report;
mod status;
mod turn;
mod wait;
pub use history::{FROZEN, GONE, IN_EDITOR, NO_ELEMENT, NOT_OPEN, NOTHING_SHOWN, PAGE_NOT_READY};
use mode::DrawerView;
pub use mode::{Draft, Mode, Overlay};
pub use report::overflow_warning;
pub use status::Status;

/// A link that can't open a pane, in place of `Error::SplitTooSmall`.
pub const NO_ROOM: &str = "⚠ No room for another pane. Close a pane, then click the link again.";
/// `c` / `Shift+S` before `laura ready`. Trailing space: ⚠ renders width-2.
pub const NEEDS_READY: &str = "⚠ The agent must run `laura ready` before you can comment. ";
/// `Shift+S` on a pane without threads.
pub const NO_THREADS: &str = "⚠ Add a comment before you submit the inline review. ";
/// `d` on an editor pane.
pub const NO_DIFF_IN_EDITOR: &str = "⚠ An editor pane does not show the diff view. ";
/// `c` in diff view.
pub const NO_COMMENT_IN_DIFF: &str = "⚠ Press d to close the diff view before you comment. ";
pub const SUBMIT_FAILED: &str =
    "⚠ inline review submission failed — Enter to retry · Esc to cancel ";
/// `SUBMIT_FAILED` in the web app, whose review popover names the keystrokes on its buttons.
pub const SUBMIT_FAILED_WEB: &str =
    "⚠ Laura did not submit the inline review, but kept its threads and review body.";
/// **Show the shell as a pane** when a pane would get too small beside the shell.
pub const NO_ROOM_TO_DOCK: &str =
    "⚠ The shell doesn't fit as a pane. Close a pane or make the window larger.";
/// A drag of the line between two panes would make a pane too small.
pub const NO_ROOM_TO_RESIZE: &str = "⚠ A pane can't get any smaller.";
/// A double-click on the line between two panes, when Laura's size would make a pane too small.
pub const NO_ROOM_TO_UNPIN: &str = "⚠ Laura's size doesn't fit in this window. Make the window larger, then double-click the line again.";
/// A resize of a line that a pane's close took away while the user dragged it.
pub const NO_SPLIT: &str = "⚠ A pane closed while you moved the line.";
/// The user answered the theme wizard.
pub const THEME_SET: &str = "✅ Experimental · Editor panes setup complete";
/// The shell exited while Neovim has unsaved edits.
pub const SHELL_EXITED: &str = "⚠ To close Laura after the shell stopped, save or quit Neovim. ";
/// `Shift+S` / `Enter` after the shell exited, which would write the inline review nowhere.
pub const NO_SHELL: &str = "⚠ The shell stopped, so Laura cannot submit the inline review. ";
/// A reply from the shell button that didn't reach the shell; the field keeps its text.
pub const REPLY_FAILED: &str = "⚠ Laura did not submit your reply.";
/// A reply after the shell exited.
pub const REPLY_NO_SHELL: &str = "⚠ The shell stopped, so Laura cannot submit your reply.";
/// A reply before `laura ready`.
pub const REPLY_NEEDS_READY: &str = "⚠ The agent must run `laura ready` before you can reply.";
/// `Ctrl+Enter` in the comment box when the thread didn't reach the shell; the draft stays open.
pub const THREAD_FAILED: &str = "⚠ Laura did not submit the thread, but kept your comment.";

/// An error from `Tab::act` or the agent's `open`. A caller matches a variant; `Text` is shown as is.
#[derive(Debug, PartialEq, thiserror::Error)]
pub enum Error {
    /// The agent's split would leave a pane below `MIN_PANE`.
    #[error(
        "split would shrink a pane below {}×{} — too small to render; close a pane or lower --ratio",
        MIN_PANE.0,
        MIN_PANE.1
    )]
    SplitTooSmall,
    /// The inline review didn't reach the shell; the cause is in the journal.
    #[error("{}", SUBMIT_FAILED)]
    SubmitFailed,
    /// The one-thread inline review didn't reach the shell; the cause is in the journal.
    #[error("{}", THREAD_FAILED)]
    ThreadFailed,
    /// The agent's selector finds no element on the browser pane's page.
    #[error("no element matches {selector} in pane #{pane}")]
    NoElement { selector: String, pane: PaneId },
    /// The browser pane's page can't be searched now: it loads or shows a dialog. The text is the
    /// agent's.
    #[error("{0}")]
    PageNotReady(String),
    /// Laura's browser exited, and the browser pane has no page.
    #[error("{}", browser::EXITED_AGENT)]
    BrowserExited,
    #[error("{0}")]
    Text(String),
}

/// Why `shell_gate` keeps what the user submits from the shell; each caller names its own action.
#[derive(Clone, Copy)]
enum ShellShut {
    Stopped,
    NotReady,
}

impl ShellShut {
    /// For an inline review, also a one-thread one.
    fn review_notice(self) -> &'static str {
        match self {
            ShellShut::Stopped => NO_SHELL,
            ShellShut::NotReady => NEEDS_READY,
        }
    }

    /// For a reply to a say.
    fn reply_notice(self) -> &'static str {
        match self {
            ShellShut::Stopped => REPLY_NO_SHELL,
            ShellShut::NotReady => REPLY_NEEDS_READY,
        }
    }
}

impl From<String> for Error {
    fn from(text: String) -> Self {
        Error::Text(text)
    }
}

impl From<&str> for Error {
    fn from(text: &str) -> Self {
        Error::Text(text.into())
    }
}

/// Where the focus goes after the user sends text to the agent: `Enter` moves it to the shell,
/// `Ctrl+Enter` keeps it on the panes (`Tab::stays`).
#[derive(Deserialize, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum After {
    #[default]
    Shell,
    Stay,
}

/// What the user did. Never a protocol `Message`: the agent can't send one. The web app sends
/// these as JSON, `{"act":"move_cursor","pane":1,"delta":-1}`.
#[derive(Deserialize)]
#[serde(tag = "act", rename_all = "snake_case")]
pub enum UserAction {
    Focus {
        pane: PaneId,
    },
    MoveCursor {
        pane: PaneId,
        delta: isize,
    },
    ScrollH {
        pane: PaneId,
        delta: isize,
    },
    ToggleDiff {
        pane: PaneId,
    },
    /// `p`: pause or resume a tail pane; any other pane does nothing.
    TogglePause {
        pane: PaneId,
    },
    /// `r`: the cursor's thread, else all. `line`: a card's 1-based line; the browser toggles that
    /// thread alone.
    ToggleThread {
        pane: PaneId,
        #[serde(default)]
        line: Option<u32>,
    },
    JumpThread {
        pane: PaneId,
        to: Jump,
    },
    ClearHighlight {
        pane: PaneId,
    },
    /// The pane header's highlight chip: scroll to the highlight.
    ShowHighlight {
        pane: PaneId,
    },
    /// `c`, a click in comment mode, **+**, **Reply…**, or a draft that a new connection opens again:
    /// `Ok(Some(seed))` opens the comment's draft with the user's own comment to edit, else empty.
    /// `Ok(None)`: there is no place to comment on.
    BeginComment {
        pane: PaneId,
        /// The pointer has not moved since the user's last `JumpThread`, so the thread that the jump
        /// found comes before `at`.
        #[serde(default)]
        found: bool,
        #[serde(default)]
        at: Option<At>,
    },
    /// `Shift+S`: `Ok` opens the review body's draft.
    BeginReview {
        pane: PaneId,
    },
    /// `line`: 1-based source line, as `L<n>`. `Ok` closes the draft.
    Comment {
        pane: PaneId,
        line: u32,
        text: String,
    },
    /// `Ok` closes the draft; a failure keeps it for a retry.
    Submit {
        pane: PaneId,
        body: String,
        #[serde(default)]
        after: After,
    },
    /// `Ctrl+Enter` in the comment box: the comment, then its thread alone as an inline review
    /// (`Tab::submit_thread`). The TUI never sends it.
    SubmitThread {
        pane: PaneId,
        line: u32,
        text: String,
        #[serde(default)]
        after: After,
    },
    /// The Reply field under the shell button's say (`Tab::reply`). The TUI never sends it.
    Reply {
        text: String,
        /// The `at` of the say's History row that the reply answers.
        #[serde(default)]
        at: Option<u64>,
        #[serde(default)]
        after: After,
    },
    /// `Esc` on the draft.
    CancelDraft,
    Refresh {
        pane: PaneId,
    },
    Close {
        pane: PaneId,
    },
    ToggleEditorView {
        pane: PaneId,
    },
    /// A click on a file pane's row. `line` is 1-based source.
    SetCursor {
        pane: PaneId,
        line: u32,
    },
    /// A relative link the user clicked in a rendered file.
    OpenLink {
        pane: PaneId,
        href: String,
    },
    /// A file path the user clicked in the shell or on the start canvas. `line` is 1-based
    /// source; `diff` opens a changed file in the diff view.
    OpenPath {
        path: String,
        #[serde(default)]
        line: Option<u32>,
        #[serde(default)]
        diff: bool,
    },
    /// Keys to the shell, or an editor pane's Neovim in its editor view. The web app sends these
    /// as binary frames, not JSON.
    #[serde(skip)]
    Input {
        pane: PaneId,
        bytes: Vec<u8>,
    },
    /// Always bracketed, whatever mode the child set.
    Paste {
        pane: PaneId,
        text: String,
    },
    /// `Ctrl+Q`: `Ok` opens the quit question, after which the caller may end the workspace.
    Quit,
    /// `F12`: the lock on or off (`Tab::toggle_lock`).
    Lock,
    /// Open the help (`Ctrl+H`) or the pane selector (`Ctrl+P`), or close the overlay (`None`).
    Overlay {
        #[serde(default)]
        overlay: Option<Overlay>,
    },
    /// The theme wizard's answer: Laura's theme, the user's own, or not now (`None`).
    Theme {
        #[serde(default)]
        laura: Option<bool>,
    },
    /// **Show the shell as a pane**: the shell as the left-most pane, at the full height. The TUI ignores it.
    Dock,
    /// **Show the shell in a drawer**: the shell back in the drawer.
    Drawer,
    /// The user dragged the line between panes `a` and `b`: `ratio` percent for `a`'s side, which
    /// Laura keeps (pins) until the user unpins it.
    Resize {
        a: PaneId,
        b: PaneId,
        ratio: u16,
    },
    /// The user double-clicked the line between panes `a` and `b`: Laura's own ratio again.
    Unpin {
        a: PaneId,
        b: PaneId,
    },
    /// The drawer's height in % of the workspace's, which the web app saves for the user; `None`
    /// resets it. The TUI ignores it.
    DrawerHeight {
        #[serde(default)]
        percent: Option<f64>,
    },
    /// What the web app keeps from the shell and sends no bytes for: a keystroke or a click after
    /// which the shell has the keystrokes, or a wheel step over the shell. `wait` is the layout
    /// frame's `wait` at the press, so a wait that began after the press stays. Focus stays where it is.
    Seen {
        wait: u64,
    },
    /// A click on History row `row`, which shows its command again (`Tab::replay`). `at`: the
    /// row's time, as the user saw it.
    Replay {
        row: usize,
        at: u64,
    },
    /// `Ctrl+.`, the drawer's **History** and **Shell** tabs, and **Show the shell**: the drawer
    /// flips between the History and the shell (`Tab::flip_drawer`). The TUI never sends it.
    FlipDrawer,
    /// `Ctrl+\`` and the shell button: the drawer opens, minimizes or gives the focus to pane `to`,
    /// the pane the user left (`Tab::toggle_drawer`). The TUI never sends it.
    ToggleDrawer {
        #[serde(default)]
        to: Option<PaneId>,
    },
    /// A browser pane's pointer, keystrokes and paste. The web app sends these without waiting
    /// for a reply: they change only the page's frames.
    BrowserMouse {
        pane: PaneId,
        #[serde(flatten)]
        mouse: browser::Mouse,
    },
    BrowserKey {
        pane: PaneId,
        #[serde(flatten)]
        key: browser::Key,
    },
    BrowserText {
        pane: PaneId,
        text: String,
    },
    /// `Esc` gave the keystrokes back to Laura: the page's field lets go of the focus.
    BrowserBlur {
        pane: PaneId,
    },
    /// Back (`-1`) or forward (`1`) in a browser pane's history.
    BrowserHistory {
        pane: PaneId,
        delta: isize,
    },
    /// The answer to a browser pane's dialog: OK or Cancel, and a `prompt`'s text.
    BrowserDialog {
        pane: PaneId,
        accept: bool,
        #[serde(default)]
        text: String,
    },
    /// The address field's text.
    BrowserNavigate {
        pane: PaneId,
        url: String,
    },
}

/// The thread that a jump goes to: `n`, `N`, or the row of the thread on the 1-based line in the thread
/// list, which also expands the thread.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Jump {
    Next,
    Previous,
    Line(u32),
}

/// Where a comment goes.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum At {
    /// The cursor's line: the TUI's `c`, and `c` on a file's rows in the web app.
    Cursor,
    /// A 1-based line, or a browser pane's row.
    Line(u32),
    /// The element at a point of a browser pane's page, in CSS px.
    Point { x: f64, y: f64 },
}

/// The docked shell's share of the workspace's width, in %.
const DOCK: u16 = 40;

/// How long after the user's last drag step Laura fits the terminals to their panes.
const RESIZE_SETTLE: Duration = Duration::from_millis(200);

fn no_pane(pane: PaneId) -> String {
    format!("no pane #{pane}")
}

/// Per-tab counter for unique socket names; no clock/rng needed.
static TAB_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Per-process nonce so a reused PID can't re-mint a prior process's socket names.
/// ponytail: SystemTime-nanos nonce, no rng dep. A new process always starts *after* the old
/// one exited (that's what frees the PID), so its nonce differs. Upgrade to OS rng only if
/// same-nanosecond process starts ever prove real.
pub fn process_nonce() -> u64 {
    static NONCE: OnceLock<u64> = OnceLock::new();
    *NONCE.get_or_init(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
    })
}

/// A name Laura mints for a workspace (its socket, its default session): the nonce keeps a
/// reused PID from repeating an old process's name.
pub(crate) fn minted_name(n: u64) -> String {
    format!("laura-{}-{:x}-{n}", std::process::id(), process_nonce())
}

/// Delete a panel's backing file if it's a Laura-owned runtime temp (e.g. a `laura tail` spool).
fn remove_if_temp(path: &str) {
    if is_runtime_temp(path) {
        let _ = std::fs::remove_file(path);
    }
}

/// Resolve `.`/`..`, symlinks, Windows case and 8.3 names so two spellings
/// of one file compare equal; a missing file falls back to the raw path.
fn normalized(p: &str) -> PathBuf {
    // Laura's browser adds the trailing slash to a bare host.
    if browser::is_url(p) {
        return p.trim_end_matches('/').into();
    }
    std::fs::canonicalize(p).unwrap_or_else(|_| p.into())
}

/// Whether the agent's chat runs: after its exit, a clear in another chat mustn't start a session.
#[derive(Default)]
enum Chat {
    #[default]
    Live,
    /// It ended without a clear. Laura still takes its hooks, if the user resumes it.
    Exited,
}

/// One workspace: a PTY, its panel panes, the split tree, and its own `LAURA_TAB` socket. Each Laura process hosts one; per-workspace sockets isolate them by addressing (protocol.rs).
pub struct Tab {
    pub pty: PtyTab,
    /// The pane arrangement; starts as the bare PTY.
    pub layout: Layout,
    /// File panels by id; the PTY lives in `pty`, not here.
    pub panels: HashMap<PaneId, Panel>,
    /// Focused pane; `PTY_PANE` means the shell has focus.
    pub focus: PaneId,
    /// The tab's `.sock` name (its `LAURA_TAB` address).
    pub socket: String,
    /// Set by `Open{focus}`; the run loop consumes it to focus the new pane once.
    pub pending_focus: Option<PaneId>,
    /// Tab hosts an agent (declared via `laura ready`); gates review injection.
    pub agent: bool,
    /// The session's journal, created on `ready`.
    pub journal: Option<Journal>,
    /// The session label from the latest `laura ready --title`.
    pub title: Option<String>,
    /// Whether the agent waits for the user (`wait.rs`).
    wait: wait::Wait,
    /// The agent's turn, from the agent CLI's hooks (`turn.rs`).
    turn: turn::Turn,
    /// Whether the journal's chat runs, for a context clear's hook.
    chat: Chat,
    /// The latest prompt from a session that isn't the journal's, with that session's journal
    /// path: a new chat's first prompt comes before its `ready`, which journals it.
    held: Option<(PathBuf, String)>,
    /// What passed through Laura in the current session (`history.rs`).
    history: history::History,
    /// The shell's size (rows, cols) from the web app, which fits xterm.js to the shell's own
    /// type; `None` sizes the shell to its pane, as the TUI always does.
    pub shell_size: Option<(u16, u16)>,
    /// The user showed the shell as a pane (**Show the shell as a pane**) in the web app, in place of the drawer.
    docked: bool,
    /// The overlay, the lock and the draft (`mode.rs`).
    modes: mode::Modes,
    /// Editor panes' Neovim, by pane id. Each also has its file panel in `panels`.
    pub editors: HashMap<PaneId, Nvim>,
    /// The `nvim` to run for `open --edit`, or why editor panes are off. The TUI sets it from
    /// `editor::resolve()`; defaults to off.
    pub editor: Result<PathBuf, editor::Error>,
    /// Editor panes use Laura's theme (the startup wizard's answer). The TUI sets it.
    pub editor_theme: bool,
    /// Hosted by the web app; browser panes need it.
    pub web: bool,
    /// The browser to run for `open <url>`, or why browser panes are off. `spawn_tab` sets it
    /// from `browser::resolve()`; defaults to off.
    pub browser_path: Result<PathBuf, String>,
    /// Browser panes' pages, by pane id. Each also has its panel in `panels`, with the URL as its
    /// path. Declared before `browser`, so each page closes before Laura's browser does.
    pub browsers: HashMap<PaneId, Page>,
    /// Laura's browser, launched on the first browser pane.
    pub browser: Option<Browser>,
    /// The port in the shell's `LAURA_BROWSER_URL`, where `cdp_proxy` serves Laura's browser to
    /// the agent's browser tools.
    pub browser_port: Option<u16>,
    /// Laura's browser's own CDP port for `cdp_proxy`, `0` while it doesn't run.
    chrome_port: Arc<AtomicU16>,
    /// The agent's captures of Laura's browser's pages, from `cdp_proxy`.
    captures: Option<Receiver<cdp_proxy::Capture>>,
    /// The tool connections that trace the whole browser, so a page that opens records too.
    traces: HashSet<u64>,
    /// Laura's browser while it starts off the loop, with the pane for `START_FAILED` when the
    /// user started it.
    starting: Option<(browser::Start, Option<PaneId>)>,
    /// The agent's `open <url>`, which waits for Laura's browser to start.
    parked: Option<(Message, Reply)>,
    /// Each browser pane's last size from the view, for the page Laura opens there next.
    pub browser_sizes: HashMap<PaneId, browser::Size>,
    /// Notices for the view, which the web app or the TUI shows and clears, each with the pane to
    /// show it in.
    pub notices: Vec<(Option<PaneId>, String)>,
    /// The editor pane `shell_done` last focused for `SHELL_EXITED`.
    shell_exit_pane: Option<PaneId>,
    /// Spawn sequence number, for the default session id.
    seq: u64,
    next_pane: PaneId,
    rx: Receiver<(Message, Reply)>,
    /// `laura hook`'s requests, which `drain` takes before the hold.
    hooks: Receiver<(Message, Reply)>,
    /// The socket's listener thread, which `Drop` joins.
    listener: Option<JoinHandle<()>>,
    pty_size: (u16, u16),
    /// The last draw area `drain` saw; `OpenLink` splits against it.
    area: Rect,
    /// The user's last drag step on a line between panes: until `RESIZE_SETTLE` after it, the
    /// shell and editor panes keep their terminal size, so a program doesn't redraw at each step.
    dragged: Option<Instant>,
}

impl Tab {
    /// Mint a unique socket, serve it, point `cmd`'s `LAURA_TAB` at it and `LAURA_RUNTIME` at
    /// the host's spool dir, spawn the PTY.
    pub fn spawn(mut cmd: CommandBuilder, rows: u16, cols: u16) -> Result<Tab> {
        let n = TAB_COUNTER.fetch_add(1, Ordering::Relaxed);
        let socket = format!("{}.sock", minted_name(n));
        let (rx, hooks, listener) = protocol::serve(&socket)?;
        cmd.env("LAURA_TAB", &socket);
        cmd.env("LAURA_RUNTIME", runtime_dir());
        let pty = PtyTab::spawn(cmd, rows, cols)?;
        Ok(Tab {
            pty,
            layout: Layout::Pane(PTY_PANE),
            panels: HashMap::new(),
            focus: PTY_PANE,
            socket,
            pending_focus: None,
            agent: false,
            journal: None,
            title: None,
            wait: wait::Wait::default(),
            turn: turn::Turn::default(),
            chat: Chat::default(),
            held: None,
            history: history::History::default(),
            shell_size: None,
            docked: false,
            modes: mode::Modes::default(),
            editors: HashMap::new(),
            editor: Err(editor::Error::FlagOff),
            editor_theme: false,
            web: false,
            browser_path: Err(browser::NO_BROWSER.into()),
            browsers: HashMap::new(),
            browser: None,
            browser_port: None,
            chrome_port: Arc::default(),
            captures: None,
            traces: HashSet::new(),
            starting: None,
            parked: None,
            browser_sizes: HashMap::new(),
            notices: Vec::new(),
            shell_exit_pane: None,
            seq: n,
            next_pane: 1,
            rx,
            hooks,
            listener: Some(listener),
            pty_size: (rows, cols),
            area: Rect::default(),
            dragged: None,
        })
    }

    /// `spawn` for the web app, with browser panes resolved to `browser_path`. With a browser to
    /// run, the shell's `LAURA_BROWSER_URL` names a free port, where `cdp_proxy` serves Laura's
    /// browser, so the agent's browser tools reach the panes' pages.
    pub fn spawn_web(
        mut cmd: CommandBuilder,
        rows: u16,
        cols: u16,
        browser_path: Result<PathBuf, String>,
    ) -> Result<Tab> {
        let proxy = match browser_path {
            Ok(_) => Some(std::net::TcpListener::bind(("127.0.0.1", 0))?),
            Err(_) => None,
        };
        let port = match &proxy {
            Some(l) => Some(l.local_addr()?.port()),
            None => None,
        };
        if let Some(port) = port {
            cmd.env("LAURA_BROWSER_URL", browser::endpoint(port));
        }
        let mut tab = Tab::spawn(cmd, rows, cols)?;
        if let Some(l) = proxy {
            tab.captures = Some(cdp_proxy::serve(l, tab.chrome_port.clone()));
        }
        (tab.web, tab.browser_path, tab.browser_port) = (true, browser_path, port);
        Ok(tab)
    }

    /// Append one event to this tab's journal, if a session has been named (`ready`). Best-effort.
    /// The one place that journals an event, so each command, say and review that the History
    /// lists gets its row here.
    pub(super) fn log_event(&mut self, event: Event) {
        let path = event
            .pane()
            .and_then(|pane| self.panels.get(&pane))
            .map(|p| p.path.clone());
        if let Some(j) = &self.journal {
            // The user's close, link click or replay runs the agent's commands too.
            let by = if !event.verb().is_empty() && !self.history.is_agent() {
                Actor::User
            } else {
                Actor::Agent
            };
            j.log(&event, path.as_deref(), by);
        }
        self.history.push(&event, path);
    }

    /// The agent's latest `say` in this session, with a count that names it over the tab's life.
    pub fn latest_say(&self) -> Option<(u64, &str)> {
        self.history.latest_say()
    }

    /// The terminal that takes pane `pane`'s keys: the shell, or an editor pane's Neovim in its
    /// editor view. `None` for a file pane, or an editor pane in its file view.
    pub fn pane_pty(&self, pane: PaneId) -> Option<&PtyTab> {
        if pane == PTY_PANE {
            return Some(&self.pty);
        }
        self.editors
            .get(&pane)
            .filter(|e| e.editor_view)
            .map(|e| &e.pty)
    }

    /// `Shift+S`'s gates, checked again on `Enter`.
    fn review_gate(&self, pane: PaneId) -> Result<(), String> {
        self.file_view(pane)?;
        let p = self.panels.get(&pane).ok_or_else(|| no_pane(pane))?;
        self.shell_gate().map_err(ShellShut::review_notice)?;
        if p.thread_count() == 0 {
            return Err(NO_THREADS.into());
        }
        Ok(())
    }

    /// The shell takes what the user submits: it runs, and the agent ran `laura ready`.
    fn shell_gate(&self) -> Result<(), ShellShut> {
        // A dead shell's PTY can still take the write, so a submit would clear the threads.
        if self.pty.has_exited() {
            return Err(ShellShut::Stopped);
        }
        if !self.agent {
            return Err(ShellShut::NotReady);
        }
        Ok(())
    }

    /// The agent asks in the shell: a paste would answer its permission prompt or question, so
    /// Laura holds it, and the caller keeps the user's text.
    fn turn_gate(&self) -> Result<(), String> {
        if self.turn.asking() {
            return Err(held_notice(&self.shell_name()));
        }
        Ok(())
    }

    /// `laura hook` with a clear's `SessionStart`: after `/clear` or a plan's "Yes, clear
    /// context", Claude Code goes on in `session`, so Laura starts that session as `ready` does,
    /// with the same agent name and session label, and the answer tells the new chat where it
    /// runs. Only while the agent's chat runs, not after it exits.
    pub(super) fn clear(&mut self, session: String, area: Rect) -> Response {
        match &self.journal {
            Some(j) if matches!(self.chat, Chat::Live) => {
                let agent = j.agent();
                self.ready(Some(session), agent, self.title.clone(), area)
            }
            _ => Response::Ok,
        }
    }

    /// `laura hook`: the hook `event` moves the agent's turn on, and journals the prompt or the
    /// response `text`, only from the journal's session, so a `claude -p` that runs in the shell
    /// leaves the turn and the journal as they are. Another session's prompt waits for its `ready`.
    pub(super) fn hook(
        &mut self,
        event: &str,
        session: Option<&str>,
        reason: Option<&str>,
        call: Option<u64>,
        text: Option<String>,
    ) {
        tracing::debug!(event, session, "hook");
        let Some(path) = session.map(session_path) else {
            return;
        };
        if self.journal.as_ref().is_none_or(|j| j.path() != path) {
            if let ("UserPromptSubmit", Some(t)) = (event, text) {
                self.held = Some((path, t));
            }
            return;
        }
        // An exit, not a clear: a clear in another chat mustn't start a session, but a resume of
        // this one takes the hooks again.
        self.chat = if event == "SessionEnd" && reason != Some("clear") {
            Chat::Exited
        } else {
            Chat::Live
        };
        self.turn.hook(event, call, text.as_deref());
        match (event, text) {
            ("UserPromptSubmit", Some(t)) => self.prompt(t),
            ("Stop", Some(t)) if !t.trim().is_empty() => {
                self.log_event(Event::Response { body: t })
            }
            _ => {}
        }
    }

    /// The user's prompt `body` in the journal's chat, unless Laura wrote it (`own_record`).
    pub(super) fn prompt(&mut self, body: String) {
        if !body.trim().is_empty() && !own_record(&body) {
            self.log_event(Event::Prompt { body });
        }
    }

    /// The agent's turn (`turn.rs`), for the web app's shell button.
    pub(crate) fn turn(&self) -> &turn::Turn {
        &self.turn
    }

    /// A send may keep the focus on the panes only while a hook tells the turn: without hooks,
    /// the user goes to the shell to see what the paste did. The layout frame's `stay`.
    pub(crate) fn can_stay(&self) -> bool {
        self.turn != turn::Turn::Unknown
    }

    /// A send with `after` keeps the focus where it is (`Ctrl+Enter`, `can_stay`).
    fn stays(&self, after: After) -> bool {
        after == After::Stay && self.can_stay()
    }

    /// `Shift+S` → `Enter`: write pane `pane`'s inline review with `body` into the shell and
    /// journal it. A sent review closes the draft, returns an editor pane to its editor view, and
    /// moves the focus as `after` says; a failed one keeps the threads and the draft for a retry.
    fn submit(&mut self, pane: PaneId, body: &str, after: After) -> Result<(), Error> {
        self.review_gate(pane)?;
        self.turn_gate()?;
        let bells = self.pty.bells();
        let pty = &self.pty;
        let p = self
            .panels
            .get_mut(&pane)
            .expect("review_gate found the pane");
        // Read the count first: a sent review clears the threads.
        let (path, comments) = (p.path.clone(), p.thread_count());
        let mut block = String::new();
        let res = p.submit_review(pane, body, |r| {
            block = r.into();
            paste_into_shell(pty, r)
        });
        self.log_event(Event::Review {
            pane,
            path,
            comments,
            body: body.into(),
            block,
            error: res.as_ref().err().map(|e| e.to_string()),
        });
        // The cause is in the journal; the notice stays fixed.
        res.map_err(|_| Error::SubmitFailed)?;
        self.submitted(pane, bells, after);
        Ok(())
    }

    /// `Ctrl+Enter` in the comment box: `text` on `line` of pane `pane`, as `Enter` adds it, then
    /// that line's thread alone written into the shell as an inline review; the pane keeps its
    /// other threads. A failed one keeps the comment in its thread and the draft, so a retry edits
    /// the same comment.
    fn submit_thread(
        &mut self,
        pane: PaneId,
        line: u32,
        text: String,
        after: After,
    ) -> Result<(), Error> {
        if text.trim().is_empty() {
            return Err(NO_THREADS.into());
        }
        self.file_view(pane)?;
        self.shell_gate().map_err(ShellShut::review_notice)?;
        self.turn_gate()?;
        let bells = self.pty.bells();
        let pty = &self.pty;
        let p = self.panels.get_mut(&pane).ok_or_else(|| no_pane(pane))?;
        if p.diff_view {
            return Err(NO_COMMENT_IN_DIFF.into());
        }
        p.set_cursor_line(line);
        p.author_note(text);
        let path = p.path.clone();
        let mut block = String::new();
        let res = p.submit_thread(pane, |r| {
            block = r.into();
            paste_into_shell(pty, r)
        });
        self.log_event(Event::Review {
            pane,
            path,
            comments: 1,
            body: String::new(),
            block,
            error: res.as_ref().err().map(|e| e.to_string()),
        });
        res.map_err(|_| Error::ThreadFailed)?;
        self.submitted(pane, bells, after);
        Ok(())
    }

    /// The Reply field under a say: `text` written into the shell as an inline review is, under a
    /// `[laura reply]` block that quotes the say at `at`, and journaled. The block names the say,
    /// and keeps a reply that starts with `/` or `!` from running a command at the agent's prompt
    /// (#328). A sent reply opens the drawer on the shell, where the agent answers, unless it stays
    /// (`after`); an empty one writes nothing.
    fn reply(&mut self, text: &str, at: Option<u64>, after: After) -> Result<(), Error> {
        if text.trim().is_empty() {
            return Ok(());
        }
        self.shell_gate().map_err(ShellShut::reply_notice)?;
        self.turn_gate()?;
        let bells = self.pty.bells();
        // A `ready` that cleared the History drops the say, and the block names none; a say with
        // no text, only code, has no quote to name it by.
        let quote = at
            .and_then(|at| self.history.say_at(at))
            .map(panel::say_quote)
            .filter(|q| !q.is_empty());
        let block = match quote {
            Some(q) => format!("{} · re: \"{q}\"]\n{text}", panel::REPLY_HEAD),
            None => format!("{}]\n{text}", panel::REPLY_HEAD),
        };
        let res = paste_into_shell(&self.pty, &block);
        self.log_event(Event::Reply {
            body: text.into(),
            error: res.as_ref().err().map(|e| e.to_string()),
        });
        res.map_err(|_| REPLY_FAILED)?;
        if self.stays(after) {
            self.wait.answered(bells);
            return Ok(());
        }
        // Before `answered`, which ends the say that opens the drawer on the shell.
        self.go_to_shell();
        self.answered(bells);
        Ok(())
    }

    /// After pane `pane`'s sent inline review: an editor pane back to its editor view once no
    /// thread is left, the draft closed, and the wait answered as of `bells`. Unless it stays
    /// (`after`), the focus goes to the shell and the drawer opens.
    fn submitted(&mut self, pane: PaneId, bells: u64, after: After) {
        let left = self.panels.get(&pane).is_some_and(|p| p.thread_count() > 0);
        if let Some(e) = self.editors.get_mut(&pane).filter(|_| !left) {
            e.editor_view = true;
        }
        self.close_draft();
        if self.stays(after) {
            // The drawer stays as it is, also minimized over the start canvas.
            self.wait.answered(bells);
            return;
        }
        self.focus = PTY_PANE;
        self.answered(bells);
    }

    /// A say came since the user last sent a message (`Wait::said`): the shell button shows it.
    pub(crate) fn said(&self) -> bool {
        self.wait.said()
    }

    /// The shell waits with no say since the user last sent a message (`Wait::unsaid`).
    pub(crate) fn unsaid(&self) -> bool {
        self.wait.unsaid()
    }

    /// Per-frame upkeep before drawing `content`: take `pending_focus`, move focus off a closed
    /// pane, resize the shell and each editor pane's Neovim to its rect once the user's drag
    /// settled. Returns the rects.
    pub fn tick(&mut self, content: Rect) -> HashMap<PaneId, Rect> {
        if let Some(id) = self.pending_focus.take() {
            self.focus = id;
        }
        if self.focus != PTY_PANE && !self.panels.contains_key(&self.focus) {
            self.focus = self.fallback_focus();
        }
        let rect_map = self.rects(content);
        if !self.settled() {
            return rect_map;
        }
        let pty_inner = self.inner(rect_map.get(&PTY_PANE).copied().unwrap_or(content));
        let (rows, cols) = self
            .shell_size
            .unwrap_or((pty_inner.height, pty_inner.width));
        self.resize_to(rows, cols);
        for (id, r) in &rect_map {
            let inner = self.inner(*r);
            if let Some(e) = self.editors.get_mut(id) {
                e.resize(inner.height, inner.width);
            }
        }
        rect_map
    }

    /// No drag step on a line between panes within `RESIZE_SETTLE`.
    fn settled(&self) -> bool {
        self.dragged.is_none_or(|t| t.elapsed() >= RESIZE_SETTLE)
    }

    /// Inside pane rect `r`'s border. The web app's pane header takes two rows, so there the
    /// border is 2 rows on top and 1 below; the TUI's is 1 and 1.
    fn inner(&self, r: Rect) -> Rect {
        if self.web {
            Rect {
                x: r.x + 1,
                y: r.y + 2,
                width: r.width.saturating_sub(2),
                height: r.height.saturating_sub(3),
            }
        } else {
            r.inner(Margin::new(1, 1))
        }
    }

    /// The web app shows the shell in the drawer, over the other panes or the start canvas: the
    /// user didn't dock it. The TUI always shows the shell as a pane.
    pub fn drawer_in_use(&self) -> bool {
        self.web && !self.docked
    }

    /// The web app shows the start canvas: no pane but the shell is open. The TUI has no canvas.
    pub(crate) fn canvas_shown(&self) -> bool {
        self.canvas_in(&self.layout)
    }

    /// Whether tree `l` leaves the canvas showing; `dry_run_open` and `fit_ratio` draw a probe tree.
    fn canvas_in(&self, l: &Layout) -> bool {
        self.web && *l == Layout::Pane(PTY_PANE)
    }

    /// The tree that `l` draws: without the shell's leaf while the shell is in the drawer. The
    /// shell's leaf stays in `layout`, so its rules hold.
    fn shown<'a>(&self, l: &'a Layout) -> Cow<'a, Layout> {
        match self.drawer_in_use().then(|| l.without(PTY_PANE)).flatten() {
            Some(rest) => Cow::Owned(rest),
            None => Cow::Borrowed(l),
        }
    }

    /// Each pane's rect in `l` at `area`. The drawer floats over the panes, so the shell gets the
    /// whole area. A docked shell alone takes its left `DOCK`%, beside the canvas.
    fn tree_rects(&self, l: &Layout, area: Rect) -> HashMap<PaneId, Rect> {
        if self.docked && self.canvas_in(l) {
            return HashMap::from([(PTY_PANE, split_rect(area, Dir::Horizontal, DOCK).0)]);
        }
        let mut map = rects(&self.shown(l), area);
        map.entry(PTY_PANE).or_insert(area);
        map
    }

    /// The lines between the panes that the workspace shows at `area`, which the user drags. None
    /// beside the start canvas, which isn't a pane.
    pub fn handles(&self, area: Rect) -> Vec<Handle> {
        if self.canvas_shown() {
            return vec![];
        }
        self.shown(&self.layout).handles(area)
    }

    /// Each pane's rect at `area`: the one source of geometry for drawing and for overflow.
    pub fn rects(&self, area: Rect) -> HashMap<PaneId, Rect> {
        self.tree_rects(&self.layout, area)
    }

    /// The pane that takes the focus when the focused pane goes: the first other pane while the
    /// drawer is in use, so a close doesn't open the drawer, else the shell.
    fn fallback_focus(&self) -> PaneId {
        match self.first_pane() {
            Some(id) if self.drawer_in_use() => id,
            _ => PTY_PANE,
        }
    }

    /// The first pane but the shell, in the layout's order.
    fn first_pane(&self) -> Option<PaneId> {
        self.layout
            .order()
            .into_iter()
            .find(|id| self.panels.contains_key(id))
    }

    /// The shell's name: the `--agent` name of the latest `laura ready`, else `shell`.
    pub fn shell_name(&self) -> String {
        self.journal
            .as_ref()
            .and_then(Journal::agent)
            .unwrap_or_else(|| "shell".into())
    }

    /// The focused panel, if a panel (not the PTY) has focus.
    pub fn focused_panel(&self) -> Option<&Panel> {
        (self.focus != PTY_PANE)
            .then_some(self.focus)
            .and_then(|id| self.panels.get(&id))
    }

    /// The user sent the agent a message (an `Enter` in the shell, an inline review, a reply): the
    /// wait and the say end. `bells` is the count the answer covers, read before the write reaches
    /// the shell, so a bell after the answer is a new wait.
    fn answered(&mut self, bells: u64) {
        self.wait.answered(bells);
        self.open_drawer();
    }

    /// The user typed or pasted into the shell with no message yet: the wait ends, the say stays.
    fn typed(&mut self, bells: u64) {
        self.saw(bells);
        self.open_drawer();
    }

    /// The user saw the shell: a move into the shell (`Focus`, `Close`, the lock, an overlay's
    /// close) or `Seen`, with `bells` read at arrival. The wait ends; a say since the user's last
    /// message still counts.
    fn saw(&mut self, bells: u64) {
        self.wait.saw(bells);
    }

    /// The web app's `seen` of wait `wait` (`Wait::seen`).
    fn seen(&mut self, wait: u64) {
        self.wait.seen(wait, self.pty.bells());
    }

    /// A new wait began: Laura journals it. The drawer keeps its view.
    fn wait_began(&mut self) {
        self.log_event(Event::Wait {
            said: self.wait.said(),
        });
    }

    /// The drawer shows the shell, not the History: until the user flips it (`Ctrl+.`), and while
    /// the lock is on, which sends the keystrokes to the shell.
    pub fn drawer_shows_shell(&self) -> bool {
        self.modes.drawer == DrawerView::Shell || self.locked()
    }

    /// The keystrokes go to the shell: the shell has the focus, or the lock is on over a pane
    /// with no terminal of its own.
    pub(super) fn keys_to_shell(&self) -> bool {
        self.focus == PTY_PANE || (self.locked() && self.pane_pty(self.focus).is_none())
    }

    /// The web app shows the drawer open, over the panes or the start canvas, unless the user
    /// minimized it: the layout frame's `drawer_open`.
    pub(crate) fn drawer_open(&self) -> bool {
        self.drawer_in_use() && self.keys_to_shell() && !self.drawer_minimized()
    }

    /// The user's `Focus` on pane `pane`, the shell included, which opens a minimized drawer. A move
    /// into the shell, or the open of a minimized drawer, while the shell button shows a say opens
    /// the drawer on the shell, where the user answers; otherwise the drawer, or the docked shell on
    /// the user's click, keeps its view.
    pub(super) fn focus_by_user(&mut self, pane: PaneId) -> Result<(), Error> {
        if pane != PTY_PANE && !self.panels.contains_key(&pane) {
            return Err(no_pane(pane).into());
        }
        let opens = self.away_from_shell();
        if pane == PTY_PANE && opens && self.said() && self.drawer_in_use() {
            self.modes.drawer = DrawerView::Shell;
        }
        self.open_drawer();
        self.focus = pane;
        self.left_shell();
        // The user's move into the shell: the user sees the agent.
        if pane == PTY_PANE {
            self.saw(self.pty.bells());
        }
        Ok(())
    }

    /// Away from the shell, or minimized: `Ctrl+.` and `Ctrl+\`` open the drawer as `Focus` does.
    fn away_from_shell(&self) -> bool {
        self.focus != PTY_PANE || self.drawer_minimized()
    }

    /// `Ctrl+.`, `Ctrl+\``, the shell button from a pane and `Enter` in the Reply field: the focus
    /// goes to the shell as `Focus` moves it, and while the shell button shows a say, the docked
    /// shell shows the shell too.
    fn go_to_shell(&mut self) {
        if self.docked && self.said() {
            self.modes.drawer = DrawerView::Shell;
        }
        self.focus_by_user(PTY_PANE)
            .expect("the shell is always a pane");
    }

    /// `Ctrl+.`: away from the shell, or with the drawer minimized, the drawer opens on the shell
    /// as `go_to_shell` does; on the shell, the drawer flips between the History and the shell.
    pub(super) fn flip_drawer(&mut self) {
        if self.away_from_shell() {
            return self.go_to_shell();
        }
        self.modes.drawer = match self.modes.drawer {
            DrawerView::History => DrawerView::Shell,
            DrawerView::Shell => DrawerView::History,
        };
    }

    /// `Ctrl+\`` and the shell button: away from the shell, or with the drawer minimized, the drawer
    /// opens on the shell as `go_to_shell` does. On the shell over the start canvas, the drawer
    /// minimizes; else the focus moves to pane `to`, the pane the user left, or the first pane.
    pub(super) fn toggle_drawer(&mut self, to: Option<PaneId>) {
        if self.away_from_shell() {
            return self.go_to_shell();
        }
        if self.drawer_in_use() && self.canvas_shown() {
            return self.minimize_drawer();
        }
        let to = to.filter(|p| self.panels.contains_key(p));
        if let Some(p) = to.or_else(|| self.first_pane()) {
            self.focus_by_user(p).expect("the pane is open");
        }
    }

    /// The History's rows, a count that changes with them, and that count at the last change
    /// that was not an append (`history.rs`).
    pub(crate) fn history(&self) -> (&[history::Row], u64, u64) {
        (self.history.rows(), self.history.seq(), self.history.full())
    }

    /// The bell's wait (`wait.rs`), for the shell button and `seen`.
    pub fn waiting(&self) -> bool {
        self.wait.waiting()
    }

    /// Whether the agent waits, works or idles (`status.rs`), for each list of workspaces.
    pub fn status(&self) -> Status {
        Status::new(self.wait.waiting(), &self.turn)
    }

    /// The bell count that names the current wait, for the web app's `seen`.
    pub(crate) fn wait_id(&self) -> u64 {
        self.wait.id()
    }

    /// Drain queued requests, live-reloading panels before each so it resolves against current disk, then applying it and replying. `area` is the current draw area (for `Layout`/dry-run reports).
    /// Returns whether anything changed: a message applied, a file reloaded or froze, a Neovim exited.
    pub fn drain(&mut self, area: Rect) -> bool {
        self.area = area;
        self.left_shell();
        // Before the hold: a bell while the user types a comment still counts.
        if self.wait.bell(self.pty.bells()) {
            self.wait_began();
        }
        // Before the hold: a frame or an exited browser doesn't wait for the user's draft.
        let browsed = self.poll_browsers();
        // Before the hold: Claude Code waits for `laura hook` to exit.
        let hooked = self.take_hooks(area);
        if self.held() {
            return browsed || hooked;
        }
        let started = self.poll_start(area);
        // An exited Neovim closes its pane, unless it holds threads: then it stays a file pane.
        let exited: Vec<PaneId> = self
            .editors
            .iter()
            .filter(|(_, e)| e.pty.has_exited())
            .map(|(id, _)| *id)
            .collect();
        let mut changed = browsed || hooked || started || !exited.is_empty();
        for id in exited {
            self.editors.remove(&id);
            if self.panels.get(&id).is_some_and(|p| p.thread_count() == 0) {
                self.close_pane(Some(id));
            }
        }
        loop {
            // Catch up to disk before each message: one sent right after an edit must see the new content.
            for p in self.panels.values_mut() {
                // A freeze returns false, so compare `source_changed` too.
                let frozen = p.source_changed;
                changed |= p.reload_if_changed() || p.source_changed != frozen;
            }
            // While Laura's browser starts, the agent's requests wait, as for a hold.
            if self.starting.is_some() {
                break;
            }
            let Ok((msg, reply)) = self.rx.try_recv() else {
                break;
            };
            // An `open <url>` that can open a page waits for Laura's browser to start. A gate error
            // falls through to `apply`, which returns it.
            let opens_page = matches!(
                &msg,
                Message::Open { path, dry_run: false, highlight: None, diff: false, edit: false, .. }
                    if browser::is_url(path)
            );
            if opens_page && self.browser.is_none() && self.start_browser(None).is_ok() {
                self.parked = Some((msg, reply));
                break;
            }
            let resp = self.apply(msg, area);
            // A move away and back within one drain still forgets the unlock's pane.
            self.left_shell();
            reply.send(&resp);
            changed = true;
        }
        // Every change to a thread (comment, submit, `Ctrl+R`, freeze) reaches Neovim from here.
        for (id, e) in &mut self.editors {
            if let Some(p) = self.panels.get(id) {
                e.push(p);
            }
        }
        changed
    }

    /// Apply and answer each `laura hook` that waits on the socket; true if one came.
    fn take_hooks(&mut self, area: Rect) -> bool {
        let mut took = false;
        while let Ok((msg, reply)) = self.hooks.try_recv() {
            reply.send(&self.apply(msg, area));
            took = true;
        }
        took
    }

    /// Close a pane (default: the focused panel). Shared by the `close` verb and the `x` key, so
    /// both refuse to drop unsaved Neovim edits.
    pub fn close_pane(&mut self, pane: Option<PaneId>) -> Response {
        let target = pane.or((self.focus != PTY_PANE).then_some(self.focus));
        let Some(target) = target else {
            return Response::Error {
                message: "no pane focused to close".into(),
            };
        };
        if let Err(e) = self.edits_guard(target) {
            return e;
        }
        match self.layout.remove(target) {
            Ok(()) => {
                // Before the remove, so the History's row names the pane's file.
                self.log_event(Event::Close {
                    pane: Some(target),
                    all: false,
                });
                if let Some(p) = self.panels.remove(&target) {
                    remove_if_temp(&p.path);
                }
                self.editors.remove(&target); // drop kills Neovim
                // Laura's browser keeps running, so the next browser pane opens fast.
                self.browsers.remove(&target);
                self.browser_sizes.remove(&target);
                if self.focus == target {
                    self.focus = self.fallback_focus();
                }
                // The start canvas comes back with the drawer open, also after a say minimized it.
                if self.canvas_shown() {
                    self.open_drawer();
                }
                Response::Ok
            }
            Err(message) => Response::Error { message },
        }
    }

    /// Refuse to kill pane `id`'s Neovim while it has unsaved edits.
    fn edits_guard(&self, id: PaneId) -> Result<(), Response> {
        match self.editors.get(&id) {
            Some(e) if e.modified() => Err(Response::Error {
                message: unsaved_message(id),
            }),
            _ => Ok(()),
        }
    }

    /// Why closing the tab would drop unsaved Neovim edits: the lowest-id editor pane with them,
    /// `(+N more)` for the rest. `None` when every Neovim is saved.
    pub fn unsaved_edits(&self) -> Option<String> {
        let ids: Vec<PaneId> = self
            .editors
            .iter()
            .filter(|(_, e)| e.modified())
            .map(|(&id, _)| id)
            .collect();
        let mut message = unsaved_message(*ids.iter().min()?);
        if ids.len() > 1 {
            message += &format!(" (+{} more)", ids.len() - 1);
        }
        Some(message)
    }

    /// The lowest-id editor pane with unsaved edits.
    fn unsaved_pane(&self) -> Option<PaneId> {
        self.editors
            .iter()
            .filter(|(_, e)| e.modified())
            .map(|(&id, _)| id)
            .min()
    }

    /// True when the shell exited and no Neovim has unsaved edits. Until then, show the first
    /// editor pane with unsaved edits in the editor view, focus it and show `SHELL_EXITED`, once
    /// per pane: again only after the user saves or quits that pane's Neovim.
    pub fn shell_done(&mut self) -> bool {
        if !self.pty.has_exited() {
            return false;
        }
        let Some(id) = self.unsaved_pane() else {
            return true;
        };
        let shown = self
            .shell_exit_pane
            .and_then(|p| self.editors.get(&p))
            .is_some_and(|e| e.modified());
        if !shown {
            self.shell_exit_pane = Some(id);
            if let Some(e) = self.editors.get_mut(&id) {
                e.editor_view = true;
            }
            self.focus = id;
            self.notices.push((Some(id), SHELL_EXITED.into()));
        }
        false
    }

    /// The lowest-id pane other than `except` that shows `path`.
    fn showing(&self, path: &str, except: PaneId) -> Option<PaneId> {
        let this = normalized(path);
        self.panels
            .iter()
            .filter(|(id, p)| **id != except && normalized(&p.path) == this)
            .map(|(id, _)| *id)
            .min()
    }

    /// The PTY's size (rows, cols) now, which is the size of the shell's saved screen.
    pub fn pty_size(&self) -> (u16, u16) {
        self.pty_size
    }

    /// Resize the PTY only when its draw area changed, else the shell wraps wrong.
    pub fn resize_to(&mut self, rows: u16, cols: u16) {
        if (rows, cols) != self.pty_size {
            self.pty_size = (rows, cols);
            self.pty.resize(rows, cols);
        }
    }
}

/// Delete the tab's `laura tail` spools and release its socket. The listener thread blocks in `accept` and only learns `rx` is gone
/// from a failed send, so the pipe outlives the tab until a request wakes it, and a stale
/// `LAURA_TAB` reads that request's dropped reply as success. A self-connect wakes the accept,
/// and the drop joins the thread: the request's reply comes before the thread drops the
/// listener, so without the join a client could still connect to the closed tab.
impl Drop for Tab {
    fn drop(&mut self) {
        for p in self.panels.values() {
            remove_if_temp(&p.path);
        }
        self.chrome_port.store(0, Ordering::SeqCst);
        // `rx` first: alive, it would take the wake-up request and `request` would wait on a reply.
        self.rx = channel().1;
        // A failed wake-up leaves the thread in `accept`, where a join would block for good.
        if protocol::request(&self.socket, &Message::Layout).is_ok()
            && let Some(thread) = self.listener.take()
        {
            let _ = thread.join();
        }
    }
}

/// Write `text` into the shell as one bracketed paste and press `Enter`, so the agent CLI reads it
/// as one message. An inline review writes this way.
fn paste_into_shell(pty: &PtyTab, text: &str) -> std::io::Result<()> {
    pty.write(&bracketed_paste(text, true))
}

/// `Shift+S`, `Ctrl+Enter` or a reply while the agent asks in the shell.
pub fn held_notice(agent: &str) -> String {
    format!("⚠ {agent} is waiting for you in the shell. Answer it there, then send again.")
}

/// The unsaved-edits refusal, shared by a pane's close and the workspace's quit.
fn unsaved_message(id: PaneId) -> String {
    format!("pane #{id} has unsaved edits in Neovim — save (:w) or quit Neovim first")
}
