//! The Laura server (#94): `laura --serve` through its HTTP routes, as the Laura server's page
//! drives it, and the records that each workspace writes. Each test keeps Laura's data in its own
//! home folder, so the tests' workspaces and Laura servers stay apart. The tests that drive the
//! page itself in Chrome are in nextest's `chrome` group (`.config/nextest.toml`).

#[path = "common/browser.rs"]
#[allow(dead_code)] // each browser test crate uses part of the browser rig
mod browser_rig;
#[path = "common/client.rs"]
#[allow(dead_code)] // this crate drives only the Laura server's page
mod client_rig;
mod common;
#[path = "common/web.rs"]
#[allow(dead_code)] // each test crate uses part of the rig
mod rig;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use assert_cmd::Command;
use common::Result;
use serde_json::{Value, json};
use tungstenite::Message;

use rig::*;

/// One request; the raw response. `headers`: each line ends in `\r\n`.
fn http(port: u16, method: &str, path: &str, headers: &str, body: &str) -> Result<String> {
    let mut s = TcpStream::connect(("127.0.0.1", port))?;
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{headers}Content-Length: {}\r\n\r\n{body}",
        body.len()
    )?;
    let mut resp = vec![];
    s.read_to_end(&mut resp)?;
    Ok(String::from_utf8_lossy(&resp).into_owned())
}

fn status(resp: &str) -> &str {
    resp.lines().next().unwrap_or("")
}

fn body(resp: &str) -> &str {
    resp.split_once("\r\n\r\n").map_or("", |(_, b)| b)
}

/// A fresh folder below the tests' own temp folder.
fn temp() -> Result<tempfile::TempDir> {
    Ok(tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?)
}

/// A `laura --serve` with its own home folder.
struct Server {
    child: Kill,
    port: u16,
    token: String,
    home: tempfile::TempDir,
}

impl Server {
    fn start() -> Result<Server> {
        let home = temp()?;
        Server::start_in(home)
    }

    fn start_in(home: tempfile::TempDir) -> Result<Server> {
        let args = ["--serve", "--port", "0"];
        let (child, url) = laura_start(home.path(), &args, Some(home.path()))?;
        let (port, token) = port_token(&url);
        Ok(Server {
            child,
            port,
            token,
            home,
        })
    }

    /// The headers of the Laura server's own page: the key and the page's origin.
    fn headers(&self) -> String {
        format!(
            "X-Laura-Key: {}\r\nOrigin: http://127.0.0.1:{}\r\n",
            self.token, self.port
        )
    }

    fn get(&self, path: &str) -> Result<String> {
        http(self.port, "GET", path, &self.headers(), "")
    }

    fn post(&self, path: &str, body: Value) -> Result<String> {
        http(self.port, "POST", path, &self.headers(), &body.to_string())
    }

    fn workspaces(&self) -> Result<Vec<Value>> {
        let resp = self.get("/workspaces")?;
        assert_eq!(status(&resp), "HTTP/1.1 200 OK", "{resp}");
        Ok(serde_json::from_str(body(&resp))?)
    }

    /// A workspace with the shell in `dir`, in the Laura server's home folder.
    fn workspace(&self, dir: &Path) -> Result<(Kill, String)> {
        Ok(laura_start(
            dir,
            &["--web", "--", PROGRAM],
            Some(self.home.path()),
        )?)
    }

    /// Start a workspace with the shell in `dir` through `POST /new`: its URL.
    fn new_workspace(&self, dir: &Path) -> Result<(Stop, String)> {
        let resp = self.post("/new", json!({"folder": dir, "program": PROGRAM}))?;
        assert_eq!(status(&resp), "HTTP/1.1 200 OK", "{resp}");
        let url = serde_json::from_str::<Value>(body(&resp))?["url"]
            .as_str()
            .expect("a URL")
            .to_string();
        let record = self.record(&url)?.expect("the workspace's record");
        Ok((Stop(record["pid"].as_u64().expect("a pid")), url))
    }

    /// The row of the workspace at `url`.
    fn record(&self, url: &str) -> Result<Option<Value>> {
        Ok(self.workspaces()?.into_iter().find(|w| w["url"] == url))
    }
}

/// Ends the workspace that the Laura server started, also when an assert fails.
struct Stop(u64);

impl Drop for Stop {
    fn drop(&mut self) {
        let pid = self.0.to_string();
        let mut kill = if cfg!(windows) {
            let mut c = std::process::Command::new("taskkill");
            c.args(["/F", "/T", "/PID", &pid]);
            c
        } else {
            let mut c = std::process::Command::new("kill");
            c.args(["-9", &pid]);
            c
        };
        let _ = kill.output();
    }
}

/// Wait until `done` holds; fail after [`common::DEADLINE`].
fn until(what: &str, mut done: impl FnMut() -> Result<bool>) -> Result<()> {
    let start = Instant::now();
    while !done()? {
        assert!(start.elapsed() < common::DEADLINE, "timed out: {what}");
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// Type `bytes` into the shell of the workspace that `view` shows.
fn type_in(view: &mut Ws, bytes: &[u8]) {
    let mut frame = 0u64.to_be_bytes().to_vec();
    frame.extend(bytes);
    send_msg(view, Message::binary(frame));
}

/// A view of the workspace at `url`, as a browser tab opens it.
fn view(url: &str) -> Result<Ws> {
    let (port, token) = port_token(url);
    let origin = format!("http://127.0.0.1:{port}");
    Ok(connect_to(port, Some(&token), Some(&origin))?)
}

#[test]
fn the_laura_server_shows_workspaces_only_with_the_key() -> Result<()> {
    let s = Server::start()?;
    let dir = temp()?;
    let (_ws, url) = s.workspace(dir.path())?;
    until("the workspace's row", || Ok(s.record(&url)?.is_some()))?;
    let workspace_token = port_token(&url).1;

    // No key: no workspace.
    let none = http(s.port, "GET", "/workspaces", "", "")?;
    assert_eq!(status(&none), "HTTP/1.1 401 Unauthorized", "{none}");
    let page = http(s.port, "GET", "/", "", "")?;
    assert_eq!(status(&page), "HTTP/1.1 200 OK", "{page}");
    assert!(page.contains("Open the Laura server"));
    assert!(
        page.contains(
            "Open Laura from your desktop or app menu, or run <code>laura --serve</code>"
        )
    );
    assert!(page.contains("or run <code>laura --serve</code>, to start the Laura server again"));
    assert!(!page.contains(&workspace_token), "the page holds a token");

    // The printed address serves the page, which keeps the key and sends it in a header.
    let first = http(s.port, "GET", &format!("/?t={}", s.token), "", "")?;
    assert_eq!(body(&first), body(&page), "{first}");
    let wrong = http(s.port, "GET", "/workspaces", "X-Laura-Key: nope\r\n", "")?;
    assert_eq!(status(&wrong), "HTTP/1.1 401 Unauthorized", "{wrong}");
    // The page's events take the key in the query: `EventSource` sends no header.
    let events = http(s.port, "GET", "/events", &s.headers(), "")?;
    assert_eq!(status(&events), "HTTP/1.1 401 Unauthorized", "{events}");
    let events_wrong = http(s.port, "GET", "/events?t=nope", "", "")?;
    assert_eq!(
        status(&events_wrong),
        "HTTP/1.1 401 Unauthorized",
        "{events_wrong}"
    );
    // A browser sends a cookie to every 127.0.0.1 port, so a cookie is no key.
    let cookie = format!("Cookie: laura_serve_{}={}\r\n", s.port, s.token);
    let cookie = http(s.port, "GET", "/workspaces", &cookie, "")?;
    assert_eq!(status(&cookie), "HTTP/1.1 401 Unauthorized", "{cookie}");
    let list = s.get("/workspaces")?;
    assert!(list.contains(&workspace_token), "{list}");

    // Another site's page: no list, and no workspace starts.
    let key = format!("X-Laura-Key: {}\r\n", s.token);
    let other = format!("{key}Origin: http://127.0.0.1:1\r\n");
    let body = json!({"folder": dir.path(), "program": PROGRAM}).to_string();
    let new = http(s.port, "POST", "/new", &other, &body)?;
    assert_eq!(status(&new), "HTTP/1.1 403 Forbidden", "{new}");
    let quit = http(s.port, "POST", "/quit", &key, "")?;
    assert_eq!(status(&quit), "HTTP/1.1 403 Forbidden", "{quit}");
    let no_key = format!("Origin: http://127.0.0.1:{}\r\n", s.port);
    let new = http(s.port, "POST", "/new", &no_key, &body)?;
    assert_eq!(status(&new), "HTTP/1.1 401 Unauthorized", "{new}");
    let fetch = format!("{key}Sec-Fetch-Site: same-site\r\nSec-Fetch-Mode: no-cors\r\n");
    let script = http(s.port, "GET", "/workspaces", &fetch, "")?;
    assert_eq!(status(&script), "HTTP/1.1 404 Not Found", "{script}");
    assert_eq!(s.workspaces()?.len(), 1, "a workspace started");

    let version = format!("X-Laura-Version: {}\r\n", env!("CARGO_PKG_VERSION"));
    for resp in [
        &none,
        &page,
        &first,
        &wrong,
        &events,
        &events_wrong,
        &cookie,
        &list,
        &new,
        &quit,
        &script,
    ] {
        assert!(resp.contains(&version), "{resp}");
        assert!(!resp.contains("Set-Cookie"), "{resp}");
        let lower = resp.to_lowercase();
        assert!(!lower.contains("access-control-allow-origin"), "{resp}");
    }
    Ok(())
}

#[test]
fn the_laura_server_shows_the_laura_logo() -> Result<()> {
    let s = Server::start()?;
    let logo = http(s.port, "GET", "/logo.svg", "", "")?;
    assert_eq!(status(&logo), "HTTP/1.1 200 OK", "{logo}");
    assert!(logo.contains("Content-Type: image/svg+xml\r\n"), "{logo}");
    assert!(body(&logo).starts_with("<svg"), "{logo}");
    // The tab icon is the same mark, white in dark mode.
    let icon = http(s.port, "GET", "/favicon.svg", "", "")?;
    assert_eq!(status(&icon), "HTTP/1.1 200 OK", "{icon}");
    assert!(icon.contains("Content-Type: image/svg+xml\r\n"), "{icon}");
    assert!(body(&icon).contains("prefers-color-scheme: dark"), "{icon}");
    let old = http(s.port, "GET", "/laura.ico", "", "")?;
    assert_eq!(status(&old), "HTTP/1.1 404 Not Found", "{old}");
    let page = http(s.port, "GET", "/", "", "")?;
    assert!(page.contains("<link rel=\"icon\" href=\"favicon.svg\" type=\"image/svg+xml\">"));
    // The rail's first button is the logo, which shows the Laura server's own page.
    assert!(
        page.contains(
            "<button class=\"rl brand\" id=\"home\" title=\"The Laura server\">\
             <img src=\"logo.svg\" alt=\"Laura\" width=\"20\" height=\"20\"></button>"
        ),
        "{page}"
    );
    assert!(!page.contains("id=\"top\""), "{page}");
    Ok(())
}

#[test]
fn a_workspace_shows_in_the_list_until_it_ends() -> Result<()> {
    let s = Server::start()?;
    let dir = temp()?;
    let (ws, url) = s.workspace(dir.path())?;
    until("the workspace's row", || Ok(s.record(&url)?.is_some()))?;
    let row = s.record(&url)?.expect("the row");
    let root = dir.path().canonicalize()?;
    assert_eq!(
        Path::new(row["path"].as_str().expect("a path")).canonicalize()?,
        root
    );
    let name = root.file_name().expect("a name").to_string_lossy();
    assert!(
        row["root"].as_str().is_some_and(|r| r.ends_with(&*name)),
        "{row}"
    );
    assert_eq!(row["program"], PROGRAM, "{row}");
    assert!(row["title"].is_null(), "{row}");
    assert!(row["started"].as_u64().is_some_and(|ms| ms > 0), "{row}");

    // A workspace that ends with no time to delete its record: the row goes too.
    drop(ws);
    until("the row goes", || Ok(s.record(&url)?.is_none()))
}

/// #323: `Enter` in Folder submits the start form, as a click on Start workspace does.
#[test]
fn enter_in_the_folder_field_starts_the_workspace() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let dir = temp()?;
    let url = format!("http://127.0.0.1:{}/?t={}", s.port, s.token);
    // The Laura server serves the page on its own threads: the test has nothing to pump.
    let c = client_rig::Client::launch(&chrome, &url, || {});
    c.wait(
        "the start form",
        "!document.getElementById('signed').hidden",
        || {},
    );
    c.eval(
        "{ document.querySelector('[name=prog][value=cmd]').click(); \
         const cmd = document.getElementById('cmd'); cmd.focus(); cmd.select() }",
    )
    .map_err(anyhow::Error::msg)?;
    c.type_text(PROGRAM);
    c.eval("{ const f = document.getElementById('folder'); f.focus(); f.select() }")
        .map_err(anyhow::Error::msg)?;
    c.type_text(&dir.path().to_string_lossy());
    c.press(client_rig::ENTER);

    let root = dir.path().canonicalize()?;
    let mut started = None;
    until("the new workspace's row", || {
        started = s.workspaces()?.into_iter().find(|w| {
            w["path"]
                .as_str()
                .and_then(|p| Path::new(p).canonicalize().ok())
                .is_some_and(|p| p == root)
        });
        Ok(started.is_some())
    })?;
    let row = started.expect("the row");
    let _stop = Stop(row["pid"].as_u64().expect("a pid"));
    assert_eq!(row["program"], PROGRAM, "{row}");
    Ok(())
}

/// The Laura server's page in Chrome, once it shows its first list with `n` workspaces: `#rows`
/// holds a row, the empty list's or a workspace's, only after the page paints a list.
fn page_with(s: &Server, chrome: &Path, n: usize) -> client_rig::Client {
    let url = format!("http://127.0.0.1:{}/?t={}", s.port, s.token);
    let c = client_rig::Client::launch(chrome, &url, || {});
    let rows = format!(
        "document.querySelector('#rows li') !== null \
         && document.querySelectorAll('#rows .sv-open').length === {n}"
    );
    c.wait("the list", &rows, || {});
    c
}

/// Click **Open** in the row of the workspace in `dir`.
fn open_row(c: &client_rig::Client, dir: &Path) {
    let name = dir.file_name().expect("a name").to_string_lossy();
    let js = format!(
        "[...document.querySelectorAll('#rows li')].find(li => li.textContent.includes({name:?}))\
         .querySelector('.sv-open .btn').click()"
    );
    c.eval(&js).expect("the row");
}

/// Click the side nav's row of the workspace in `dir`.
fn nav_row(c: &client_rig::Client, dir: &Path) {
    let name = dir.file_name().expect("a name").to_string_lossy();
    let js = format!(
        "[...document.querySelectorAll('#navp .nr')].find(b => b.textContent === {name:?}).click()"
    );
    c.eval(&js).expect("the side nav's row");
}

/// Reload the page, and wait until it shows the list again.
fn reload(c: &client_rig::Client) {
    c.eval("document.body.dataset.mark = 'old'")
        .expect("the mark");
    c.call("Page.reload", json!({}));
    let again = "!document.body.dataset.mark && !document.getElementById('signed').hidden";
    c.wait("the page again", again, || {});
}

/// Wait until `js` is true in the frame of the workspace at `url`.
fn in_frame(c: &client_rig::Client, url: &str, what: &str, js: &str) -> Result<()> {
    until(what, || Ok(c.eval_in_frame(url, js) == Ok(json!(true))))
}

/// The framed web app that paints its shell.
const PAINTED: &str = "document.getElementById('p0') !== null \
    && document.getElementById('wlabel').textContent !== ''";

/// #354: **Open** shows the workspace in a frame on the page, with no Laura logo in its top bar.
#[test]
fn open_shows_the_workspace_in_a_frame_on_the_page() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let dir = temp()?;
    let (_ws, url) = s.workspace(dir.path())?;
    until("the workspace's row", || Ok(s.record(&url)?.is_some()))?;
    let c = page_with(&s, &chrome, 1);
    open_row(&c, dir.path());
    in_frame(&c, &url, "the framed shell", PAINTED)?;
    let brand = "!document.getElementById('brand').checkVisibility()";
    assert_eq!(c.eval_in_frame(&url, brand), Ok(json!(true)));
    let stage = "!document.getElementById('stage').hidden";
    assert_eq!(c.eval(stage), Ok(json!(true)));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #354: a pick in the pane selector of a framed workspace shows the other workspace on the page,
/// and the first workspace's frame stays. Only the shown frame counts as a visit.
#[test]
fn a_pick_in_a_frame_shows_the_other_workspace_on_the_page() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let (dir_a, dir_b) = (temp()?, temp()?);
    let (_a, url_a) = s.workspace(dir_a.path())?;
    let (_b, url_b) = s.workspace(dir_b.path())?;
    until("both rows", || Ok(s.workspaces()?.len() == 2))?;
    let c = page_with(&s, &chrome, 2);
    open_row(&c, dir_a.path());
    in_frame(&c, &url_a, "the framed shell", PAINTED)?;
    c.press(client_rig::CTRL_P);
    let open = "!document.getElementById('popup').hidden";
    in_frame(&c, &url_a, "the pane selector", open)?;
    let name = dir_b.path().file_name().expect("a name").to_string_lossy();
    c.type_text(&name);
    let row = format!("document.querySelector('#prows .prow.on')?.dataset.url === {url_b:?}");
    in_frame(&c, &url_a, "the other workspace's row", &row)?;
    c.press(client_rig::ENTER);
    let shown = format!(
        "(() => {{ const fs = [...document.querySelectorAll('#stage iframe')];
            const on = fs.filter(f => !f.classList.contains('off')).map(f => f.src);
            return on.length === 1 && on[0].startsWith({url_b:?})
                && fs.some(f => f.src.startsWith({url_a:?})); }})()"
    );
    c.wait("the other workspace's frame", &shown, || {});
    in_frame(&c, &url_b, "the other framed shell", PAINTED)?;
    let first = |url: &str| -> Result<bool> { Ok(s.workspaces()?[0]["url"] == url) };
    until("B first on the Laura server", || first(&url_b))?;

    // The user comes back to the browser tab: each frame sees `visibilitychange`, but only B shows.
    let visited = |s: &Server| -> Result<Value> {
        Ok(s.record(&url_a)?.expect("A's row")["visited"].clone())
    };
    let before = visited(&s)?;
    let fire = "document.dispatchEvent(new Event('visibilitychange')), true";
    assert_eq!(c.eval_in_frame(&url_a, fire), Ok(json!(true)));
    // Two resizes: A's frame sends its size after the visit, and Laura writes A's record in the
    // turn that read the visit, before the turn that answers the second size.
    let cols = "getComputedStyle(document.getElementById('p0')).getPropertyValue('--w')";
    for width in [1000, 1100] {
        let was = c.eval_in_frame(&url_a, cols).map_err(anyhow::Error::msg)?;
        c.resize(width, 700);
        let moved = format!("{cols} !== {was}");
        in_frame(&c, &url_a, "A's layout at the new size", &moved)?;
    }
    assert_eq!(visited(&s)?, before, "the hidden frame visited A");

    // Back to A's kept frame: A's visit moves A first.
    c.press(client_rig::CTRL_P);
    in_frame(&c, &url_b, "B's pane selector", open)?;
    c.type_text(&dir_a.path().file_name().expect("a name").to_string_lossy());
    let row = format!("document.querySelector('#prows .prow.on')?.dataset.url === {url_a:?}");
    in_frame(&c, &url_b, "A's row", &row)?;
    c.press(client_rig::ENTER);
    let back = format!(
        "[...document.querySelectorAll('#stage iframe')].filter(f => !f.classList.contains('off'))\
         .map(f => f.src).join().startsWith({url_a:?})"
    );
    c.wait("A's kept frame", &back, || {});
    until("A first on the Laura server", || first(&url_a))?;
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #354: the browser tab shows the framed workspace's title, and its amber dot while it waits; the
/// list brings back the page's own.
#[cfg(unix)] // the shell rings the bell only on unix
#[test]
fn a_framed_workspace_that_waits_shows_the_wait_on_the_browser_tab() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let dir = temp()?;
    let (_ws, url) = s.workspace(dir.path())?;
    until("the workspace's row", || Ok(s.record(&url)?.is_some()))?;
    let c = page_with(&s, &chrome, 1);
    open_row(&c, dir.path());
    in_frame(
        &c,
        &url,
        "the framed shell",
        &format!("{PAINTED} && !!document.activeElement?.closest('#p0 .term')"),
    )?;
    c.type_text("printf '\\007'");
    c.press(client_rig::ENTER);
    let name = dir.path().file_name().expect("a name").to_string_lossy();
    let tab = format!(
        "document.title === 'Laura · {name}' \
         && document.querySelector('link[rel=icon]').href.startsWith('data:image/svg+xml,')"
    );
    c.wait("the wait on the browser tab", &tab, || {});

    c.press(client_rig::CTRL_P);
    in_frame(
        &c,
        &url,
        "the pane selector",
        "!document.getElementById('popup').hidden",
    )?;
    c.type_text("new workspace");
    c.press(client_rig::ENTER);
    let list = "!document.getElementById('signed').hidden && document.getElementById('stage').hidden \
        && document.title === 'Laura · Workspaces' \
        && document.querySelector('link[rel=icon]').href.endsWith('favicon.svg')";
    c.wait("the list's own browser tab", list, || {});
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #354: a workspace that ends behind the shown one leaves the shown one on the page, and the
/// list's refresh removes its frame.
#[cfg(unix)] // the shell's loop is `sh`
#[test]
fn a_workspace_that_ends_in_a_hidden_frame_leaves_the_shown_one() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let (dir_a, dir_b) = (temp()?, temp()?);
    let (_a, url_a) = s.workspace(dir_a.path())?;
    let (_b, url_b) = s.workspace(dir_b.path())?;
    until("both rows", || Ok(s.workspaces()?.len() == 2))?;
    let c = page_with(&s, &chrome, 2);
    open_row(&c, dir_a.path());
    in_frame(
        &c,
        &url_a,
        "A's framed shell",
        &format!("{PAINTED} && !!document.activeElement?.closest('#p0 .term')"),
    )?;
    // A's shell exits once the test writes `stop`, while B shows.
    c.type_text("while [ ! -e stop ]; do sleep 0.05; done; exit");
    c.press(client_rig::ENTER);
    c.press(client_rig::CTRL_P);
    in_frame(
        &c,
        &url_a,
        "the pane selector",
        "!document.getElementById('popup').hidden",
    )?;
    c.type_text(&dir_b.path().file_name().expect("a name").to_string_lossy());
    let row = format!("document.querySelector('#prows .prow.on')?.dataset.url === {url_b:?}");
    in_frame(&c, &url_a, "B's row", &row)?;
    c.press(client_rig::ENTER);
    in_frame(&c, &url_b, "B's framed shell", PAINTED)?;

    std::fs::write(dir_a.path().join("stop"), "")?;
    until("A ends", || Ok(s.record(&url_a)?.is_none()))?;
    let only_b = format!(
        "(() => {{ const fs = [...document.querySelectorAll('#stage iframe')];
            return !document.getElementById('stage').hidden && fs.length === 1
                && fs[0].src.startsWith({url_b:?}) && !fs[0].classList.contains('off'); }})()"
    );
    c.wait("B alone on the page", &only_b, || {});
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #355: Laura pushes the list to the page, so the page shows a workspace's wait with no reload
/// and no second read of `/workspaces`.
#[cfg(unix)] // the shell rings the bell only on unix
#[test]
fn a_waiting_workspace_shows_on_the_page_without_a_reload() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let dir = temp()?;
    let (_ws, url) = s.workspace(dir.path())?;
    until("the workspace's row", || Ok(s.record(&url)?.is_some()))?;
    let c = page_with(&s, &chrome, 1);
    c.eval("document.body.dataset.mark = 'kept'")
        .map_err(anyhow::Error::msg)?;
    let mut v = view(&url)?;
    type_in(&mut v, b"printf '\\007'\r");
    until("the wait on the page", || {
        while read(&mut v).is_some() {}
        Ok(c.eval("!!document.querySelector('#rows .sv-dot.w')") == Ok(json!(true)))
    })?;
    assert_eq!(c.eval("document.body.dataset.mark"), Ok(json!("kept")));
    let reads = "performance.getEntriesByType('resource')\
        .filter(e => new URL(e.name).pathname === '/workspaces').length";
    assert_eq!(c.eval(reads), Ok(json!(1)));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #355: the pinned side nav lists the workspaces by folder, in the order they started. A click on
/// a row shows its workspace, and the workspace that showed before keeps its frame.
#[test]
fn the_side_nav_lists_the_workspaces_by_folder() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let (dir_a, dir_b) = (temp()?, temp()?);
    let (_a, url_a) = s.workspace(dir_a.path())?;
    until("A's row", || Ok(s.record(&url_a)?.is_some()))?;
    let (_b, url_b) = s.workspace(dir_b.path())?;
    until("both rows", || Ok(s.workspaces()?.len() == 2))?;
    let c = page_with(&s, &chrome, 2);
    c.eval("document.getElementById('pin').click()")
        .map_err(anyhow::Error::msg)?;
    let name = |d: &Path| {
        d.file_name()
            .expect("a name")
            .to_string_lossy()
            .into_owned()
    };
    let (a, b) = (name(dir_a.path()), name(dir_b.path()));
    let folders = format!(
        "(() => {{ const gs = [...document.querySelectorAll('#navp .ng .gh')].map(g => g.textContent);
            return document.getElementById('navp').checkVisibility() && gs.length === 2
                && gs[0].endsWith({a:?}) && gs[1].endsWith({b:?}); }})()"
    );
    c.wait("the folders in the side nav", &folders, || {});
    nav_row(&c, dir_a.path());
    in_frame(&c, &url_a, "A's framed shell", PAINTED)?;
    nav_row(&c, dir_b.path());
    in_frame(&c, &url_b, "B's framed shell", PAINTED)?;
    let kept = format!(
        "(() => {{ const fs = [...document.querySelectorAll('#stage iframe')];
            const a = fs.find(f => f.src.startsWith({url_a:?}));
            const b = fs.find(f => f.src.startsWith({url_b:?}));
            return !!a?.classList.contains('off') && !b?.classList.contains('off')
                && document.querySelector('#navp .nr.cur')?.textContent === {b:?}; }})()"
    );
    c.wait("B shows, and A keeps its frame", &kept, || {});
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #355: while the side nav is condensed, the rail's Workspaces tab shows a workspace's wait, with
/// no reload; the pinned side nav shows the wait on the workspace's row.
#[cfg(unix)] // the shell rings the bell only on unix
#[test]
fn the_side_nav_shows_a_wait_without_a_reload() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let dir = temp()?;
    let (_ws, url) = s.workspace(dir.path())?;
    until("the workspace's row", || Ok(s.record(&url)?.is_some()))?;
    let c = page_with(&s, &chrome, 1);
    let dot = "document.querySelector('#wstab .wd').checkVisibility()";
    assert_eq!(c.eval(dot), Ok(json!(false)));
    c.eval("document.body.dataset.mark = 'kept'")
        .map_err(anyhow::Error::msg)?;
    let mut v = view(&url)?;
    type_in(&mut v, b"printf '\\007'\r");
    c.wait("the dot on the Workspaces tab", dot, || {
        while read(&mut v).is_some() {}
    });
    assert_eq!(c.eval("document.body.dataset.mark"), Ok(json!("kept")));
    c.eval("document.getElementById('pin').click()")
        .map_err(anyhow::Error::msg)?;
    let row = format!(
        "(() => {{ const r = document.querySelector('#navp .nr');
            return !{dot} && !!r?.checkVisibility() && !!r.querySelector('.wdot.w')
                && r.title === 'Waiting for you'; }})()"
    );
    c.wait("the wait on the side nav's row", &row, || {});
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #355: the browser keeps the pin for the Laura server's address, and the side nav starts
/// condensed.
#[test]
fn the_pin_holds_after_a_reload() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let c = page_with(&s, &chrome, 0);
    let pinned = "[document.getElementById('pin').getAttribute('aria-pressed'), \
        document.getElementById('navp').checkVisibility()]";
    c.wait(
        "the page",
        "!document.getElementById('signed').hidden",
        || {},
    );
    assert_eq!(c.eval(pinned), Ok(json!(["false", false])));
    c.eval("document.getElementById('pin').click()")
        .map_err(anyhow::Error::msg)?;
    reload(&c);
    assert_eq!(c.eval(pinned), Ok(json!(["true", true])));
    c.eval("document.getElementById('pin').click()")
        .map_err(anyhow::Error::msg)?;
    reload(&c);
    assert_eq!(c.eval(pinned), Ok(json!(["false", false])));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #355: a click on the rail's **Workspaces** keeps the side nav that the rail's hover showed, and
/// `Enter` on **Workspaces** hides it; **Workspaces** tells whether the side nav shows.
#[test]
fn the_workspaces_tab_shows_the_side_nav() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let c = page_with(&s, &chrome, 0);
    let center = c
        .eval(
            "(() => { const r = document.getElementById('wstab').getBoundingClientRect();
                return [r.x + r.width / 2, r.y + r.height / 2]; })()",
        )
        .map_err(anyhow::Error::msg)?;
    let (x, y) = (
        center[0].as_f64().expect("x"),
        center[1].as_f64().expect("y"),
    );
    let shown = "[document.getElementById('navp').checkVisibility(), \
        document.getElementById('wstab').getAttribute('aria-expanded')]";
    c.hover(x, y);
    c.click(x, y);
    assert_eq!(c.eval(shown), Ok(json!([true, "true"])));
    c.eval("document.getElementById('wstab').focus()")
        .map_err(anyhow::Error::msg)?;
    c.press(client_rig::ENTER);
    assert_eq!(c.eval(shown), Ok(json!([false, "false"])));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #355: a change of the list keeps the keyboard focus on the same button of the same workspace,
/// in the side nav and in the list.
#[test]
fn a_list_change_keeps_the_keyboard_focus() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let dir = temp()?;
    let (_ws, url) = s.workspace(dir.path())?;
    until("the workspace's row", || Ok(s.record(&url)?.is_some()))?;
    let c = page_with(&s, &chrome, 1);
    c.eval("document.getElementById('pin').click()")
        .map_err(anyhow::Error::msg)?;
    let mut v = view(&url)?;
    // The agent runs `laura ready --title` in the shell.
    let laura = env!("CARGO_BIN_EXE_laura");
    let mut label = |title: &str, focus: &str, row: &str| {
        c.eval(&format!("document.querySelector({focus:?}).focus()"))
            .map_err(anyhow::Error::msg)?;
        type_in(
            &mut v,
            format!("\"{laura}\" ready --session s --title {title}\r").as_bytes(),
        );
        c.wait(
            "the session label",
            &format!("{row}?.textContent.includes({title:?})"),
            || {
                while read(&mut v).is_some() {}
            },
        );
        let kept = format!("document.activeElement === {row}.querySelector({focus:?})");
        Ok::<_, anyhow::Error>(c.eval(&kept))
    };
    let nav = label("one", ".nr", "document.querySelector('#navp li')")?;
    assert_eq!(nav, Ok(json!(true)), "the side nav's row");
    let list = label("two", ".sv-open .btn", "document.querySelector('#rows li')")?;
    assert_eq!(list, Ok(json!(true)), "the list's Open");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #359: a kept frame whose view moved to another tab takes the view back when the page shows the
/// frame again, with no click on **Use this tab**.
#[test]
fn a_kept_frame_takes_its_view_back() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let dir = temp()?;
    let (_ws, url) = s.workspace(dir.path())?;
    until("the workspace's row", || Ok(s.record(&url)?.is_some()))?;
    let c = page_with(&s, &chrome, 1);
    open_row(&c, dir.path());
    in_frame(&c, &url, "the framed shell", PAINTED)?;
    c.eval("document.getElementById('home').click()")
        .map_err(anyhow::Error::msg)?;
    c.wait("the list", "document.getElementById('stage').hidden", || {});
    let mut other = view(&url)?;
    let overlay = "!document.getElementById('overlay').hidden";
    until("the kept frame's overlay", || {
        while read(&mut other).is_some() {}
        Ok(c.eval_in_frame(&url, overlay) == Ok(json!(true)))
    })?;
    open_row(&c, dir.path());
    let mut moved = false;
    until("the other view moved", || {
        // Laura closes the moved view: a closed socket reads `Closed` each time.
        while let Some(f) = read(&mut other).filter(|f| !matches!(f, Frame::Closed)) {
            moved |= f.is("moved");
        }
        Ok(moved)
    })?;
    in_frame(
        &c,
        &url,
        "the frame without its overlay",
        "document.getElementById('overlay').hidden",
    )?;
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #355: a page in a hidden browser tab closes its list stream, so the page does not hold one of
/// the browser's connections to the Laura server, and reads the list again when it shows. Headless
/// Chrome reports every page visible, so the test sets `document.hidden`.
#[test]
fn a_hidden_page_closes_its_list_stream() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let c = page_with(&s, &chrome, 0);
    let reads = "performance.getEntriesByType('resource')\
        .filter(e => new URL(e.name).pathname === '/workspaces').length";
    let before = c.eval(reads).map_err(anyhow::Error::msg)?;
    assert_eq!(c.eval("events !== null"), Ok(json!(true)));
    set_hidden(&c, true)?;
    assert_eq!(c.eval("events === null"), Ok(json!(true)));
    set_hidden(&c, false)?;
    c.wait(
        "the list read again, and the stream",
        &format!("{reads} > {before} && events !== null"),
        || {},
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// Show or hide the page: headless Chrome reports every page visible, so set `document.hidden`.
fn set_hidden(c: &client_rig::Client, hidden: bool) -> Result<()> {
    c.eval(&format!(
        "Object.defineProperty(document, 'hidden', {{ value: {hidden}, configurable: true }});
         document.dispatchEvent(new Event('visibilitychange'))"
    ))
    .map_err(anyhow::Error::msg)?;
    Ok(())
}

/// Hold the body of the page's next `/workspaces` reply: `__hold()` releases the body, and
/// `__held` settles once the page has the body.
const HOLD: &str = "(() => {
    const fetch = window.fetch;
    window.__hold = null;
    window.fetch = async (...args) => {
        const res = await fetch(...args);
        if (new URL(res.url).pathname !== '/workspaces') return res;
        window.fetch = fetch;
        const text = res.text.bind(res);
        const gate = new Promise(r => (window.__hold = r));
        res.text = () => (window.__held = gate.then(text));
        return res;
    };
})()";

/// Release the held body, and wait until the page's `load` has used the body.
const RELEASE: &str = "(async () => {
    window.__hold();
    await window.__held;
    await new Promise(r => setTimeout(r));
})()";

/// #355: a list read that the page sent before a change, and that comes after the stream's newer
/// list, keeps the newer list; after the page shows again, the page opens its stream only once it
/// paints the list it read, so the stream's first list comes after that older read.
#[cfg(unix)] // the shell rings the bell only on unix
#[test]
fn an_older_list_read_keeps_a_newer_wait() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let dir = temp()?;
    let (_ws, url) = s.workspace(dir.path())?;
    until("the workspace's row", || Ok(s.record(&url)?.is_some()))?;
    let c = page_with(&s, &chrome, 1);
    c.eval("document.getElementById('pin').click()")
        .map_err(anyhow::Error::msg)?;
    let waits = "!!document.querySelector('#navp .nr .wdot.w')";
    assert_eq!(c.eval(waits), Ok(json!(false)));

    // The user clicks the Laura logo: the page reads the list, before the bell.
    c.eval(HOLD).map_err(anyhow::Error::msg)?;
    c.eval("document.getElementById('home').click()")
        .map_err(anyhow::Error::msg)?;
    c.wait("the held list read", "window.__hold !== null", || {});
    let mut v = view(&url)?;
    type_in(&mut v, b"printf '\\007'\r");
    c.wait(
        "the stream's wait",
        waits,
        || {
            while read(&mut v).is_some() {}
        },
    );
    c.eval(RELEASE).map_err(anyhow::Error::msg)?;
    assert_eq!(c.eval(waits), Ok(json!(true)), "the older read's list");

    // The page shows again: its list read comes, and only then its stream.
    set_hidden(&c, true)?;
    c.eval(HOLD).map_err(anyhow::Error::msg)?;
    set_hidden(&c, false)?;
    c.wait("the held list read", "window.__hold !== null", || {});
    assert_eq!(
        c.eval("events === null"),
        Ok(json!(true)),
        "a stream before the read"
    );
    c.eval(RELEASE).map_err(anyhow::Error::msg)?;
    c.wait("the stream", "events !== null", || {});
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #190: a workspace that crashed between the write of its record and the rename leaves a
/// `<pid>.tmp`; the list deletes it once it is old, and leaves one that is being written.
#[test]
fn a_record_that_a_crash_left_behind_is_deleted() -> Result<()> {
    let s = Server::start()?;
    let dir = s.home.path().join(".laura").join("workspaces");
    std::fs::create_dir_all(&dir)?;
    let (old, fresh) = (dir.join("999999.tmp"), dir.join("999998.tmp"));
    std::fs::write(&old, "{")?;
    std::fs::write(&fresh, "{")?;
    std::fs::File::options()
        .write(true)
        .open(&old)?
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(120))?;
    s.workspaces()?;
    assert!(!old.exists(), "the old .tmp stayed");
    assert!(fresh.exists(), "the fresh .tmp went");
    Ok(())
}

#[test]
fn a_new_workspace_on_the_same_port_replaces_the_old_row() -> Result<()> {
    let s = Server::start()?;
    let port = TcpListener::bind("127.0.0.1:0")?
        .local_addr()?
        .port()
        .to_string();
    let args = ["--web", "--port", &port, "--", PROGRAM];
    let (dir_a, dir_b) = (temp()?, temp()?);
    let (old, url_a) = laura_start(dir_a.path(), &args, Some(s.home.path()))?;
    until("the first workspace's row", || {
        Ok(s.record(&url_a)?.is_some())
    })?;
    // The first workspace ends with no time to delete its record.
    drop(old);
    let (_new, url_b) = laura_start(dir_b.path(), &args, Some(s.home.path()))?;
    until("the second workspace's row", || {
        Ok(s.record(&url_b)?.is_some())
    })?;
    let list = s.workspaces()?;
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0]["url"], url_b.as_str(), "{list:?}");
    Ok(())
}

#[test]
fn the_session_label_shows_in_the_list() -> Result<()> {
    let s = Server::start()?;
    let dir = temp()?;
    let (_ws, url) = s.workspace(dir.path())?;
    let mut view = view(&url)?;
    // The agent runs `laura ready --title` in the shell.
    let laura = env!("CARGO_BIN_EXE_laura");
    for title in ["one", "two"] {
        let line = format!("\"{laura}\" ready --session s --title {title}\r");
        let mut frame = 0u64.to_be_bytes().to_vec();
        frame.extend(line.as_bytes());
        send_msg(&mut view, Message::binary(frame));
        until("the session label", || {
            while read(&mut view).is_some() {}
            Ok(s.record(&url)?.is_some_and(|w| w["title"] == title))
        })?;
    }
    Ok(())
}

/// #354: the Laura server's page frames a workspace, and no other page does. Chrome enforces
/// `frame-ancestors`, so the headers show what a page on another address can frame.
#[test]
fn only_the_laura_servers_page_can_frame_a_workspace() -> Result<()> {
    let csp = |resp: &str| {
        let line = resp
            .lines()
            .find(|l| l.starts_with("Content-Security-Policy: "));
        line.unwrap_or("").to_string()
    };
    // With no Laura server, no page frames the web app.
    let home = temp()?;
    let dir = temp()?;
    let (_alone, url) = laura_start(dir.path(), &["--web", "--", PROGRAM], Some(home.path()))?;
    let page = http(port_token(&url).0, "GET", "/", "", "")?;
    assert!(csp(&page).ends_with("; frame-ancestors 'none'"), "{page}");

    let s = Server::start_in(home)?;
    let origin = format!("http://127.0.0.1:{}", s.port);
    let served = s.get("/")?;
    assert!(
        csp(&served).contains("; frame-src http://127.0.0.1:*;"),
        "{served}"
    );
    // A workspace that started before the Laura server: the next load reads it.
    let page = http(port_token(&url).0, "GET", "/", "", "")?;
    let want = format!("; frame-ancestors {origin}");
    assert!(csp(&page).ends_with(&want), "{page}");

    // An HTML page in a file pane is a frame in the web app, so the Laura server's page is its top.
    std::fs::write(
        dir.path().join("page.html"),
        "<link rel=\"stylesheet\" href=\"style.css\"><p>hi</p>\n",
    )?;
    std::fs::write(dir.path().join("style.css"), "p { color: red }\n")?;
    let mut view = view(&url)?;
    let line = format!("\"{}\" open page.html\r", env!("CARGO_BIN_EXE_laura"));
    let mut frame = 0u64.to_be_bytes().to_vec();
    frame.extend(line.as_bytes());
    send_msg(&mut view, Message::binary(frame));
    let mut at = String::new();
    until("the page frame", || {
        while let Some(f) = read(&mut view) {
            if let Frame::Json(v) = f
                && v["t"] == "page"
            {
                at = v["page"].as_str().unwrap_or("").to_string();
            }
        }
        Ok(!at.is_empty())
    })?;
    let html = http(port_token(&url).0, "GET", &at, "", "")?;
    let want = format!("frame-ancestors 'self' {origin}");
    assert!(csp(&html).ends_with(&want), "{html}");
    // The page's other files are no frame, so Laura does not ask for the Laura server.
    let (folder, _) = at.rsplit_once('/').expect("the page's folder");
    let css = http(
        port_token(&url).0,
        "GET",
        &format!("{folder}/style.css"),
        "",
        "",
    )?;
    assert_eq!(status(&css), "HTTP/1.1 200 OK", "{css}");
    assert!(csp(&css).ends_with("frame-ancestors 'self'"), "{css}");
    Ok(())
}

/// #190: a workspace whose shell rings the bell waits in the record, the Laura server's list and
/// the other workspace's list, until the user types in the shell.
#[cfg(unix)]
#[test]
fn a_waiting_workspace_shows_in_every_list() -> Result<()> {
    let s = Server::start()?;
    let (dir_a, dir_b) = (temp()?, temp()?);
    let (_a, url_a) = s.workspace(dir_a.path())?;
    let (_b, url_b) = s.workspace(dir_b.path())?;
    let mut view_a = view(&url_a)?;
    let mut view_b = view(&url_b)?;
    type_in(&mut view_a, b"printf '\\007'\r");
    until("A waits in the Laura server's list", || {
        while read(&mut view_a).is_some() {}
        Ok(s.record(&url_a)?.is_some_and(|w| w["waiting"] == true))
    })?;
    let waits = |f: &Value| {
        f["list"].as_array().is_some_and(|l| {
            l.iter()
                .any(|w| w["url"] == url_a.as_str() && w["waiting"] == true)
        })
    };
    workspaces_frame(&mut view_b, "A waits in B's list", waits)?;
    type_in(&mut view_a, b"x");
    until("A no longer waits", || {
        while read(&mut view_a).is_some() {}
        Ok(s.record(&url_a)?.is_some_and(|w| w["waiting"] == false))
    })?;
    Ok(())
}

#[test]
fn the_laura_server_starts_a_workspace_that_outlives_it() -> Result<()> {
    let s = Server::start()?;
    let dir = temp()?;
    let (_stop, url) = s.new_workspace(dir.path())?;
    let row = s.record(&url)?.expect("the row");
    assert_eq!(
        Path::new(row["path"].as_str().expect("a path")).canonicalize()?,
        dir.path().canonicalize()?
    );
    assert_eq!(row["program"], PROGRAM, "{row}");
    drop(view(&url)?);
    // The workspace has no terminal and no pipe to the Laura server.
    drop(s.child);
    thread::sleep(Duration::from_millis(300));
    let mut ws = view(&url)?;
    until(
        "the workspace's first frame",
        || Ok(read(&mut ws).is_some()),
    )
}

#[test]
fn the_page_stops_the_laura_server_and_the_workspace_keeps_running() -> Result<()> {
    let mut s = Server::start()?;
    let dir = temp()?;
    let (_stop, url) = s.new_workspace(dir.path())?;
    let quit = s.post("/quit", json!({}))?;
    assert_eq!(status(&quit), "HTTP/1.1 200 OK", "{quit}");
    until("the Laura server ends", || {
        Ok(s.child.0.try_wait()?.is_some())
    })?;
    let mut ws = view(&url)?;
    until(
        "the workspace's first frame",
        || Ok(read(&mut ws).is_some()),
    )
}

#[test]
fn start_workspace_tells_why_a_workspace_did_not_start() -> Result<()> {
    let s = Server::start()?;
    let dir = temp()?;
    let missing = dir.path().join("nope");
    let resp = s.post("/new", json!({"folder": missing, "program": ""}))?;
    assert_eq!(status(&resp), "HTTP/1.1 400 Bad Request", "{resp}");
    assert_eq!(
        body(&resp),
        format!("{} is not a folder.", missing.display())
    );

    let resp = s.post(
        "/new",
        json!({"folder": dir.path(), "program": "no-such-program"}),
    )?;
    assert_eq!(status(&resp), "HTTP/1.1 400 Bad Request", "{resp}");
    let text = body(&resp);
    assert!(
        text.starts_with("The workspace failed to start.\n"),
        "{text}"
    );
    assert!(text.contains("no-such-program"), "{text}");

    // A program that ends at once.
    let program = if cfg!(windows) {
        "cmd.exe /c exit"
    } else {
        "true"
    };
    let resp = s.post("/new", json!({"folder": dir.path(), "program": program}))?;
    assert_eq!(status(&resp), "HTTP/1.1 400 Bad Request", "{resp}");
    assert_eq!(
        body(&resp),
        "The workspace failed to start.\nThe program exited at once."
    );
    assert!(s.workspaces()?.is_empty(), "a workspace started");
    Ok(())
}

#[test]
fn the_log_holds_no_workspace_arguments() -> Result<()> {
    let s = Server::start()?;
    let dir = temp()?;
    let program = if cfg!(windows) {
        "cmd.exe /c exit a-private-argument"
    } else {
        "true a-private-argument"
    };
    let resp = s.post("/new", json!({"folder": dir.path(), "program": program}))?;
    assert_eq!(status(&resp), "HTTP/1.1 400 Bad Request", "{resp}");
    let logs: Vec<String> = std::fs::read_dir(common::log_dir())?
        .map(|e| Ok(String::from_utf8_lossy(&std::fs::read(e?.path())?).into_owned()))
        .collect::<Result<_>>()?;
    assert!(
        logs.iter().any(|l| l.contains("started a workspace")),
        "no log has the start"
    );
    assert!(
        !logs.iter().any(|l| l.contains("a-private-argument")),
        "a log holds the argument"
    );
    Ok(())
}

#[test]
fn the_folder_browser_lists_folders_without_dot_folders() -> Result<()> {
    let s = Server::start()?;
    let dir = temp()?;
    for d in ["a/.git", "b", ".hidden"] {
        std::fs::create_dir_all(dir.path().join(d))?;
    }
    std::fs::write(dir.path().join("file.txt"), "")?;
    let path = dir
        .path()
        .to_string_lossy()
        .replace('\\', "%5C")
        .replace(' ', "%20");
    let resp = s.get(&format!("/dirs?path={path}"))?;
    assert_eq!(status(&resp), "HTTP/1.1 200 OK", "{resp}");
    let v: Value = serde_json::from_str(body(&resp))?;
    let dirs: Vec<(&str, bool)> = v["dirs"]
        .as_array()
        .expect("folders")
        .iter()
        .map(|d| (d["name"].as_str().unwrap_or(""), d["git"] == true))
        .collect();
    assert_eq!(dirs, [("a", true), ("b", false)], "{v}");
    let shown = Path::new(v["path"].as_str().expect("a path")).canonicalize()?;
    assert_eq!(shown, dir.path().canonicalize()?);
    // The breadcrumbs end at the folder, and an empty path is the home folder.
    let last = v["crumbs"]
        .as_array()
        .and_then(|c| c.last())
        .expect("crumbs");
    assert_eq!(last["path"], v["path"], "{v}");
    let home: Value = serde_json::from_str(body(&s.get("/dirs?path=")?))?;
    assert_eq!(home["shown"], "~", "{home}");

    let resp = s.get("/dirs?path=%2Fno%2Fsuch%2Ffolder")?;
    assert_eq!(status(&resp), "HTTP/1.1 404 Not Found", "{resp}");
    Ok(())
}

#[test]
fn serve_takes_no_program() {
    Command::cargo_bin("laura")
        .unwrap()
        .args(["--serve", "--port", "0", "--", "claude"])
        .assert()
        .failure()
        .stderr(predicates::str::contains("--serve takes no program"));
}

#[test]
fn a_second_laura_serve_prints_the_same_address() -> Result<()> {
    let s = Server::start()?;
    let port = s.port.to_string();
    let home = s.home.path();
    // One Laura server for each user: a different port prints the same address too.
    for other in [port.as_str(), "0"] {
        Command::cargo_bin("laura")?
            .args(["--serve", "--port", other])
            .env("HOME", home)
            .env("USERPROFILE", home)
            .assert()
            .success()
            .stdout(format!("http://127.0.0.1:{port}/?t={}\n", s.token));
    }
    Ok(())
}

#[test]
fn the_laura_server_makes_a_new_key_on_each_start() -> Result<()> {
    let Server {
        child, token, home, ..
    } = Server::start()?;
    drop(child);
    let s = Server::start_in(home)?;
    assert_ne!(s.token, token, "the key stayed");
    let old = format!("X-Laura-Key: {token}\r\n");
    let resp = http(s.port, "GET", "/workspaces", &old, "")?;
    assert_eq!(status(&resp), "HTTP/1.1 401 Unauthorized", "{resp}");
    Ok(())
}

#[test]
fn a_port_in_use_returns_an_error_that_names_the_port() -> Result<()> {
    let taken = TcpListener::bind("127.0.0.1:0")?;
    let port = taken.local_addr()?.port().to_string();
    // An own home folder: a Laura server of the developer does not change the result.
    let home = temp()?;
    for mode in ["--serve", "--web"] {
        Command::cargo_bin("laura")
            .unwrap()
            .args([mode, "--port", &port])
            .env("HOME", home.path())
            .env("USERPROFILE", home.path())
            .assert()
            .failure()
            .stderr(predicates::str::contains(format!(
                "port {port} is in use: pass --port"
            )));
    }
    Ok(())
}

/// Read `view` until a `workspaces` frame holds `want`; the frame.
fn workspaces_frame(view: &mut Ws, what: &str, want: impl Fn(&Value) -> bool) -> Result<Value> {
    let mut found = None;
    until(what, || {
        while let Some(f) = read(view) {
            assert!(!matches!(f, Frame::Closed), "the view closed: {what}");
            if f.is("workspaces") {
                found = Some(f.json()).filter(&want);
            }
        }
        Ok(found.is_some())
    })?;
    Ok(found.expect("until found the frame"))
}

#[test]
fn a_view_lists_this_workspace_first() -> Result<()> {
    let home = temp()?;
    let (dir_a, dir_b) = (temp()?, temp()?);
    let args = ["--web", "--", PROGRAM];
    let (_a, url_a) = laura_start(dir_a.path(), &args, Some(home.path()))?;
    let mut view = view(&url_a)?;
    workspaces_frame(&mut view, "workspace A alone", |f| {
        f["list"].as_array().is_some_and(|l| l.len() == 1)
    })?;
    let (b, url_b) = laura_start(dir_b.path(), &args, Some(home.path()))?;
    let frame = workspaces_frame(&mut view, "workspaces A and B", |f| {
        f["list"].as_array().is_some_and(|l| l.len() == 2)
    })?;
    let list = &frame["list"];
    assert_eq!(list[0]["url"], url_a.as_str(), "{frame}");
    assert_eq!(list[0]["current"], true, "{frame}");
    assert_eq!(list[1]["url"], url_b.as_str(), "{frame}");
    assert_eq!(list[1]["current"], false, "{frame}");
    assert_eq!(list[1]["program"], PROGRAM, "{frame}");
    let name = dir_b.path().canonicalize()?;
    let name = name.file_name().expect("a name").to_string_lossy();
    assert!(
        list[1]["root"]
            .as_str()
            .is_some_and(|r| r.ends_with(&*name)),
        "{frame}"
    );
    assert!(list[1]["title"].is_null(), "{frame}");

    drop(b);
    let frame = workspaces_frame(&mut view, "workspace B goes", |f| {
        f["list"].as_array().is_some_and(|l| l.len() == 1)
    })?;
    assert_eq!(frame["list"][0]["url"], url_a.as_str(), "{frame}");
    Ok(())
}

/// #197: the Laura server lists the workspace that the user visited last first; a view lists its
/// own workspace first, then the others by the latest visit.
#[test]
fn recent_workspaces_list_first() -> Result<()> {
    let s = Server::start()?;
    let dirs = [temp()?, temp()?, temp()?];
    let mut spaces = vec![];
    for d in &dirs {
        // Before a visit, the start in ms orders the records.
        thread::sleep(Duration::from_millis(20));
        let (w, url) = s.workspace(d.path())?;
        until("the workspace's row", || Ok(s.record(&url)?.is_some()))?;
        spaces.push((w, url));
    }
    let [a, b, c] = [0, 1, 2].map(|i| spaces[i].1.as_str());
    let urls = |list: &[Value]| -> Vec<String> {
        list.iter()
            .map(|w| w["url"].as_str().unwrap_or("").to_string())
            .collect()
    };
    assert_eq!(urls(&s.workspaces()?), [c, b, a]);

    // A ahead of the newer B: the visit orders the list, not the start.
    let mut view_c = view(c)?;
    let mut view_a = view(a)?;
    send(&mut view_a, json!({"visit": true}));
    until("A first on the Laura server", || {
        Ok(urls(&s.workspaces()?) == [a, c, b])
    })?;
    // C's thread read the records for this frame: its next timed read is about 2 s away.
    workspaces_frame(&mut view_c, "C, then A, then B", |f| {
        f["list"].as_array().is_some_and(|l| urls(l) == [c, a, b])
    })?;
    let mut view_b = view(b)?;
    send(&mut view_b, json!({"visit": true}));
    until("B first on the Laura server", || {
        Ok(urls(&s.workspaces()?) == [b, a, c])
    })?;
    // A new view of C reads the records at once, not with the next timed read.
    let mut again = view(c)?;
    let opened = Instant::now();
    workspaces_frame(&mut again, "C, then B, then A", |f| {
        f["list"].as_array().is_some_and(|l| urls(l) == [c, b, a])
    })?;
    assert!(
        opened.elapsed() < Duration::from_secs(1),
        "the frame came in {:?}",
        opened.elapsed()
    );

    // The connect poke made A's thread read just now: its next timed read is about 2 s away.
    let mut back = view(a)?;
    workspaces_frame(&mut back, "A's kept frame", |_| true)?;
    send(&mut again, json!({"visit": true}));
    until("C first on the Laura server", || {
        Ok(urls(&s.workspaces()?) == [c, b, a])
    })?;
    // The user goes back to A's open tab: A's visit reads the records at once.
    send(&mut back, json!({"visit": true}));
    let shown = Instant::now();
    workspaces_frame(&mut back, "A, then C, then B", |f| {
        f["list"].as_array().is_some_and(|l| urls(l) == [a, c, b])
    })?;
    assert!(
        shown.elapsed() < Duration::from_secs(1),
        "the frame came in {:?}",
        shown.elapsed()
    );
    Ok(())
}

/// #197: of two records on one port, the older start loses, also with a later visit.
#[test]
fn an_older_record_on_a_port_loses_also_with_a_later_visit() -> Result<()> {
    let s = Server::start()?;
    let taken = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://127.0.0.1:{}/?t=x", taken.local_addr()?.port());
    let dir = s.home.path().join(".laura").join("workspaces");
    std::fs::create_dir_all(&dir)?;
    let record = |pid: u64, started: u64, visited: u64| {
        json!({"url": url, "root": "/", "pid": pid, "title": null, "waiting": false,
               "program": PROGRAM, "started": started, "visited": visited})
        .to_string()
    };
    std::fs::write(
        dir.join("999990.json"),
        record(999990, 1, 9_999_999_999_999),
    )?;
    std::fs::write(dir.join("999991.json"), record(999991, 2, 2))?;
    let rows: Vec<Value> = s
        .workspaces()?
        .into_iter()
        .filter(|w| w["url"] == url.as_str())
        .collect();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["pid"], 999991, "{rows:?}");
    assert!(!dir.join("999990.json").exists(), "the older record stayed");
    Ok(())
}

#[test]
fn a_view_learns_the_laura_servers_address_when_it_starts() -> Result<()> {
    let home = temp()?;
    let dir = temp()?;
    // A different program on the port of an old Laura server is no Laura server.
    let other = TcpListener::bind("127.0.0.1:0")?;
    let state = json!({"token": "0".repeat(64), "port": other.local_addr()?.port()});
    std::fs::create_dir_all(home.path().join(".laura"))?;
    std::fs::write(home.path().join(".laura/serve.json"), state.to_string())?;
    let args = ["--web", "--", PROGRAM];
    let (_ws, url) = laura_start(dir.path(), &args, Some(home.path()))?;
    let mut view = view(&url)?;
    let frame = workspaces_frame(&mut view, "the first frame", |_| true)?;
    assert!(frame["server"].is_null(), "{frame}");

    let s = Server::start_in(home)?;
    let server = format!("http://127.0.0.1:{}/?t={}", s.port, s.token);
    // A new view gets the kept frame too.
    workspaces_frame(&mut view, "the Laura server's address", |f| {
        f["server"] == server.as_str()
    })?;
    let mut second = self::view(&url)?;
    workspaces_frame(&mut second, "the kept frame", |f| {
        f["server"] == server.as_str()
    })?;
    Ok(())
}
