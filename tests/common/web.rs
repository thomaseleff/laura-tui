//! The web app's test rig: a workspace hosted by the web server, run in-process, and a view's
//! websocket. Included with `#[path]` by the test crates that drive the web app.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use assert_cmd::Command;
use laura::Tab;
use laura::web::{DEFAULT_AREA, WebServer};
use serde_json::Value;
use tungstenite::client::IntoClientRequest;
use tungstenite::{Message, WebSocket};

pub type Ws = WebSocket<TcpStream>;

/// `ready` journals into `target/tmp/.laura`, not the real `~/.laura`.
pub fn isolate_home() {
    crate::common::trace();
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: once per binary; std's env lock serializes it with std's own readers (`Command` spawn, `env::var`).
    ONCE.call_once(|| unsafe {
        std::env::set_var("HOME", env!("CARGO_TARGET_TMPDIR"));
        std::env::set_var("USERPROFILE", env!("CARGO_TARGET_TMPDIR"));
        // Windows's known folders follow USERPROFILE, and Chrome stalls when they don't exist.
        #[cfg(windows)]
        for dir in [r"AppData\Local", r"AppData\Roaming"] {
            std::fs::create_dir_all(std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(dir))
                .expect("the test home is writable");
        }
    });
}

pub fn shell() -> portable_pty::CommandBuilder {
    let mut cmd = portable_pty::CommandBuilder::new(if cfg!(windows) {
        "cmd.exe"
    } else if cfg!(target_os = "macos") {
        "/bin/bash"
    } else {
        "/bin/sh"
    });
    // bash's line editor shows the paste markers and scrolls a long line sideways, so the screen
    // wouldn't hold a submitted inline review. /bin/sh can be dash, which rejects --noediting.
    if cfg!(target_os = "macos") {
        cmd.arg("--noediting");
    }
    cmd
}

/// A shell that copies each byte Laura writes to its screen and runs none of it, once it shows
/// `ready` (the terminal still turns a `\r` into `\n`): a shell that runs a pasted block can print
/// an error inside the echo of the block's next line (#350). `cat` is `cat`, or `cat -v`, which
/// shows an ESC as `^[`. On Windows, `cmd.exe` echoes a line only as it reads it, so its errors
/// come after the line.
pub fn copier(cat: &str) -> portable_pty::CommandBuilder {
    if cfg!(windows) {
        let mut cmd = portable_pty::CommandBuilder::new("cmd.exe");
        cmd.args(["/k", "echo ready"]);
        return cmd;
    }
    let mut cmd = portable_pty::CommandBuilder::new("/bin/sh");
    // -icanon: no limit on a line's length; -isig -ixon -iexten: a quoted control byte reaches
    // cat. The output still turns each \n into \r\n.
    cmd.args([
        "-c",
        &format!("stty -echo -icanon -isig -ixon -iexten; echo ready; {cat}"),
    ]);
    cmd
}

/// What a view receives.
#[derive(Debug)]
pub enum Frame {
    Json(Value),
    Bytes(u64, Vec<u8>),
    Closed,
}

impl Frame {
    pub fn is(&self, t: &str) -> bool {
        matches!(self, Frame::Json(v) if v["t"] == t)
    }

    pub fn json(self) -> Value {
        match self {
            Frame::Json(v) => v,
            other => panic!("not a JSON frame: {other:?}"),
        }
    }

    /// One short line for a timeout message.
    fn summary(&self) -> String {
        match self {
            Frame::Json(v) if v["t"] == "browser" => format!(
                "browser #{} title={} busy={} url={}",
                v["id"], v["title"], v["busy"], v["url"]
            ),
            Frame::Json(v) => {
                let s = v.to_string();
                s.chars().take(120).collect()
            }
            Frame::Bytes(id, b) => format!("frame #{id} ({} bytes)", b.len()),
            Frame::Closed => "closed".into(),
        }
    }
}

/// The port and token from a printed URL.
pub fn port_token(url: &str) -> (u16, String) {
    let rest = url
        .strip_prefix("http://127.0.0.1:")
        .expect("a localhost URL");
    let (port, token) = rest.split_once("/?t=").expect("a token in the URL");
    (port.parse().expect("a port"), token.to_string())
}

/// A websocket to `/ws` with `token` and `origin`, as a browser tab opens it.
pub fn connect_to(port: u16, token: Option<&str>, origin: Option<&str>) -> tungstenite::Result<Ws> {
    let query = token.map(|t| format!("?t={t}")).unwrap_or_default();
    let mut req = format!("ws://127.0.0.1:{port}/ws{query}").into_client_request()?;
    if let Some(o) = origin {
        req.headers_mut()
            .insert("origin", o.parse().expect("header"));
    }
    let (ws, _) = tungstenite::client(req, TcpStream::connect(("127.0.0.1", port))?).map_err(
        |e| match e {
            tungstenite::HandshakeError::Failure(e) => e,
            tungstenite::HandshakeError::Interrupted(_) => tungstenite::Error::ConnectionClosed,
        },
    )?;
    ws.get_ref().set_nonblocking(true)?;
    Ok(ws)
}

/// The sleep after a poll of a rig's socket that found nothing. Non-blocking, not a read timeout:
/// on Windows a receive that times out can lose data (#206).
pub const POLL: Duration = Duration::from_millis(5);

/// One frame from `ws`, or `None` if none is waiting: after [`POLL`], unless part of a frame came.
pub fn read(ws: &mut Ws) -> Option<Frame> {
    match ws.read() {
        Ok(Message::Text(t)) => Some(Frame::Json(serde_json::from_str(&t).expect("JSON"))),
        Ok(Message::Binary(b)) => {
            let (id, bytes) = b.split_first_chunk::<8>().expect("a pane id");
            Some(Frame::Bytes(u64::from_be_bytes(*id), bytes.to_vec()))
        }
        Ok(Message::Close(_)) => Some(Frame::Closed),
        Ok(_) => None,
        Err(e) if laura::http::nothing_yet(&e) => {
            laura::http::idle(&[ws.get_ref()], POLL);
            None
        }
        Err(_) => Some(Frame::Closed),
    }
}

/// The view's local port, which tells one view of a workspace from another.
fn port_of(ws: &Ws) -> u16 {
    ws.get_ref().local_addr().map_or(0, |a| a.port())
}

pub fn send(ws: &mut Ws, v: Value) {
    send_msg(ws, Message::text(v.to_string()));
}

/// Send `m` on a rig's non-blocking socket, waiting while the socket is full.
pub fn send_msg(ws: &mut Ws, m: Message) {
    let mut r = ws.send(m);
    while let Err(e) = &r
        && laura::http::nothing_yet(e)
    {
        std::thread::sleep(POLL);
        r = ws.flush();
    }
    r.expect("send");
}

/// A workspace hosted by the web server, run in-process as `laura --web`'s loop runs it.
pub struct Rig {
    pub tab: Tab,
    pub web: WebServer,
    pub port: u16,
    pub token: String,
    /// The last frames that the rig read, which a failed test prints.
    trail: Trail,
    /// The frames that `act` skipped, by their view's local port, which the next reads of that view
    /// return first.
    stash: VecDeque<(u16, Frame)>,
}

impl Rig {
    pub fn new() -> Result<Rig> {
        Rig::with(shell())
    }

    /// A rig whose shell is [`copier`]`(cat)`, for a test that reads a pasted block: once the
    /// shell shows `ready`.
    pub fn cat(cat: &str) -> Result<Rig> {
        let mut rig = Rig::with(copier(cat))?;
        rig.shell_shows("ready");
        Ok(rig)
    }

    pub fn with(cmd: portable_pty::CommandBuilder) -> Result<Rig> {
        // As `laura` starts it, with browser panes off.
        Rig::host(Tab::spawn_web(
            cmd,
            24,
            80,
            Err(laura::browser::NO_BROWSER.into()),
        )?)
    }

    /// `tab`, hosted by a new web server.
    pub fn host(tab: Tab) -> Result<Rig> {
        isolate_home();
        let web = WebServer::bind(0)?;
        let (port, token) = port_token(web.url());
        Ok(Rig {
            tab,
            web,
            port,
            token,
            trail: Trail(VecDeque::new(), Instant::now()),
            stash: VecDeque::new(),
        })
    }

    /// One turn of `laura --web`'s loop; false once the user quits.
    pub fn pump(&mut self) -> bool {
        let area = self.web.area().unwrap_or(DEFAULT_AREA);
        let changed = self.tab.drain(area);
        self.tab.tick(area);
        self.web.sync(&mut self.tab, changed)
    }

    pub fn origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn connect(&self) -> Ws {
        connect_to(self.port, Some(&self.token), Some(&self.origin())).expect("view connects")
    }

    /// The next frame that `act` skipped on `ws`, else one frame from `ws` (see [`Rig::read_ws`]).
    pub fn read(&mut self, ws: &mut Ws) -> Option<Frame> {
        let view = port_of(ws);
        match self.stash.iter().position(|(p, _)| *p == view) {
            Some(i) => self.stash.remove(i).map(|(_, f)| f),
            None => self.read_ws(ws),
        }
    }

    /// One frame from `ws`, as [`read`]. A browser pane's frame is acked, as the web app acks it:
    /// Laura's browser pauses the screencast while a frame waits for its ack.
    fn read_ws(&mut self, ws: &mut Ws) -> Option<Frame> {
        let f = read(ws);
        if let Some(Frame::Bytes(id, _)) = &f
            && self.tab.browsers.contains_key(id)
        {
            send(ws, serde_json::json!({ "ack": id }));
        }
        if let Some(f) = &f {
            self.trail
                .push(format!("view :{} {}", port_of(ws), f.summary()));
        }
        f
    }

    /// Pump and read `ws` until a frame matches `want`; fail after [`crate::common::DEADLINE`], or
    /// when `ws` closes first. The failure prints the last frames that the rig read (`Drop`).
    #[track_caller]
    pub fn until(&mut self, ws: &mut Ws, what: &str, want: impl Fn(&Frame) -> bool) -> Frame {
        self.wait_for(ws, what, want, false)
    }

    /// `until`; with `keep`, it reads only `ws` and stashes each frame that it skips.
    #[track_caller]
    fn wait_for(
        &mut self,
        ws: &mut Ws,
        what: &str,
        want: impl Fn(&Frame) -> bool,
        keep: bool,
    ) -> Frame {
        let start = Instant::now();
        loop {
            self.pump();
            while let Some(f) = if keep {
                self.read_ws(ws)
            } else {
                self.read(ws)
            } {
                if want(&f) {
                    return f;
                }
                // A closed socket reads `Closed` on every call: no wait can end.
                assert!(!matches!(f, Frame::Closed), "the view closed: {what}");
                if keep {
                    self.stash.push_back((port_of(ws), f));
                }
            }
            assert!(
                start.elapsed() < crate::common::DEADLINE,
                "timed out: {what}"
            );
        }
    }

    /// Pump `turns` times; every frame `ws` received meanwhile, up to its `Closed`.
    pub fn idle(&mut self, ws: &mut Ws, turns: usize) -> Vec<Frame> {
        let mut out = vec![];
        for _ in 0..turns {
            self.pump();
            while let Some(f) = self.read(ws) {
                let closed = matches!(f, Frame::Closed);
                out.push(f);
                // A closed socket reads `Closed` on every call; one is enough.
                if closed {
                    break;
                }
            }
        }
        out
    }

    /// Send one `act` frame; its `acted` reply. The frames before the reply stay for the next
    /// reads: Laura sends a state frame only when the state changes, so a later wait may need one.
    #[track_caller]
    pub fn act(&mut self, ws: &mut Ws, act: Value) -> Value {
        send(ws, act);
        self.wait_for(ws, "acted", |f| f.is("acted"), true).json()
    }

    /// The open comment's `line` and `anchor` (selector and quote), as the layout frame's `draft`
    /// names them.
    pub fn draft(&self) -> Value {
        let line = match self.tab.draft() {
            Some(&laura::tab::Draft::Comment { line, .. }) => Some(line),
            _ => None,
        };
        let anchor = self.tab.draft_anchor().map(|a| [&a.selector, &a.quote]);
        serde_json::json!({"line": line, "anchor": anchor})
    }

    /// Start `laura <args>` against the workspace without pumping; its output once it exits.
    pub fn start(&self, args: &[&str]) -> mpsc::Receiver<Output> {
        self.start_with(args, None)
    }

    /// `start`, with `stdin` piped in.
    fn start_with(&self, args: &[&str], stdin: Option<String>) -> mpsc::Receiver<Output> {
        let name = self.tab.socket.clone();
        let a: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut cmd = Command::cargo_bin("laura").unwrap();
            cmd.args(&a).env("LAURA_TAB", &name);
            if let Some(stdin) = stdin {
                cmd.write_stdin(stdin);
            }
            let _ = tx.send(cmd.output().unwrap());
        });
        rx
    }

    /// Run `laura <args>` with `stdin` piped in, pumping until it exits. `laura tail` reads its
    /// spool from stdin, and `run`'s child sees a closed one, so it spools an empty file.
    #[track_caller]
    pub fn run_with_stdin(&mut self, args: &[&str], stdin: &str) -> Output {
        let rx = self.start_with(args, Some(stdin.to_string()));
        self.wait(&rx)
    }

    /// `laura hook` with the hook's `json` on stdin, as the `laura` plugin's hooks run it, pumping
    /// until it exits.
    #[track_caller]
    pub fn hook(&mut self, json: &str) -> Output {
        let rx = self.start_with(&["hook"], Some(json.into()));
        self.wait(&rx)
    }

    /// Pump until the client behind `rx` exits; fail after [`crate::common::DEADLINE`].
    #[track_caller]
    pub fn wait(&mut self, rx: &mpsc::Receiver<Output>) -> Output {
        let start = Instant::now();
        loop {
            self.pump();
            if let Ok(out) = rx.try_recv() {
                return out;
            }
            assert!(
                start.elapsed() < crate::common::DEADLINE,
                "client timed out"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Run `laura <args>` against the workspace, pumping until it exits.
    #[track_caller]
    pub fn run(&mut self, args: &[&str]) -> Output {
        let rx = self.start(args);
        self.wait(&rx)
    }

    /// `run`, asserting success; trimmed stdout.
    #[track_caller]
    pub fn drive(&mut self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "laura {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// Pump until the shell's screen holds `text`.
    #[track_caller]
    pub fn shell_shows(&mut self, text: &str) {
        let start = Instant::now();
        loop {
            let screen = self.tab.pty.with_screen(|s| s.contents());
            if screen.contains(text) {
                return;
            }
            assert!(
                start.elapsed() < crate::common::DEADLINE,
                "shell never showed {text}:\n{screen}"
            );
            self.pump();
            thread::sleep(Duration::from_millis(10));
        }
    }
}

/// The last 20 frames that a rig read, each with its ms since the rig started. A failed test
/// prints them on drop: a field with its own `Drop`, so a test can still take `Rig` apart.
struct Trail(VecDeque<String>, Instant);

impl Trail {
    fn push(&mut self, frame: String) {
        if self.0.len() == 20 {
            self.0.pop_front();
        }
        self.0
            .push_back(format!("+{}ms {frame}", self.1.elapsed().as_millis()));
    }
}

impl Drop for Trail {
    fn drop(&mut self) {
        if thread::panicking() && !self.0.is_empty() {
            let trail = Vec::from(std::mem::take(&mut self.0)).join("\n  ");
            eprintln!("the last frames that the rig read:\n  {trail}");
        }
    }
}

/// Kills the child on drop, so a failed assertion doesn't leave a workspace running.
pub struct Kill(pub std::process::Child);

impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `laura <args>` started in `dir`; the process and the URL that it prints. With `home`, Laura
/// keeps its data there, so a test's records and Laura server stay apart from the other tests'.
/// `LAURA_BROWSER` names `dir/browser.sh`, so a test can stub the browser that Laura opens.
pub fn laura_start(dir: &Path, args: &[&str], home: Option<&Path>) -> Result<(Kill, String)> {
    isolate_home();
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_laura"));
    cmd.args(args)
        .current_dir(dir)
        .env("LAURA_BROWSER", dir.join("browser.sh"))
        .env_remove("LAURA_TAB")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(stderr_file(args)?);
    if let Some(home) = home {
        cmd.env("HOME", home).env("USERPROFILE", home);
    }
    let mut child = Kill(cmd.spawn()?);
    let stdout = child.0.stdout.take().ok_or_else(|| anyhow!("no stdout"))?;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stdout).read_line(&mut line);
        let _ = tx.send(line);
    });
    let url = rx.recv_timeout(crate::common::DEADLINE)?;
    Ok((child, url.trim().to_string()))
}

/// A file in the test's log folder for a child's stderr, which a failed test prints. Its first line
/// names the child.
fn stderr_file(args: &[&str]) -> Result<std::fs::File> {
    use std::io::Write;
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = crate::common::log_dir();
    std::fs::create_dir_all(&dir)?;
    let mut f = std::fs::File::create(dir.join(format!("stderr-{n}.txt")))?;
    writeln!(f, "laura {}", args.join(" "))?;
    Ok(f)
}

/// The shell that a started workspace hosts.
pub const PROGRAM: &str = if cfg!(windows) { "cmd.exe" } else { "/bin/sh" };

/// `laura <args> -- <shell>` started in `dir`, and a view connected to it. See [`laura_start`].
pub fn laura_web(dir: &Path, args: &[&str]) -> Result<(Kill, Ws)> {
    let args = [args, &["--", PROGRAM]].concat();
    let (child, url) = laura_start(dir, &args, None)?;
    let (port, token) = port_token(&url);
    let ws = connect_to(
        port,
        Some(&token),
        Some(&format!("http://localhost:{port}")),
    )?;
    Ok((child, ws))
}

/// A stand-in editor that stays up and prints `fake` (after a bell on unix); a `--headless` push exits at once.
pub fn fake_nvim() -> std::path::PathBuf {
    static ONCE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    ONCE.get_or_init(|| {
        // Under the target dir: a `.cmd` whose path has a space can't be spawned.
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("web_fake_nvim");
        std::fs::create_dir_all(&dir).unwrap();
        #[cfg(windows)]
        let (name, body) = (
            "nvim.cmd",
            "@echo off\r\nif \"%~1\"==\"--headless\" exit /b 0\r\necho fake\r\nping -n 30 127.0.0.1 >nul\r\n",
        );
        #[cfg(not(windows))]
        let (name, body) = (
            "nvim",
            "#!/bin/sh\n[ \"$1\" = --headless ] && exit 0\nprintf '\\007'\necho fake\nsleep 30\n",
        );
        let f = dir.join(name);
        crate::common::write_script(&f, body);
        f
    })
    .clone()
}
