//! The Laura server (#94): `laura --serve` lists the running workspaces at one fixed address and
//! starts new ones. The Laura server owns no workspace and forwards none of a workspace's
//! traffic: each workspace keeps its own port and token. The Laura server's page shows each
//! workspace in a frame beside the rail, `GET /events` pushes the list to the page, and
//! `GET /sessions` and `GET /session` read the journals for the page's Sessions.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::http::{self, answers, header};
use crate::journal;
use crate::panel::files;
use crate::platform::{self, data_dir, runtime_dir, shown_root, strip_verbatim};
use crate::web;

/// 1989: the year Rachel and Stephen Kaplan named soft fascination.
pub const DEFAULT_PORT: u16 = 1989;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_BODY: usize = 64 * 1024;
const START_TIMEOUT: Duration = Duration::from_secs(10);
/// shortcut: a program that ends after this time still opens a workspace that then ends, tell the page if this is reported.
const SETTLE: Duration = Duration::from_millis(300);

const PAGE: &[u8] = include_bytes!("../assets/web/serve.html");
const SCRIPT: &[u8] = include_bytes!("../assets/web/serve.js");

/// What every connection needs.
struct Server {
    token: String,
    port: u16,
    /// Read once: Linux reports `… (deleted)` after an upgrade.
    exe: PathBuf,
}

/// Where the Laura server keeps its token and its port: `{token, port}`.
fn state_path() -> PathBuf {
    data_dir().join("serve.json")
}

/// The port and the token in `serve.json`, which a Laura server that runs or ran wrote.
fn state() -> Option<(u16, String)> {
    let v: Value = serde_json::from_slice(&std::fs::read(state_path()).ok()?).ok()?;
    let port = u16::try_from(v["port"].as_u64()?).ok()?;
    Some((port, v["token"].as_str()?.to_string()))
}

fn url(port: u16, token: &str) -> String {
    format!("http://127.0.0.1:{port}/?t={token}")
}

/// The Laura server's URL with its token, when a Laura server runs.
pub(crate) fn running() -> Option<String> {
    let (port, token) = state()?;
    server_version(port).map(|_| url(port, &token))
}

/// The Laura server's origins, space-separated, when a Laura server runs: the one list of pages
/// besides a workspace's own that may frame the workspace, at each of `http::PAGE_HOSTS`. The
/// framed web app trusts its parent because only these pages can frame it. Read at each load, so a
/// workspace that started before the Laura server can be framed too.
pub(crate) fn origins() -> Option<String> {
    let (port, _) = state()?;
    server_version(port).map(|_| {
        http::PAGE_HOSTS
            .map(|h| format!("http://{h}:{port}"))
            .join(" ")
    })
}

/// The version of the Laura server on `port`, or `None` when no Laura server answers there: each
/// response of one has the version.
/// shortcut: a program that copies the header passes, sign the answer if this matters.
fn server_version(port: u16) -> Option<String> {
    let wait = Duration::from_millis(200);
    let mut s = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), wait).ok()?;
    let _ = s.set_read_timeout(Some(wait));
    let _ = s.set_write_timeout(Some(wait));
    // A workspace's web app on the port keeps a connection open unless the request asks to close.
    s.write_all(b"GET /serve.js HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .ok()?;
    // A timeout keeps the bytes read so far.
    let mut head = vec![];
    let _ = s.take(512).read_to_end(&mut head);
    let head = String::from_utf8_lossy(&head);
    let (_, rest) = head.split_once("\r\nX-Laura-Version: ")?;
    Some(rest.split("\r\n").next()?.to_string())
}

/// `laura --serve`: listen on `port` until the user stops the Laura server. With `open` (the
/// Laura icon), also open the browser at it, and show an error in the browser too: the icon has
/// no terminal.
pub fn run(port: u16, open: bool) -> Result<()> {
    let result = serve(port, open);
    if let (true, Err(e)) = (open, &result) {
        let mut text = String::new();
        crate::render::escape(&mut text, &format!("{e:#}"));
        // The look of the Laura server's cards (`.sv-gate`), inline: a `file://` page can't load
        // `style.css`.
        let html = format!(
            "<!doctype html><meta charset=\"utf-8\">\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
             <title>Laura</title><style>\
             body {{ margin: 0; background: #f5f5f7; color: #1d1f24; \
             font: 14px/1.5 Inter, system-ui, sans-serif; -webkit-font-smoothing: antialiased; }}\
             main {{ max-width: 500px; box-sizing: border-box; margin: 70px auto; padding: 26px 28px; \
             background: #fff; border: 1px solid #e3e4e9; border-radius: 10px; \
             box-shadow: 0 1px 2px rgb(16 24 40 / .05), 0 6px 20px rgb(16 24 40 / .06); }}\
             h1 {{ font-size: 18px; margin: 0 0 14px; }}\
             pre {{ margin: 0; padding: 10px 12px; background: #f5f5f7; border-radius: 6px; \
             white-space: pre-wrap; font: 12.5px/1.5 \"JetBrains Mono\", ui-monospace, Consolas, monospace; }}\
             </style><main><h1>Laura could not start</h1><pre>{text}</pre></main>"
        );
        show(|dir| platform::page(dir, &html));
    }
    result
}

/// Open the user's browser at the page that `write` puts in the opener's folder.
fn show(write: impl FnOnce(&Path) -> Result<PathBuf>) {
    let opener = platform::opener();
    if let Err(e) = write(&opener.dir).and_then(|p| opener.open(&p).map_err(Into::into)) {
        platform::no_browser(e);
    }
}

/// Open the user's browser at the Laura server's `url`.
fn open_at(url: &str) {
    show(|dir| platform::redirect_page(dir, url));
}

/// Print the URL of the Laura server that runs on `port`, and with `open`, open the browser at it.
fn already(port: u16, token: &str, open: bool) {
    let url = url(port, token);
    eprintln!("The Laura server already runs. Open this URL in a web browser:");
    println!("{url}");
    if open {
        open_at(&url);
    }
}

fn serve(port: u16, open: bool) -> Result<()> {
    // One Laura server for each user: a different `--port` prints the address of the first.
    if let Some((old, token)) = state()
        && let Some(version) = server_version(old)
    {
        // After an upgrade, the Laura icon replaces the Laura server of the old version.
        if version == VERSION || !open {
            already(old, &token, open);
            return Ok(());
        }
        // A second click can find the old Laura server already stopped by the first. Then
        // `http::listen` binds, or the branch below opens the Laura server of the first click.
        if let Err(e) = quit(old, &token) {
            // Or already replaced: the new Laura server refuses the old key.
            if let Some((new, token)) = state()
                && server_version(new).as_deref() == Some(VERSION)
            {
                already(new, &token, true);
                return Ok(());
            }
            if server_version(old).is_some() {
                return Err(e);
            }
        }
    }
    let listener = match http::listen(port) {
        Ok(l) => l,
        // The Laura icon has no `--port` to pass. A second click can find the port taken by the
        // first one, which binds before it writes `serve.json`.
        Err(_) if open && http::answers(port) => {
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                if let Some((old, token)) = state()
                    && server_version(old).is_some()
                {
                    already(old, &token, true);
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            bail!(
                "Another program uses port {port}. Stop that program, then open Laura from your desktop or app menu, or run laura --serve again."
            );
        }
        Err(e) => return Err(e),
    };
    let port = listener.local_addr()?.port();
    // A new token on each start: a program that took the port while the Laura server was stopped
    // holds a key of no use.
    let token = http::nonce(32)?;
    std::fs::create_dir_all(data_dir())?;
    platform::write_private(
        &state_path(),
        json!({"token": token, "port": port}).to_string().as_bytes(),
    )?;
    let server = std::sync::Arc::new(Server {
        token,
        port,
        exe: std::env::current_exe()?,
    });
    // The label goes to stderr, so stdout stays the URL alone for scripts.
    eprintln!("Open this URL in a web browser:");
    let url = url(port, &server.token);
    println!("{url}");
    if open {
        open_at(&url);
    }
    accept(&listener, &server);
    Ok(())
}

/// Serve each connection on `listener` until the Laura server stops.
fn accept(listener: &std::net::TcpListener, server: &std::sync::Arc<Server>) {
    for stream in listener.incoming().filter_map(crate::log::accepted_http) {
        let server = server.clone();
        // A thread per connection: a socket that sends nothing can't block the rest.
        crate::log::spawn("serve-http", move || {
            if let Err(e) = route(stream, &server) {
                tracing::warn!(error = %e, "the connection ended");
            }
        });
    }
}

/// Stop the Laura server on `port`, as its page's **Stop** does, and wait until it ends.
fn quit(port: u16, token: &str) -> Result<()> {
    let wait = Duration::from_secs(1);
    let mut s = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), wait)?;
    s.set_read_timeout(Some(wait))?;
    write!(
        s,
        "POST /quit HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\n\
         X-Laura-Key: {token}\r\nContent-Length: 0\r\n\r\n"
    )?;
    let _ = s.read_to_end(&mut vec![]);
    let start = Instant::now();
    while server_version(port).is_some() {
        if start.elapsed() >= Duration::from_secs(5) {
            anyhow::bail!("the Laura server on port {port} of another version did not stop");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// One response with the policy `csp`. Every response carries the version, and none carries
/// `Access-Control-Allow-Origin`: no other site's page reads a response.
fn reply(stream: &mut TcpStream, status: &str, mime: &str, body: &[u8], csp: &str) -> Result<()> {
    tracing::debug!(status, bytes = body.len(), "reply");
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n\
         X-Laura-Version: {VERSION}\r\nCache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\nReferrer-Policy: {}\r\n\
         Content-Security-Policy: {csp}\r\nConnection: close\r\n\r\n",
        body.len(),
        http::REFERRER_POLICY,
    )?;
    stream.write_all(body)?;
    Ok(())
}

fn text(stream: &mut TcpStream, status: &str, body: &str) -> Result<()> {
    reply(
        stream,
        status,
        "text/plain; charset=utf-8",
        body.as_bytes(),
        &http::CSP,
    )
}

fn json_reply(stream: &mut TcpStream, v: &Value) -> Result<()> {
    reply(
        stream,
        "200 OK",
        "application/json",
        v.to_string().as_bytes(),
        &http::CSP,
    )
}

/// One request to the Laura server.
struct Req {
    head: String,
    method: String,
    path: String,
    query: String,
    body: Vec<u8>,
}

impl Req {
    /// The query's `name` parameter, still percent-encoded.
    fn param(&self, name: &str) -> Option<&str> {
        self.query
            .split('&')
            .find_map(|kv| kv.strip_prefix(name)?.strip_prefix('='))
    }
}

/// One connection: the page and its files, or a request that needs the key.
fn route(mut stream: TcpStream, s: &Server) -> Result<()> {
    let Some(req) = read_req(&mut stream)? else {
        return Ok(());
    };
    if header(&req.head, "Content-Length")
        .and_then(|n| n.parse::<usize>().ok())
        .is_some_and(|n| n > MAX_BODY)
    {
        return text(&mut stream, "413 Content Too Large", "");
    }
    if http::foreign_subresource(&req.head) {
        return text(&mut stream, "404 Not Found", "");
    }
    // The page sends the key in a header: a browser sends a cookie to every 127.0.0.1 port.
    let authed = header(&req.head, "X-Laura-Key")
        .is_some_and(|k| http::same(k.as_bytes(), s.token.as_bytes()));
    let page = "text/html; charset=utf-8";
    let path = req.path.as_str();
    match (req.method.as_str(), path) {
        // The page holds no workspace: it asks `/workspaces` and listens to `/events`, and shows how
        // to start Laura on 401.
        // The page shows a workspace in a frame: any workspace's port.
        ("GET", "/") => {
            let csp = http::csp("http://127.0.0.1:*", "'none'");
            reply(&mut stream, "200 OK", page, PAGE, &csp)
        }
        ("GET", "/serve.js") => reply(&mut stream, "200 OK", "text/javascript", SCRIPT, &http::CSP),
        (
            "GET",
            "/style.css"
            | "/logo.svg"
            | "/favicon.svg"
            | "/fonts/Inter.woff2"
            | "/fonts/JetBrainsMono.woff2",
        ) => asset(&mut stream, path),
        ("GET", "/events") => events(stream, &req, s),
        ("GET" | "POST", "/workspaces" | "/dirs" | "/sessions" | "/session" | "/new" | "/quit")
            if !authed =>
        {
            text(&mut stream, "401 Unauthorized", "")
        }
        ("GET", "/workspaces") => json_reply(&mut stream, &listed()),
        ("GET", "/dirs") => list_dirs(&mut stream, &req),
        ("GET", "/sessions") => list_sessions(&mut stream, &req),
        ("GET", "/session") => show_session(&mut stream, &req),
        // A second check: only the Laura server's own page starts or stops a process.
        ("POST", "/new" | "/quit") if !http::our_origin(header(&req.head, "Origin"), s.port) => {
            text(&mut stream, "403 Forbidden", "")
        }
        ("POST", "/new") => new_workspace(&mut stream, &req, s),
        ("POST", "/quit") => stop(stream),
        _ => text(&mut stream, "404 Not Found", ""),
    }
}

/// The request's head and body, or `None` when the socket closed with no head.
fn read_req(stream: &mut TcpStream) -> Result<Option<Req>> {
    let Some(mut head) = http::peek_head(stream)? else {
        return Ok(None);
    };
    stream.read_exact(&mut head)?;
    let head = String::from_utf8_lossy(&head).into_owned();
    let mut words = head.split(' ');
    let method = words.next().unwrap_or("").to_string();
    let target = words.next().unwrap_or("/");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let (path, query) = (path.to_string(), query.to_string());
    // Read the body before any answer: a close with unread bytes resets the connection.
    let len = header(&head, "Content-Length").and_then(|n| n.parse::<usize>().ok());
    let mut body = vec![0; len.unwrap_or(0).min(MAX_BODY)];
    stream.read_exact(&mut body)?;
    Ok(Some(Req {
        head,
        method,
        path,
        query,
        body,
    }))
}

/// One of the web app's files that the Laura server's page shares.
fn asset(stream: &mut TcpStream, path: &str) -> Result<()> {
    match web::ASSETS.iter().find(|(p, ..)| *p == path) {
        Some((_, mime, body)) => reply(stream, "200 OK", mime, body, &http::CSP),
        None => text(stream, "404 Not Found", ""),
    }
}

/// The running workspaces, each with its folder as the page shows it.
fn listed() -> Value {
    let mut list = live();
    for w in &mut list {
        let shown = shown_root(Path::new(w["root"].as_str().unwrap_or("")));
        w["path"] = std::mem::replace(&mut w["root"], shown.into());
    }
    Value::Array(list)
}

/// The past sessions for the Sessions page, those that hold the query `q` when it has one.
fn list_sessions(stream: &mut TcpStream, req: &Req) -> Result<()> {
    let q = req
        .param("q")
        .and_then(http::pct_decode)
        .unwrap_or_default();
    let mut list = journal::sessions(&q);
    list.iter_mut().for_each(shown);
    json_reply(stream, &Value::Array(list))
}

/// The session whose id is in the query, with its records.
fn show_session(stream: &mut TcpStream, req: &Req) -> Result<()> {
    let id = req
        .param("id")
        .and_then(http::pct_decode)
        .unwrap_or_default();
    match journal::session(&id) {
        Some(mut s) => {
            shown(&mut s);
            json_reply(stream, &s)
        }
        None => text(stream, "404 Not Found", ""),
    }
}

/// A session's folder as the page shows it, as `listed` shows a workspace's.
fn shown(s: &mut Value) {
    if let Some(root) = s["root"].as_str() {
        s["root"] = shown_root(Path::new(root)).into();
    }
}

/// How often `/events` reads the records, as `WebServer::watch` does.
const EVENTS_TICK: Duration = Duration::from_secs(2);

/// The list, pushed to the page each time it changes (server-sent events), until the page goes.
/// `EventSource` sends no header, so the key comes in the query, as a workspace's view takes it.
fn events(mut stream: TcpStream, req: &Req, s: &Server) -> Result<()> {
    let key = req.param("t").and_then(http::pct_decode);
    if !key.is_some_and(|k| http::same(k.as_bytes(), s.token.as_bytes())) {
        return text(&mut stream, "401 Unauthorized", "");
    }
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
         X-Laura-Version: {VERSION}\r\nCache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\nReferrer-Policy: {}\r\n\
         Content-Security-Policy: {}\r\n\r\n",
        http::REFERRER_POLICY,
        *http::CSP,
    )?;
    tracing::debug!("the page's events opened");
    let mut last = String::new();
    loop {
        let list = listed().to_string();
        // A comment line when nothing changed: the write after a page closes fails, so the thread
        // ends within two ticks.
        let sent = if list == last {
            stream.write_all(b":\n\n")
        } else {
            tracing::trace!(bytes = list.len(), "sent the list");
            write!(stream, "data: {list}\n\n")
        };
        if let Err(e) = sent {
            tracing::debug!(error = %e, "the page's events closed");
            return Ok(());
        }
        last = list;
        std::thread::sleep(EVENTS_TICK);
    }
}

/// The folders below the typed `path`, for the page's folder field.
fn list_dirs(stream: &mut TcpStream, req: &Req) -> Result<()> {
    let path = req
        .param("path")
        .and_then(http::pct_decode)
        .unwrap_or_default();
    match dirs(&path) {
        Some(v) => json_reply(stream, &v),
        None => text(stream, "404 Not Found", &not_a_folder(&path)),
    }
}

/// Start a workspace in the body's `folder` with its `program`: the workspace's URL, or why not.
fn new_workspace(stream: &mut TcpStream, req: &Req, s: &Server) -> Result<()> {
    let v: Value = serde_json::from_slice(&req.body).unwrap_or_default();
    let (folder, program) = (v["folder"].as_str(), v["program"].as_str());
    match start(&s.exe, folder.unwrap_or(""), program.unwrap_or("")) {
        Ok(url) => json_reply(stream, &json!({"url": url})),
        Err(e) => text(stream, "400 Bad Request", &e),
    }
}

/// Stop the Laura server. The workspaces are separate processes: they keep running.
fn stop(mut stream: TcpStream) -> Result<()> {
    text(&mut stream, "200 OK", "")?;
    stream.flush()?;
    // An error: the page already closed the socket; the process exits next either way.
    let _ = stream.shutdown(std::net::Shutdown::Both);
    std::process::exit(0);
}

fn not_a_folder(typed: &str) -> String {
    format!("{typed} is not a folder.")
}

/// The home folder, in the form `shown_root` compares with.
fn home() -> Option<PathBuf> {
    std::env::home_dir()?
        .canonicalize()
        .ok()
        .map(strip_verbatim)
}

/// The folder that the user typed: an empty text is the home folder, and a leading `~` is the
/// home folder. `None` when the text names no folder.
fn folder(typed: &str) -> Option<PathBuf> {
    let typed = typed.trim();
    let path = match typed.strip_prefix('~') {
        _ if typed.is_empty() => home()?,
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            home()?.join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(typed),
    };
    let path = path
        .is_absolute()
        .then(|| path.canonicalize().ok())
        .flatten()?;
    path.is_dir().then(|| strip_verbatim(path))
}

/// The folder browser's list for the folder that the user typed: the folder, the folders above it
/// and the folders in it, without dot-folders.
fn dirs(typed: &str) -> Option<Value> {
    // On Windows, the folder above a drive lists the drives.
    if cfg!(windows) && typed == "/" {
        let drives: Vec<Value> = (b'A'..=b'Z')
            .map(|d| format!("{}:\\", d as char))
            .filter(|d| Path::new(d).is_dir())
            .map(|d| json!({"name": d[..2], "path": d, "git": false}))
            .collect();
        return Some(json!({"path": "/", "shown": "Drives", "dirs": drives,
                           "crumbs": [{"name": "Drives", "path": "/"}]}));
    }
    let dir = folder(typed)?;
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !files::hidden(n))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    let list: Vec<Value> = names
        .iter()
        .map(|n| {
            let p = dir.join(n);
            json!({"name": n, "path": p.to_string_lossy(), "git": p.join(".git").exists()})
        })
        .collect();
    // The breadcrumbs: from the home folder (`~`) when the folder is below it, else from the root.
    let home = home();
    let mut crumbs = vec![];
    for a in dir.ancestors() {
        let at_home = home.as_deref() == Some(a);
        let name = match a.file_name() {
            _ if at_home => "~".to_string(),
            Some(n) => n.to_string_lossy().into_owned(),
            None if cfg!(windows) => a.to_string_lossy().trim_end_matches('\\').to_string(),
            None => "/".to_string(),
        };
        crumbs.push(json!({"name": name, "path": a.to_string_lossy()}));
        if at_home {
            break;
        }
    }
    if cfg!(windows) && crumbs.last().is_some_and(|c| c["name"] != "~") {
        crumbs.push(json!({"name": "Drives", "path": "/"}));
    }
    crumbs.reverse();
    Some(
        json!({"path": dir.to_string_lossy(), "shown": shown_root(&dir),
                "dirs": list, "crumbs": crumbs}),
    )
}

/// Start a workspace in the folder that the user typed, with no terminal: the workspace's URL, or
/// the error that the page shows.
fn start(exe: &Path, typed: &str, program: &str) -> Result<String, String> {
    let dir = folder(typed).ok_or_else(|| not_a_folder(typed))?;
    let failed = |e: &dyn std::fmt::Display| format!("The workspace failed to start.\n{e}");
    let runtime = runtime_dir();
    std::fs::create_dir_all(&runtime).map_err(|e| failed(&e))?;
    // The workspace's stderr, which tells why a workspace failed to start.
    let log = runtime.join(format!(
        "start-{}.log",
        http::nonce(8).map_err(|e| failed(&e))?
    ));
    let stderr = std::fs::File::create(&log).map_err(|e| failed(&e))?;
    let mut cmd = Command::new(exe);
    cmd.args(["--web", "--port", "0"]);
    // shortcut: no quoting, upgrade when a user needs a quoted argument.
    let words: Vec<&str> = program.split_whitespace().collect();
    if !words.is_empty() {
        cmd.arg("--").args(&words);
    }
    // No pipe to the Laura server: the workspace keeps running after the Laura server stops.
    cmd.current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr);
    // The terminal's Ctrl+C and hangup go to the Laura server's group only.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // CREATE_NO_WINDOW
    // An older record with the same process id is a different workspace.
    let before = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let mut child = cmd.spawn().map_err(|e| failed(&e))?;
    // Only the executable: the arguments can hold a path or a token.
    let program = words.first().copied().unwrap_or_default();
    tracing::debug!(pid = child.id(), dir = %dir.display(), program, "started a workspace");
    let record = record_path(child.id());
    let spawned = Instant::now();
    let result = loop {
        if let Ok(Some(_)) = child.try_wait() {
            // Laura's error can take more than one line: the page shows them as one. A program
            // that ends at once leaves only the label of the URL.
            let out = std::fs::read_to_string(&log).unwrap_or_default();
            let lines: Vec<&str> = out
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && *l != "Open this URL in a web browser:")
                .collect();
            break Err(failed(
                &match lines.join(" ").trim_start_matches("Error: ") {
                    "" => "The program exited at once.",
                    why => why,
                },
            ));
        }
        let url = std::fs::read(&record)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .filter(|v| v["started"].as_u64().is_some_and(|ms| ms >= before))
            .and_then(|v| v["url"].as_str().map(str::to_string));
        // The record comes before the program ends: wait that long for a program that ends at once.
        if let Some(url) = url.filter(|_| spawned.elapsed() >= SETTLE) {
            break Ok(url);
        }
        if spawned.elapsed() >= START_TIMEOUT {
            tracing::warn!(pid = child.id(), "the workspace didn't start within 10 s");
            // An error: the workspace already exited.
            let _ = child.kill();
            break Err("The workspace timed out after 10 s.".to_string());
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    // An error leaves a small file in Laura's folder; the start's result is what matters.
    let _ = std::fs::remove_file(&log);
    if let Err(e) = &result {
        tracing::debug!(error = %e, "the workspace failed to start");
    }
    // Collect the workspace's exit status when it ends, so no ended process stays in the table.
    crate::log::spawn("workspace-wait", move || {
        let status = child.wait();
        tracing::debug!(pid = child.id(), ?status, "a started workspace ended");
    });
    result
}

pub(crate) fn workspaces_dir() -> PathBuf {
    crate::platform::data_dir().join("workspaces")
}

/// The record of the workspace that process `pid` hosts.
pub(crate) fn record_path(pid: u32) -> PathBuf {
    workspaces_dir().join(format!("{pid}.json"))
}

/// The port of a `http://127.0.0.1:<port>/…` URL.
fn url_port(url: &str) -> Option<u16> {
    let rest = url.strip_prefix("http://127.0.0.1:")?;
    rest.split('/').next()?.parse().ok()
}

/// The records of the running workspaces, the latest visit first. A record whose port doesn't answer is a
/// workspace that ended without `unregister`: `live` deletes the record.
/// The newest record on a port wins: `live` deletes the older records on that port.
/// shortcut: a port that a program other than Laura took over still answers, check the pid if a stale row is reported.
pub fn live() -> Vec<Value> {
    let Ok(dir) = std::fs::read_dir(workspaces_dir()) else {
        return vec![];
    };
    let mut out = vec![];
    let mut records = vec![];
    for path in dir.flatten().map(|e| e.path()) {
        match path.extension().and_then(|e| e.to_str()) {
            Some("json") => records.push(path),
            // A `.tmp` this old is from a workspace that crashed between the write and the
            // rename; a newer one is a `write_private` in progress.
            Some("tmp") => {
                let age = std::fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok());
                if age.is_some_and(|a| a > Duration::from_secs(60)) {
                    let _ = std::fs::remove_file(&path);
                }
            }
            _ => {}
        }
    }
    for path in records {
        // A record that a workspace is writing right now doesn't parse yet: skip it this time.
        let Some(mut v) = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        else {
            continue;
        };
        if v["url"].as_str().and_then(url_port).is_some_and(answers) {
            // A record from an older Laura has `waiting` in place of `status`.
            if v["status"].is_null() && v["waiting"] == true {
                v["status"] = "waiting".into();
            }
            out.push(v);
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }
    out.sort_by_key(|v| (v["started"].as_u64(), v["pid"].as_u64()));
    // Newest first: an older record on the same port is a workspace that ended without `unregister`.
    let mut ports = std::collections::HashSet::new();
    out.reverse();
    out.retain(|v| {
        let fresh = ports.insert(v["url"].as_str().and_then(url_port));
        if let (false, Some(pid)) = (fresh, v["pid"].as_u64()) {
            let _ = std::fs::remove_file(record_path(pid as u32));
        }
        fresh
    });
    // A record from an older Laura has no `visited`: its start stands in.
    out.sort_by_key(|v| {
        std::cmp::Reverse((
            v["visited"].as_u64().or(v["started"].as_u64()),
            v["pid"].as_u64(),
        ))
    });
    out
}
