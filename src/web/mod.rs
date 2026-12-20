//! The web app (#88): `laura` serves one workspace to a browser tab over a websocket.
//!
//! Threads own the sockets; the loop that owns the `Tab` talks to the active view only through a
//! channel pair in `sync`.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{
    Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError, TrySendError, channel,
    sync_channel,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use tungstenite::Message;
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::http::{HeaderValue, StatusCode};

use crate::http::{
    CSP, Connection, IDLE, REFERRER_POLICY, connection, foreign_subresource, idle, listen,
    next_head, nonce, nothing_yet, our_origin, pct_decode, pct_encode, peek_head, poll, respond_as,
    respond_framed, same, send_queue,
};
use crate::panel::cursor::{cursor_block, on_card, on_stop, step, toggle_block_threads};
use crate::panel::is_page;
use crate::platform::{redirect_page, shown_root, write_private};
use crate::protocol::{PTY_PANE, PaneId};
use crate::serve::{live, origins, record_path, workspaces_dir};
use crate::tab::Error;
use crate::{Panel, Rect, Tab, UserAction, view};

mod folder;
mod frames;
mod glance;
mod html;
use folder::FolderFiles;
use frames::{Canvas, layout_json, send_browsers, send_history, send_panes};
use glance::Glance;
use html::tag_lines;

/// The workspace's size until a view reports one.
pub const DEFAULT_AREA: Rect = Rect::new(0, 0, 120, 40);

/// Frames queued for a view's socket; a full queue drops the view, and the browser reconnects.
const OUTBOUND_BOUND: usize = 1024;

/// Path, content type, body. The files hold no workspace data, so they need no token.
pub(crate) const ASSETS: &[(&str, &str, &[u8])] = &[
    ("/", "text/html", include_bytes!("client/index.html")),
    (
        "/state.js",
        "text/javascript",
        include_bytes!("client/state.js"),
    ),
    (
        "/term.js",
        "text/javascript",
        include_bytes!("client/term.js"),
    ),
    (
        "/head.js",
        "text/javascript",
        include_bytes!("client/head.js"),
    ),
    (
        "/panes.js",
        "text/javascript",
        include_bytes!("client/panes.js"),
    ),
    (
        "/browser-pane.js",
        "text/javascript",
        include_bytes!("client/browser-pane.js"),
    ),
    (
        "/bottom.js",
        "text/javascript",
        include_bytes!("client/bottom.js"),
    ),
    (
        "/history.js",
        "text/javascript",
        include_bytes!("client/history.js"),
    ),
    (
        "/review.js",
        "text/javascript",
        include_bytes!("client/review.js"),
    ),
    (
        "/pages.js",
        "text/javascript",
        include_bytes!("client/pages.js"),
    ),
    (
        "/selector.js",
        "text/javascript",
        include_bytes!("client/selector.js"),
    ),
    (
        "/keys.js",
        "text/javascript",
        include_bytes!("client/keys.js"),
    ),
    (
        "/workspaces.js",
        "text/javascript",
        include_bytes!("client/workspaces.js"),
    ),
    (
        "/main.js",
        "text/javascript",
        include_bytes!("client/main.js"),
    ),
    ("/style.css", "text/css", include_bytes!("client/style.css")),
    (
        "/xterm.js",
        "text/javascript",
        include_bytes!("../../assets/web/xterm.js"),
    ),
    (
        "/xterm.css",
        "text/css",
        include_bytes!("../../assets/web/xterm.css"),
    ),
    (
        "/addon-webgl.js",
        "text/javascript",
        include_bytes!("../../assets/web/addon-webgl.js"),
    ),
    (
        "/addon-unicode11.js",
        "text/javascript",
        include_bytes!("../../assets/web/addon-unicode11.js"),
    ),
    (
        "/idiomorph.js",
        "text/javascript",
        include_bytes!("../../assets/web/idiomorph.js"),
    ),
    (
        "/fonts/Inter.woff2",
        "font/woff2",
        include_bytes!("../../assets/web/fonts/Inter.woff2"),
    ),
    (
        "/fonts/JetBrainsMono.woff2",
        "font/woff2",
        include_bytes!("../../assets/web/fonts/JetBrainsMono.woff2"),
    ),
    // The top bar's logo: Pebble, the Laura logo. The page's icon is the same mark, white in
    // dark mode.
    (
        "/logo.svg",
        "image/svg+xml",
        include_bytes!("../../assets/pebble.svg"),
    ),
    (
        "/favicon.svg",
        "image/svg+xml",
        include_bytes!("../../assets/favicon.svg"),
    ),
];

/// The image types the file route serves, by lowercased extension.
const IMAGES: &[(&str, &str)] = &[
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("svg", "image/svg+xml"),
    ("webp", "image/webp"),
    ("avif", "image/avif"),
    ("ico", "image/x-icon"),
];

/// What else an HTML page loads from its folder, by lowercased extension.
const PAGE_FILES: &[(&str, &str)] = &[
    ("css", "text/css"),
    ("js", "text/javascript"),
    ("mjs", "text/javascript"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
    ("ttf", "font/ttf"),
    ("otf", "font/otf"),
];

/// What one nonce serves: a folder, and for an HTML pane, the page's file name and tagged HTML.
struct Served {
    root: PathBuf,
    page: Option<(String, String)>,
}

/// The file route's nonces, shared by `sync` and the connection threads.
type Files = Arc<Mutex<HashMap<String, Served>>>;

/// Each routed pane's path, its file route's nonce and its URL: the file's folder for markdown,
/// the page for HTML.
type Bases = HashMap<PaneId, (String, String, String)>;

enum Inbound {
    Text(String),
    Bytes(Vec<u8>),
}

impl Inbound {
    fn len(&self) -> usize {
        match self {
            Inbound::Text(t) => t.len(),
            Inbound::Bytes(b) => b.len(),
        }
    }
}

enum Outbound {
    Text(String),
    Bytes(Vec<u8>),
}

impl From<Outbound> for Message {
    fn from(o: Outbound) -> Self {
        match o {
            Outbound::Text(s) => Message::text(s),
            Outbound::Bytes(b) => Message::binary(b),
        }
    }
}

/// One authenticated view: its frames in, Laura's frames out.
type Conn = (Receiver<Inbound>, SyncSender<Outbound>);

/// A file-rendered pane's last frame: its rows, cursor row, file (path and content hash) and threads,
/// for `rows` diffs and reloads.
type Sent = (Vec<String>, Option<usize>, (String, u64), String);

/// The active view: its channels, its PTY streams, and what Laura last sent it.
struct View {
    rx: Receiver<Inbound>,
    tx: SyncSender<Outbound>,
    /// Why `sync` drops the view, once it must.
    ended: Option<Ended>,
    /// Every PTY the view streams: the shell and each editor pane's Neovim.
    ptys: HashMap<PaneId, Receiver<Vec<u8>>>,
    layout: String,
    panes: HashMap<PaneId, Sent>,
    /// Each HTML pane's last `page` frame.
    pages: HashMap<PaneId, String>,
    /// Each browser pane's last `browser` frame.
    browsers: HashMap<PaneId, String>,
    /// The browser panes the view holds a frame of.
    framed: HashSet<PaneId>,
    /// The last `glance` frame.
    glance: Option<String>,
    /// The last `files` frame, while the pane selector is open.
    files: Option<Arc<str>>,
    /// The History's count (`Tab::history`) at the last `history` frame, and the rows the view holds.
    history: Option<(u64, usize)>,
    focus: PaneId,
    area: Rect,
    git_shown: bool,
}

impl View {
    /// A view with nothing sent yet, from its channels; `focus` is the workspace's now.
    fn new(rx: Receiver<Inbound>, tx: SyncSender<Outbound>, focus: PaneId) -> View {
        View {
            rx,
            tx,
            ended: None,
            ptys: HashMap::new(),
            layout: String::new(),
            panes: HashMap::new(),
            pages: HashMap::new(),
            browsers: HashMap::new(),
            framed: HashSet::new(),
            glance: None,
            files: None,
            history: None,
            focus,
            area: Rect::default(),
            git_shown: false,
        }
    }

    fn send(&mut self, o: Outbound) {
        if self.ended.is_some() {
            return;
        }
        match self.tx.try_send(o) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => self.end(Ended::Full),
            Err(TrySendError::Disconnected(_)) => self.end(Ended::Closed),
        }
    }

    /// `sync` drops the view at the end of the turn, for the first reason.
    fn end(&mut self, why: Ended) {
        self.ended.get_or_insert(why);
    }

    fn text(&mut self, v: Value) {
        self.send(Outbound::Text(v.to_string()));
    }
}

/// Why `sync` drops a view.
#[derive(Clone, Copy)]
enum Ended {
    /// The view's queue is full: the view stopped reading.
    Full,
    /// The view's socket closed.
    Closed,
    /// The view fell behind this terminal's bytes, which dropped its subscription.
    Lagging(PaneId),
}

impl std::fmt::Display for Ended {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Ended::Full => write!(f, "the view stopped reading"),
            Ended::Closed => write!(f, "the view's socket closed"),
            Ended::Lagging(id) => write!(f, "the view fell behind pane {id}'s terminal"),
        }
    }
}

/// The web app's server for one workspace. The loop that owns the `Tab` calls `sync` every frame.
pub struct WebServer {
    url: String,
    /// The page from `open_page`, until a view connects.
    page: Option<PathBuf>,
    conns: Receiver<Conn>,
    view: Option<View>,
    area: Option<Rect>,
    /// The folder Laura started in, canonical.
    root: PathBuf,
    files: Files,
    bases: Bases,
    /// When the workspace started, in Unix ms: of two records on one port, the newer one wins.
    started: u64,
    /// When the user last showed this workspace's browser tab, in Unix ms: the list's order.
    visited: u64,
    /// The `workspaces` frames from `watch`'s thread, the last one, which a new view gets, and
    /// the poke that has the thread read the records at once (a view connects or sends a visit).
    watch: Option<Receiver<String>>,
    poke: Option<Sender<()>>,
    workspaces: Option<String>,
    /// The drawer's height that the user set, in % of the workspace's, from the settings at the
    /// start; `None`: the start height on the canvas, else `DRAWER`.
    drawer: Option<u8>,
    canvas: StartCanvas,
    /// The file route of Laura's folder, which the README on the canvas loads its images from.
    root_base: String,
    /// The files in `root` that the pane selector lists.
    folder: FolderFiles,
}

impl WebServer {
    /// Bind `127.0.0.1` on `port` (`0`: a port the OS picks), mint a token, start accepting.
    pub fn bind(port: u16) -> Result<WebServer> {
        let listener = listen(port)?;
        let port = listener.local_addr()?.port();
        let token = nonce(32)?;
        let url = format!("http://127.0.0.1:{port}/?t={token}");
        let root = crate::platform::folder()?;
        let files = Files::default();
        let n = nonce(16)?;
        let root_base = format!("/f/{n}/");
        files.lock().unwrap_or_else(PoisonError::into_inner).insert(
            n,
            Served {
                root: root.clone(),
                page: None,
            },
        );
        let (join, conns) = channel();
        let shared = files.clone();
        crate::log::spawn("http-accept", move || {
            for stream in listener.incoming().filter_map(crate::log::accepted_http) {
                let (join, token, files) = (join.clone(), token.clone(), shared.clone());
                // A thread per connection: a socket that sends nothing can't block the rest.
                crate::log::spawn("http", move || {
                    if let Err(e) = serve(stream, &token, port, &join, &files) {
                        tracing::warn!(error = %e, "the connection ended");
                    }
                });
            }
        });
        let started = now_ms();
        Ok(WebServer {
            url,
            page: None,
            conns,
            view: None,
            area: None,
            root,
            files,
            bases: HashMap::new(),
            started,
            visited: started,
            watch: None,
            poke: None,
            workspaces: None,
            drawer: crate::settings::get("drawer")
                .as_ref()
                .and_then(Value::as_f64)
                .map(drawer_pct),
            canvas: StartCanvas::default(),
            root_base,
            folder: FolderFiles::default(),
        })
    }

    /// When the user last showed this workspace's browser tab, for `register`'s caller.
    pub fn visited(&self) -> u64 {
        self.visited
    }

    /// Write this workspace's record, which the Laura server and the other workspaces list. The
    /// record holds the token, so only the user can read it.
    pub fn register(
        &self,
        title: Option<&str>,
        status: crate::tab::Status,
        program: &str,
    ) -> Result<()> {
        let dir = workspaces_dir();
        let mut b = std::fs::DirBuilder::new();
        b.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        b.create(&dir)?;
        let root = crate::platform::strip_verbatim(self.root.clone());
        // shortcut: `waiting` is for a Laura 0.23 workspace or server that still runs; drop it in a later release.
        let waiting = status == crate::tab::Status::Waiting;
        let record = json!({"url": self.url, "root": root.to_string_lossy(), "pid": std::process::id(),
                            "title": title, "status": status, "waiting": waiting, "program": program,
                            "started": self.started, "visited": self.visited});
        write_private(
            &record_path(std::process::id()),
            record.to_string().as_bytes(),
        )
    }

    /// Tell the view which workspaces run, and whether a Laura server runs: a thread reads the
    /// records every 2 s, and at once when a view connects or sends a visit, and `sync` sends the `workspaces` frame when the list changes. The view
    /// then holds the other workspaces' tokens: the same user, the same files on disk.
    pub fn watch(&mut self) {
        let (tx, rx) = channel();
        let (poke, poked) = channel();
        let url = self.url.clone();
        crate::log::spawn("watch", move || {
            let mut last = String::new();
            loop {
                let mut list: Vec<Value> = live()
                    .iter()
                    .map(|w| {
                        let root = shown_root(Path::new(w["root"].as_str().unwrap_or("")));
                        json!({"url": w["url"], "title": w["title"], "root": root,
                               "program": w["program"], "status": w["status"],
                               "current": w["url"] == url.as_str()})
                    })
                    .collect();
                // This workspace first; the rest keep `live`'s order (stable sort).
                list.sort_by_key(|w| w["current"] != true);
                let frame = json!({"t": "workspaces", "list": list,
                                   "server": crate::serve::running()})
                .to_string();
                if frame != last {
                    if tx.send(frame.clone()).is_err() {
                        return; // the workspace ended
                    }
                    last = frame;
                }
                if let Err(RecvTimeoutError::Disconnected) =
                    poked.recv_timeout(Duration::from_secs(2))
                {
                    return; // the workspace ended
                }
            }
        });
        self.watch = Some(rx);
        self.poke = Some(poke);
    }

    /// Delete this workspace's record. A workspace that ends without it (`Ctrl+C`, a crash) leaves
    /// the record, which `live` deletes.
    pub fn unregister(&self) {
        if let Err(e) = std::fs::remove_file(record_path(std::process::id())) {
            tracing::debug!(error = %e, "the workspace's record stays");
        }
    }

    /// The URL to print: the bound address plus the token.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The page that opens this workspace in the user's browser ([`redirect_page`]).
    pub fn open_page(&mut self, dir: &Path) -> Result<PathBuf> {
        let path = redirect_page(dir, &self.url)?;
        self.page = Some(path.clone());
        Ok(path)
    }

    /// The last view's workspace size in cells, kept after the view disconnects so the shell
    /// doesn't resize when a tab closes; `None` until a view first reports one.
    pub fn area(&self) -> Option<Rect> {
        self.area
    }

    /// Take over from the old view if a new one connected, apply the view's queued user actions,
    /// forward PTY bytes, and send the panes whose HTML changed. `changed` is `drain`'s return
    /// this frame. Returns false once the user quits.
    pub fn sync(&mut self, tab: &mut Tab, changed: bool) -> bool {
        self.forward_workspaces();
        while let Ok(conn) = self.conns.try_recv() {
            self.take_over(tab, conn);
        }
        // Out of `self` for the turn, so the handlers can change the server's other fields.
        let Some(mut v) = self.view.take() else {
            return true;
        };
        let turn = self.read_inbound(&mut v, tab);
        // The view goes, so `send_frames` does not run `FolderFiles::pick` again to stop the walk.
        if turn.closed {
            tab.end_modes();
            self.folder.close();
            return !turn.quit;
        }
        self.send_frames(&mut v, tab, changed || turn.acted);
        if let Some(why) = v.ended {
            tracing::debug!(%why, "Laura dropped the view");
            tab.end_modes();
            self.folder.close();
        } else {
            self.view = Some(v);
        }
        !turn.quit
    }

    /// The newest `workspaces` frame from `watch`'s thread, to the view and for the next view.
    fn forward_workspaces(&mut self) {
        let fresh = self.watch.as_ref().and_then(|w| w.try_iter().last());
        if let Some(frame) = fresh {
            if let Some(v) = self.view.as_mut() {
                v.send(Outbound::Text(frame.clone()));
            }
            self.workspaces = Some(frame);
        }
    }

    /// A new view connected: it takes over from the old view, which gets `moved`.
    fn take_over(&mut self, tab: &mut Tab, (rx, tx): Conn) {
        // The token is in the browser now: the page has done its job.
        remove_page(self.page.take());
        if let Some(old) = self.view.take() {
            tracing::debug!("a new view takes over from the old view");
            // A takeover ends the old view's modes, so its draft holds the agent no more.
            tab.end_modes();
            if let Err(e) = old
                .tx
                .try_send(Outbound::Text(json!({"t": "moved"}).to_string()))
            {
                tracing::debug!(error = %e, "the old view gets no `moved`");
            }
        } else {
            tracing::debug!("a view joined");
        }
        // A new view starts with comment mode off, so Laura's browser turns it off too.
        for page in tab.browsers.values_mut() {
            page.comment = false;
            page.new_view();
        }
        let mut v = View::new(rx, tx, tab.focus);
        let help = view::help(tab.web);
        v.text(json!({"t": "strings", "help": help, "help_note": view::HELP_NOTE, "moved": view::MOVED,
                       "ended": view::ENDED, "root": shown_root(&self.root),
                       "draft": {"failed": crate::tab::SUBMIT_FAILED_WEB},
                       "narrow": "This pane is too small to show {name}. Make the window larger or close a pane."}));
        if let Some(frame) = &self.workspaces {
            v.send(Outbound::Text(frame.clone()));
        }
        // The kept frame can miss a visit to another workspace in the last 2 s.
        self.poke_watch();
        if let Err(e @ crate::editor::Error::NoNvim) = &tab.editor {
            v.text(json!({"t": "notice", "text": format!("⚠ {e}")}));
        }
        self.view = Some(v);
    }

    /// Every frame the view sent since the last turn.
    fn read_inbound(&mut self, v: &mut View, tab: &mut Tab) -> Turn {
        let mut turn = Turn::default();
        loop {
            match v.rx.try_recv() {
                Ok(Inbound::Text(t)) => self.on_text(v, tab, &t, &mut turn),
                Ok(Inbound::Bytes(b)) => on_bytes(tab, &b),
                Err(TryRecvError::Empty) => return turn,
                // The socket died (a closed tab): keep the workspace and its size.
                Err(TryRecvError::Disconnected) => {
                    tracing::debug!("the view's socket closed");
                    turn.closed = true;
                    return turn;
                }
            }
        }
    }

    /// One text frame from the view.
    fn on_text(&mut self, v: &mut View, tab: &mut Tab, t: &str, turn: &mut Turn) {
        let Ok(msg) = serde_json::from_str::<Value>(t) else {
            tracing::debug!(
                bytes = t.len(),
                "a frame from the view that Laura can't read"
            );
            return;
        };
        if msg.get("act").is_some() {
            turn.acted |= self.on_act(v, tab, msg);
        } else if msg.get("visit") == Some(&Value::Bool(true)) {
            self.on_visit();
        } else if let Some((cols, rows)) = msg.get("view").and_then(cells) {
            self.area = Some(Rect::new(0, 0, cols, rows));
        } else if let Some((cols, rows)) = msg.get("shell").and_then(cells) {
            tab.shell_size = Some((rows, cols));
        } else if let Some(size) = msg.get("size") {
            on_size(tab, size);
        } else if let Some(id) = msg.get("ack").and_then(Value::as_u64) {
            if let Some(page) = tab.browsers.get_mut(&id) {
                page.ack();
            }
        } else if msg.get("quit") == Some(&Value::Bool(true)) {
            turn.quit |= on_quit(v, tab);
        }
    }

    /// An `act`: apply it and reply with `acted`. Returns whether it applied.
    fn on_act(&mut self, v: &mut View, tab: &mut Tab, msg: Value) -> bool {
        let res = match serde_json::from_value::<UserAction>(msg) {
            // Input to a page changes only its frames: no reply, no layout.
            Ok(
                a @ (UserAction::BrowserMouse { .. }
                | UserAction::BrowserKey { .. }
                | UserAction::BrowserText { .. }
                | UserAction::BrowserBlur { .. }
                | UserAction::BrowserCommentMode { .. }
                | UserAction::BrowserReveal { .. }),
            ) => {
                if let Err(e) = tab.act(a) {
                    tracing::debug!(error = %e, "a page's input failed");
                }
                return false;
            }
            r => r.map_err(|e| crate::tab::Error::Text(e.to_string())),
        };
        let res = res.and_then(|a| self.apply_act(v, tab, a));
        let ok = res.is_ok();
        v.text(act_reply(res));
        ok
    }

    /// Apply `a`, the web app's way where it has one: the seed of a comment's draft. The layout
    /// frame's `draft` names its line and element.
    fn apply_act(
        &mut self,
        v: &mut View,
        tab: &mut Tab,
        a: UserAction,
    ) -> Result<Option<String>, Error> {
        let comment = match a {
            UserAction::BeginComment { pane } | UserAction::BrowserPick { pane, .. } => Some(pane),
            _ => None,
        };
        if let Some(pane) = comment {
            snap_to_block(tab, pane);
        }
        let handled = match a {
            UserAction::MoveCursor { pane, delta } => step(tab.panel_mut(pane)?, delta),
            UserAction::ToggleThread { pane, line: None } => {
                toggle_block_threads(tab.panel_mut(pane)?)
            }
            UserAction::DrawerHeight { percent } => {
                self.drawer = save_drawer(percent);
                // The web app showed the user's height before Laura took it: send the layout even
                // when the height ends where it was, after a step and a reset in one loop.
                v.layout.clear();
                true
            }
            _ => false,
        };
        if handled { Ok(None) } else { tab.act(a) }
    }

    /// Back from another tab: that workspace's visit can be newer than the kept frame.
    fn on_visit(&mut self) {
        self.visited = now_ms();
        self.poke_watch();
    }

    /// Have `watch`'s thread read the records at once.
    fn poke_watch(&self) {
        if let Some(p) = &self.poke
            && p.send(()).is_err()
        {
            tracing::warn!("the thread that reads the workspaces ended");
        }
    }

    /// Laura's frames for the turn: the layout, the terminals' bytes, the browser panes, the
    /// notices, and the file panes when anything changed (`dirty`).
    fn send_frames(&mut self, v: &mut View, tab: &mut Tab, changed: bool) {
        let area = self.area.unwrap_or(DEFAULT_AREA);
        let rects = tab.rects(area);
        let dirty = changed || v.focus != tab.focus || v.area != area;
        // Before `layout`, whose hint depends on a page's route.
        if dirty {
            reconcile(&mut self.bases, &self.files, &self.root, tab);
        }
        let canvas = self.canvas.pick(tab, &self.root, &self.root_base);
        // Before `layout`, so the canvas shows with its cards once Laura has read them.
        send_canvas(v, canvas, self.canvas.frame());
        send_files(v, self.folder.pick(tab, &self.root));
        // Before `layout`, so the drawer that turns to the History shows its rows.
        send_history(v, tab);
        let drawer = drawer_frame(self.drawer, canvas);
        let layout = layout_json(tab, &rects, area, &self.bases, canvas, drawer);
        if v.layout != layout {
            v.send(Outbound::Text(layout.clone()));
            v.layout = layout;
        }
        // After `layout`, so the browser has a pane's xterm before its first byte.
        send_ptys(v, tab);
        // Before the page's events: the web app resets a pane's typing on a new URL, then takes the
        // `editable` of the load that follows it.
        send_browsers(v, tab);
        send_browser_frames(v, tab);
        send_notices(v, tab);
        if dirty {
            send_panes(v, tab, &rects, &self.bases);
            (v.focus, v.area) = (tab.focus, area);
        }
        if !v.git_shown && crate::gitdiff::git_missing() {
            v.git_shown = true;
            v.text(json!({"t": "notice", "text": view::NO_GIT}));
        }
    }

    /// Send `{"t":"exit"}` and wait (briefly) for the connection thread to write it.
    pub fn close(mut self) {
        remove_page(self.page.take());
        let Some(View { rx, tx, .. }) = self.view.take() else {
            return;
        };
        tracing::debug!("the workspace ended: Laura closes the view");
        if let Err(e) = tx.try_send(Outbound::Text(json!({"t": "exit"}).to_string())) {
            tracing::debug!(error = %e, "the view gets no `exit`");
        }
        drop(tx);
        let deadline = Instant::now() + Duration::from_secs(1);
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
            }
        }
    }
}

/// Delete the page from `open_page`: once a view connects, the token is in the browser.
fn remove_page(page: Option<PathBuf>) {
    if let Some(page) = page
        && let Err(e) = std::fs::remove_file(&page)
    {
        tracing::debug!(error = %e, page = %page.display(), "the page stays");
    }
}

/// What one turn read from the view: the user's `y` to quit, an action applied, the socket died.
#[derive(Default)]
struct Turn {
    quit: bool,
    acted: bool,
    closed: bool,
}

/// The `acted` reply to an `act`, with a begun comment's seed.
fn act_reply(res: Result<Option<String>, Error>) -> Value {
    match res {
        Ok(seed) => json!({"t": "acted", "ok": true, "text": seed}),
        Err(Error::SubmitFailed) => {
            json!({"t": "acted", "ok": false,
                   "text": crate::tab::SUBMIT_FAILED_WEB, "retry": true})
        }
        Err(e @ Error::ThreadFailed) => {
            json!({"t": "acted", "ok": false, "text": e.to_string(), "retry": true})
        }
        Err(e) => json!({"t": "acted", "ok": false, "text": e.to_string()}),
    }
}

/// A new comment goes on the block's first line; on a stop, on that line; on a thread's card, it
/// joins that thread.
fn snap_to_block(tab: &mut Tab, pane: PaneId) {
    if let Ok(p) = tab.panel_mut(pane)
        && let Some(start) = cursor_block(p)
            .filter(|b| !on_card(p, b) && !on_stop(p, b))
            .map(|b| b.rows.start)
    {
        p.cursor = start;
    }
}

/// A binary frame: keystrokes for the terminal of the pane its first 8 bytes name.
fn on_bytes(tab: &mut Tab, b: &[u8]) {
    if let Some((id, bytes)) = b.split_first_chunk::<8>() {
        let pane = u64::from_be_bytes(*id);
        let input = UserAction::Input {
            pane,
            bytes: bytes.to_vec(),
        };
        if let Err(e) = tab.act(input) {
            tracing::debug!(error = %e, pane, "the view's keystrokes reach no terminal");
        }
    }
}

/// A browser pane's size in CSS pixels, and the screen's pixel ratio.
fn on_size(tab: &mut Tab, size: &Value) {
    let num = |k: &str| size.get(k).and_then(Value::as_f64);
    let (Some(id), Some(w), Some(h), Some(dpr)) = (num("id"), num("w"), num("h"), num("dpr"))
    else {
        return;
    };
    let id = id as PaneId;
    let size = (
        w.clamp(50.0, 4000.0) as u32,
        h.clamp(50.0, 4000.0) as u32,
        dpr.clamp(0.5, 4.0),
    );
    if tab.panels.get(&id).is_some_and(|p| p.browser) {
        tab.browser_sizes.insert(id, size);
    }
    if let Some(page) = tab.browsers.get_mut(&id) {
        page.resize(size);
    }
}

/// The user's `y` to the quit question. Again, after the `y`: edits made since still block it.
/// Returns whether the workspace quits.
fn on_quit(v: &mut View, tab: &Tab) -> bool {
    match tab.unsaved_edits() {
        None => true,
        Some(message) => {
            v.text(json!({"t": "notice", "text": message}));
            false
        }
    }
}

/// Each terminal's new bytes: the shell's and each editor pane's, with a replay for a new one.
fn send_ptys(v: &mut View, tab: &Tab) {
    v.ptys
        .retain(|id, _| *id == PTY_PANE || tab.editors.contains_key(id));
    let ptys = std::iter::once((PTY_PANE, &tab.pty))
        .chain(tab.editors.iter().map(|(id, e)| (*id, &e.pty)));
    for (id, pty) in ptys {
        if !v.ptys.contains_key(&id) {
            let (replay, rx) = pty.subscribe();
            v.send(Outbound::Bytes(framed(id, replay)));
            v.ptys.insert(id, rx);
        }
    }
    let (mut chunks, mut lagging) = (vec![], None);
    for (&id, rx) in &v.ptys {
        loop {
            match rx.try_recv() {
                Ok(b) => chunks.push(framed(id, b)),
                Err(TryRecvError::Empty) => break,
                // The reader dropped a full subscription: a fresh replay is the only way back.
                Err(TryRecvError::Disconnected) => {
                    lagging = Some(id);
                    break;
                }
            }
        }
    }
    if let Some(id) = lagging {
        v.end(Ended::Lagging(id));
    }
    for c in chunks {
        v.send(Outbound::Bytes(c));
    }
}

/// A browser pane's new frame, each page's last frame to a new view, and each page's events.
fn send_browser_frames(v: &mut View, tab: &mut Tab) {
    v.framed.retain(|id| tab.browsers.contains_key(id));
    for (&id, page) in &mut tab.browsers {
        let fresh = page.take_fresh();
        if (fresh || !v.framed.contains(&id))
            && let Some(f) = page.frame()
        {
            v.send(Outbound::Bytes(framed(id, f)));
            v.framed.insert(id);
        }
        for mut m in page.take_out() {
            m["id"] = id.into();
            v.text(m);
        }
    }
}

/// The workspace's notices, each on its pane when it has one.
fn send_notices(v: &mut View, tab: &mut Tab) {
    for (pane, text) in tab.notices.drain(..) {
        let mut m = json!({"t": "notice", "text": text});
        if let Some(pane) = pane {
            m["pane"] = pane.into();
        }
        v.text(m);
    }
}

/// The drawer's height before the user drags its grip, in % of the workspace's.
const DRAWER: u8 = 54;

/// The drawer's height over the canvas, before the user drags its grip: at least `START_ROWS` of
/// the shell, which hold an agent CLI's start screen, and at most `DRAWER`.
const START_DRAWER: u8 = 36;
const START_ROWS: u8 = 18;

/// The drawer's height for the layout frame, and the rows of the shell that the web app fits it to
/// (`null`: none). Only the canvas with no height from the user gets the start height.
fn drawer_frame(saved: Option<u8>, canvas: Option<Canvas>) -> (u8, Value) {
    match (saved, canvas) {
        (None, Some(_)) => (START_DRAWER, json!({"rows": START_ROWS, "max": DRAWER})),
        (h, _) => (h.unwrap_or(DRAWER), Value::Null),
    }
}

/// The canvas the view shows, which Laura picks again each time the canvas comes back, and the
/// `glance` frame for `Canvas::Glance`. A thread reads the glance: git and the journals can take
/// seconds in a big folder, and the workspace keeps running meanwhile.
#[derive(Default)]
struct StartCanvas {
    canvas: Option<Canvas>,
    glance: Option<String>,
    /// The glance frame from the thread that reads it, or `None` when no card has anything.
    pending: Option<Receiver<Option<String>>>,
}

impl StartCanvas {
    /// The canvas while `tab` shows one. `base` is the file route of the folder `root`. The
    /// glance's thread's answer turns `Glance` into `Calm` when no card has anything to show.
    fn pick(&mut self, tab: &Tab, root: &Path, base: &str) -> Option<Canvas> {
        if !tab.canvas_shown() {
            // Drops the receiver: a thread still reading finds no one to send to.
            *self = StartCanvas::default();
            return None;
        }
        if self.canvas.is_none() {
            self.canvas = Some(if crate::journal::reviewed() {
                let (tx, rx) = channel();
                let (root, base) = (root.to_path_buf(), base.to_string());
                crate::log::spawn("glance", move || {
                    // An error: the canvas went away while the thread read.
                    let _ = tx.send(Glance::of(&root, &base).map(|g| g.frame()));
                });
                self.pending = Some(rx);
                Canvas::Glance
            } else {
                Canvas::Start
            });
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                Ok(Some(f)) => (self.glance, self.pending) = (Some(f), None),
                // No card, or a thread that died.
                Ok(None) | Err(TryRecvError::Disconnected) => {
                    (self.canvas, self.pending) = (Some(Canvas::Calm), None)
                }
            }
        }
        self.canvas
    }

    /// The project at a glance's frame, once the thread has read it.
    fn frame(&self) -> Option<&String> {
        self.glance.as_ref()
    }
}

/// The project at a glance's frame, when it differs from the one the view has. Without a canvas the
/// view forgets its frame: the client shows skeleton cards when the canvas comes back, until the
/// frame comes again, changed or not (#251).
fn send_canvas(v: &mut View, canvas: Option<Canvas>, glance: Option<&String>) {
    if canvas.is_none() {
        v.glance = None;
    }
    if let Some(g) = glance
        && v.glance.as_ref() != Some(g)
    {
        v.send(Outbound::Text(g.clone()));
        v.glance = Some(g.clone());
    }
}

/// The folder's `files` frame, once each time the pane selector opens: the view forgets its frame
/// while the selector is closed.
fn send_files(v: &mut View, files: Option<&Arc<str>>) {
    match files {
        Some(f) if !v.files.as_ref().is_some_and(|s| Arc::ptr_eq(s, f)) => {
            v.send(Outbound::Text(f.to_string()));
            v.files = Some(f.clone());
        }
        Some(_) => {}
        None => v.files = None,
    }
}

/// A drawer height from the user or the file, within 20–85%.
fn drawer_pct(p: f64) -> u8 {
    p.clamp(20.0, 85.0).round() as u8
}

/// Save the drawer's height, or remove it for `None`; the height the user set.
fn save_drawer(percent: Option<f64>) -> Option<u8> {
    let h = percent.map(drawer_pct);
    // Best-effort: an unwritable file keeps the height for this workspace only.
    if let Err(e) = crate::settings::set("drawer", h.map(Value::from)) {
        tracing::warn!(error = %e, "the drawer's height isn't saved");
    }
    h
}

/// The time now, in Unix ms.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Give each markdown and HTML pane a file route, and drop the route of a pane that closed or
/// changed file. A markdown route serves the folder Laura started in when the file sits below it,
/// outside hidden folders, else the file's folder, so `../` reaches no further than one of those.
/// A page's route serves only the page's folder, which its scripts can read.
fn reconcile(bases: &mut Bases, files: &Files, root: &Path, tab: &Tab) {
    let mut files = files.lock().unwrap_or_else(PoisonError::into_inner);
    bases.retain(|id, (path, n, _)| {
        let keep = tab.panels.get(id).is_some_and(|p| p.path == *path);
        if !keep {
            files.remove(n);
        }
        keep
    });
    for (id, p) in &tab.panels {
        if bases.contains_key(id) || (!is_page(p) && p.blocks().is_empty()) {
            continue;
        }
        let Some(dir) = Path::new(&p.path)
            .canonicalize()
            .ok()
            .and_then(|f| f.parent().map(Path::to_path_buf))
        else {
            continue;
        };
        let Ok(n) = nonce(16) else {
            continue;
        };
        let segs: Option<Vec<&str>> = dir
            .strip_prefix(root)
            .ok()
            .filter(|_| !is_page(p))
            .and_then(|rel| {
                rel.iter()
                    .map(|c| c.to_str().filter(|c| segment(c)))
                    .collect()
            });
        let (served, segs) = match segs {
            Some(segs) => (root.to_path_buf(), segs),
            None => (dir.clone(), vec![]),
        };
        let mut base = format!("/f/{n}/");
        for s in segs {
            base.push_str(&pct_encode(s));
            base.push('/');
        }
        files.insert(
            n.clone(),
            Served {
                root: served,
                page: None,
            },
        );
        bases.insert(*id, (p.path.clone(), n, base));
    }
    // The URL changes with the content, so the frame reloads. A frozen pane's content is its
    // snapshot, so its page holds until `Ctrl+R`.
    for (id, p) in tab.panels.iter().filter(|(_, p)| is_page(p)) {
        let Some((_, n, url)) = bases.get_mut(id) else {
            continue;
        };
        let Some(served) = files.get_mut(n.as_str()) else {
            continue;
        };
        let Some(name) = Path::new(&p.path).file_name().and_then(|f| f.to_str()) else {
            continue;
        };
        let page = format!("/f/{n}/{}?v={:016x}", pct_encode(name), content_hash(p));
        if *url != page {
            // The block keeps `lauraDraw` out of the page's globals.
            let script = concat!(
                "<script>{\n",
                include_str!("client/draw.js"),
                "\n",
                include_str!("client/page.js"),
                "\n}</script>"
            );
            let html = tag_lines(&p.content, script);
            served.page = Some((name.to_string(), html));
            *url = page;
        }
    }
}

/// The pane's content hash, which changes when Laura reloads the file.
fn content_hash(p: &Panel) -> u64 {
    let mut h = DefaultHasher::new();
    p.content.hash(&mut h);
    h.finish()
}

/// A path segment the file route serves: not empty, not hidden, no separator, drive or NUL.
fn segment(s: &str) -> bool {
    !s.is_empty() && !s.starts_with('.') && !s.contains(['/', '\\', ':', '\0'])
}

/// A `view` or `shell` message's `cols` and `rows`, clamped: a minimized window or a hostile frame
/// can't size the shell to 0.
fn cells(size: &Value) -> Option<(u16, u16)> {
    let dim = |k: &str, lo: u64, hi: u64| {
        size.get(k)
            .and_then(Value::as_u64)
            .map(|n| n.clamp(lo, hi) as u16)
    };
    Some((dim("cols", 20, 1000)?, dim("rows", 5, 500)?))
}

/// A PTY chunk or a browser pane's frame for the browser: the pane id as 8 big-endian bytes, then
/// the bytes.
fn framed(id: PaneId, bytes: Vec<u8>) -> Vec<u8> {
    let mut out = id.to_be_bytes().to_vec();
    out.extend(bytes);
    out
}

/// One connection: static files and files beside a pane, one request after another while the
/// client keeps the connection open, or the websocket view.
fn serve(
    mut stream: TcpStream,
    token: &str,
    port: u16,
    join: &Sender<Conn>,
    files: &Files,
) -> Result<()> {
    let mut head = peek_head(&mut stream)?;
    while let Some(mut buf) = head {
        let text = String::from_utf8_lossy(&buf).into_owned();
        let target = text.split(' ').nth(1).unwrap_or("/");
        let path = target.split('?').next().unwrap_or("/").to_string();
        if path == "/ws" {
            return view_conn(stream, token, port, join);
        }
        // A response is several writes: under Nagle, a kept connection waits for the client's delayed ACK.
        stream.set_nodelay(true)?;
        stream.read_exact(&mut buf)?;
        let conn = connection(&text);
        answer(&mut stream, &text, &path, files, conn)?;
        if conn == Connection::Close {
            return Ok(());
        }
        head = next_head(&mut stream)?;
    }
    Ok(())
}

/// Route one request, whose head `serve` has read, and write its response.
fn answer(
    stream: &mut TcpStream,
    head: &str,
    path: &str,
    files: &Files,
    conn: Connection,
) -> Result<()> {
    // No token, so a page or image URL can't leak it.
    if let Some(rest) = path.strip_prefix("/f/") {
        return match file(rest, files) {
            Some((mime, body, page_root)) => respond_file(stream, mime, &body, page_root, conn),
            None => respond_as(stream, "404 Not Found", None, conn),
        };
    }
    // A page's `/style.css` is the page's, not the workspace's: a subresource from another site (a
    // page's opaque origin) gets none of these.
    if foreign_subresource(head) {
        return respond_as(stream, "404 Not Found", None, conn);
    }
    match ASSETS.iter().find(|(p, ..)| *p == path) {
        // Only the Laura server's page may frame the web app.
        Some(("/", mime, body)) => {
            let ancestors = origins().unwrap_or_else(|| "'none'".into());
            let csp = crate::http::csp("'self'", &ancestors);
            respond_framed(stream, "200 OK", Some((mime, body)), conn, &csp)
        }
        Some((_, mime, body)) => respond_as(stream, "200 OK", Some((mime, body)), conn),
        None => respond_as(stream, "404 Not Found", None, conn),
    }
}

/// `<nonce>/<path>` from the file route: the nonce's page, or an image below its folder, or for a
/// page, a stylesheet, script or font too. Returns the file's type, its bytes, and whether a
/// page's folder served it.
fn file(rest: &str, files: &Files) -> Option<(&'static str, Vec<u8>, bool)> {
    let (n, rest) = rest.split_once('/')?;
    let segs = rest
        .split('/')
        .map(pct_decode)
        .collect::<Option<Vec<_>>>()?;
    let (root, page_root) = {
        let files = files.lock().unwrap_or_else(PoisonError::into_inner);
        let served = files.get(n)?;
        if let Some((name, html)) = &served.page
            && segs.len() == 1
            && segs[0] == *name
        {
            return Some(("text/html; charset=utf-8", html.clone().into_bytes(), true));
        }
        (served.root.clone(), served.page.is_some())
    };
    if !segs.iter().all(|s| segment(s)) {
        return None;
    }
    // A symlink or a Windows short name (`GIT~1`) gets past those checks: check the real path.
    let path = segs
        .iter()
        .fold(root.clone(), |p, s| p.join(s))
        .canonicalize()
        .ok()?;
    let real = path.strip_prefix(&root).ok()?;
    if !real.iter().all(|c| c.to_str().is_some_and(segment)) {
        return None;
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let page_files = if page_root { PAGE_FILES } else { &[] };
    let mime = IMAGES.iter().chain(page_files).find(|(e, _)| *e == ext)?.1;
    Some((mime, std::fs::read(path).ok()?, page_root))
}

/// A file from the file route. `sandbox`: an SVG opened on its own can't run script, and a page's
/// scripts and forms run in an opaque origin, away from the workspace. That origin needs CORS to
/// load a page's module scripts and fonts. The web app frames a page, and in the Laura server's page
/// the page's top frame is the Laura server's.
fn respond_file(
    stream: &mut TcpStream,
    mime: &str,
    body: &[u8],
    page_root: bool,
    conn: Connection,
) -> Result<()> {
    let policy = if page_root {
        // Only the page itself is a frame: its other files skip the probe for the Laura server.
        let server = if mime.starts_with("text/html") {
            origins().map(|o| format!(" {o}")).unwrap_or_default()
        } else {
            String::new()
        };
        format!(
            "Content-Security-Policy: sandbox allow-scripts allow-forms; frame-ancestors 'self'{server}\r\n\
             Access-Control-Allow-Origin: *"
        )
    } else {
        "Content-Security-Policy: sandbox".into()
    };
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n\
         X-Content-Type-Options: nosniff\r\n{policy}\r\n\
         Referrer-Policy: {REFERRER_POLICY}\r\nCache-Control: no-store\r\nConnection: {}\r\n\r\n",
        body.len(),
        conn.as_str()
    )?;
    stream.write_all(body)?;
    Ok(())
}

/// The websocket's handshake: a view with the token, from the web app's own origin.
#[allow(clippy::result_large_err)] // tungstenite's handshake `Callback` fixes the signature.
fn check_view(
    req: &Request,
    mut resp: Response,
    token: &str,
    port: u16,
) -> Result<Response, ErrorResponse> {
    let given = req
        .uri()
        .query()
        .unwrap_or("")
        .split('&')
        .find_map(|kv| kv.strip_prefix("t="))
        .unwrap_or("");
    let origin = req.headers().get("origin").and_then(|o| o.to_str().ok());
    let status = if !same(given.as_bytes(), token.as_bytes()) {
        Some(StatusCode::UNAUTHORIZED)
    } else if !our_origin(origin, port) {
        Some(StatusCode::FORBIDDEN)
    } else {
        None
    };
    let headers = [
        ("referrer-policy", REFERRER_POLICY),
        ("content-security-policy", CSP.as_str()),
    ];
    match status {
        Some(code) => {
            let mut err = ErrorResponse::new(None);
            *err.status_mut() = code;
            for (k, v) in headers {
                err.headers_mut().insert(k, HeaderValue::from_static(v));
            }
            Err(err)
        }
        None => {
            for (k, v) in headers {
                resp.headers_mut().insert(k, HeaderValue::from_static(v));
            }
            Ok(resp)
        }
    }
}

/// The websocket: check the token and `Origin`, hand the view to `sync`, then shuttle frames.
#[allow(clippy::result_large_err)] // tungstenite's handshake `Callback` fixes `check`'s signature.
fn view_conn(stream: TcpStream, token: &str, port: u16, join: &Sender<Conn>) -> Result<()> {
    let check = |req: &Request, resp: Response| check_view(req, resp, token, port);
    let mut ws = tungstenite::accept_hdr(stream, check).map_err(|e| anyhow!("handshake: {e}"))?;
    // One thread polls the view both ways: tungstenite's `WebSocket` can't split its reader and
    // writer.
    poll(ws.get_ref())?;
    let (in_tx, in_rx) = channel();
    let (out_tx, out_rx) = sync_channel(OUTBOUND_BOUND);
    if join.send((in_rx, out_tx)).is_err() {
        tracing::debug!("the workspace ended before the view joined");
        return Ok(());
    }
    // `send_queue`'s `false`: `sync` dropped the view: a takeover, a full queue (the view stopped
    // reading), or the workspace ended.
    while read_pass(&mut ws, &in_tx) {
        if !send_queue(&mut ws, &out_rx)? {
            tracing::debug!("Laura dropped the view: its socket closes");
            break;
        }
    }
    Ok(())
}

/// One polling read of the view, handed to `sync`: `false` once the view closed or `sync` dropped
/// it.
fn read_pass(ws: &mut tungstenite::WebSocket<TcpStream>, in_tx: &Sender<Inbound>) -> bool {
    let frame = match ws.read() {
        Ok(Message::Text(t)) => Inbound::Text(t.to_string()),
        Ok(Message::Binary(b)) => Inbound::Bytes(b.to_vec()),
        Ok(Message::Close(f)) => {
            tracing::debug!(?f, "the view closed its socket");
            return true;
        }
        Ok(_) => return true,
        Err(e) if nothing_yet(&e) => {
            idle(&[ws.get_ref()], IDLE);
            return true;
        }
        Err(e) => {
            tracing::debug!(error = %e, "the view's socket ended");
            return false;
        }
    };
    tracing::trace!(bytes = frame.len(), "frame in");
    let sent = in_tx.send(frame).is_ok();
    if !sent {
        tracing::debug!("Laura dropped the view");
    }
    sent
}
