//! The Laura server (#94): `laura --serve` through its HTTP routes, as the Laura server's page
//! drives it, and the records that each workspace writes. Each test keeps Laura's data in its own
//! home folder, so the tests' workspaces and Laura servers stay apart. The tests of the page in
//! Chrome are in `tests/serve_page.rs`.

mod common;
#[path = "common/web.rs"]
#[allow(dead_code)] // each test crate uses part of the rig
mod rig;
#[path = "common/serve.rs"]
#[allow(dead_code)] // each crate uses part of the Laura server's rig
mod serve_rig;

use std::net::TcpListener;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use assert_cmd::Command;
use common::Result;
use serde_json::{Value, json};
use tungstenite::Message;

use rig::*;
use serve_rig::*;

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
    // The journals, too, need the key.
    for path in ["/sessions", "/session?id=x"] {
        let none = http(s.port, "GET", path, "", "")?;
        assert_eq!(status(&none), "HTTP/1.1 401 Unauthorized", "{none}");
        let wrong = http(s.port, "GET", path, "X-Laura-Key: nope\r\n", "")?;
        assert_eq!(status(&wrong), "HTTP/1.1 401 Unauthorized", "{wrong}");
    }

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
    for title in ["One", "Two"] {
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
    // At either host that Laura accepts for the Laura server's page (#360).
    let origin = format!("http://127.0.0.1:{0} http://localhost:{0}", s.port);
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
        Ok(s.record(&url_a)?.is_some_and(|w| w["status"] == "waiting"))
    })?;
    let waits = |f: &Value| {
        f["list"].as_array().is_some_and(|l| {
            l.iter()
                .any(|w| w["url"] == url_a.as_str() && w["status"] == "waiting")
        })
    };
    workspaces_frame(&mut view_b, "A waits in B's list", waits)?;
    type_in(&mut view_a, b"x");
    until("A no longer waits", || {
        while read(&mut view_a).is_some() {}
        Ok(s.record(&url_a)?.is_some_and(|w| w["status"] == "idle"))
    })?;
    Ok(())
}

/// #404: with the hooks, a permission prompt marks the workspace as waiting in the list, also with
/// no bell, and the list shows the agent's turn.
#[cfg(unix)]
#[test]
fn a_permission_prompt_waits_in_the_list() -> Result<()> {
    let s = Server::start()?;
    let dir = temp()?;
    let (_ws, url) = s.workspace(dir.path())?;
    let mut view = view(&url)?;
    // The agent runs `laura ready`, and the `laura` plugin's hooks run `laura hook`, in the shell.
    let laura = env!("CARGO_BIN_EXE_laura");
    type_in(
        &mut view,
        format!("\"{laura}\" ready --session s\r").as_bytes(),
    );
    for (event, want) in [
        ("UserPromptSubmit", "working"),
        ("PermissionRequest", "waiting"),
        ("Stop", "idle"),
    ] {
        let hook = json!({"hook_event_name": event, "session_id": "s", "cwd": "/"});
        type_in(
            &mut view,
            format!("printf '%s' '{hook}' | \"{laura}\" hook\r").as_bytes(),
        );
        until(want, || {
            while read(&mut view).is_some() {}
            // An older Laura reads `waiting`.
            Ok(s.record(&url)?
                .is_some_and(|w| w["status"] == want && w["waiting"] == (want == "waiting")))
        })?;
    }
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
        json!({"url": url, "root": "/", "pid": pid, "title": null, "status": "idle",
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

/// #404: during an upgrade, a record from an older Laura, with `waiting` and no `status`, waits in
/// the Laura server's list and in a workspace's list.
#[test]
fn an_older_records_wait_shows_in_every_list() -> Result<()> {
    let s = Server::start()?;
    let taken = TcpListener::bind("127.0.0.1:0")?;
    let old = format!("http://127.0.0.1:{}/?t=x", taken.local_addr()?.port());
    let dir = s.home.path().join(".laura").join("workspaces");
    std::fs::create_dir_all(&dir)?;
    let record = json!({"url": old, "root": "/", "pid": 999990, "title": null, "waiting": true,
                        "program": PROGRAM, "started": 1, "visited": 1});
    std::fs::write(dir.join("999990.json"), record.to_string())?;
    let row = s.record(&old)?.expect("the older record's row");
    assert_eq!(row["status"], "waiting", "{row}");
    let ws = temp()?;
    let (_ws, url) = s.workspace(ws.path())?;
    let mut view = view(&url)?;
    workspaces_frame(&mut view, "the older record waits in the list", |f| {
        f["list"].as_array().is_some_and(|l| {
            l.iter()
                .any(|w| w["url"] == old.as_str() && w["status"] == "waiting")
        })
    })?;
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

/// Write the journal of session `id` in the Laura server's home, one event on each line, each
/// stamped with the session and the agent, as `Journal::log` stamps it.
fn journal(s: &Server, id: &str, events: &[Value]) -> Result<()> {
    let dir = s.home.path().join(".laura").join("sessions");
    std::fs::create_dir_all(&dir)?;
    let mut text = String::new();
    for e in events {
        let mut e = e.clone();
        e["session"] = id.into();
        e["agent"] = "claude".into();
        text.push_str(&format!("{e}\n"));
    }
    Ok(std::fs::write(dir.join(format!("{id}.ndjson")), text)?)
}

/// The folder `name` below the Laura server's home, as a `ready` event names it.
fn root(s: &Server, name: &str) -> Result<String> {
    let dir = s.home.path().canonicalize()?.join(name);
    let dir = dir.to_string_lossy();
    Ok(dir.strip_prefix(r"\\?\").unwrap_or(&dir).to_string())
}

fn sessions(s: &Server, query: &str) -> Result<Vec<Value>> {
    let resp = s.get(&format!("/sessions{query}"))?;
    assert_eq!(status(&resp), "HTTP/1.1 200 OK", "{resp}");
    Ok(serde_json::from_str(body(&resp))?)
}

fn session(s: &Server, id: &str) -> Result<Value> {
    let resp = s.get(&format!("/session?id={id}"))?;
    assert_eq!(status(&resp), "HTTP/1.1 200 OK", "{resp}");
    Ok(serde_json::from_str(body(&resp))?)
}

/// #454: the Sessions page lists the sessions of every folder, newest first, with the folder as the
/// page shows it. A session from before `root` has no folder; a journal with no record is left out.
#[test]
fn sessions_list_every_folder_newest_first() -> Result<()> {
    let s = Server::start()?;
    let (a, b) = (root(&s, "a")?, root(&s, "b")?);
    let ready = |ts: u64, title: &str, root: &str| json!({"type": "ready", "ts": ts, "pid": 1, "title": title, "root": root});
    let say = |ts: u64| json!({"type": "say", "ts": ts, "body": "Done."});
    // A wait is no record: it moves neither the session's time nor its place.
    let wait = json!({"type": "wait", "ts": 20_000, "said": false});
    journal(
        &s,
        "one",
        &[ready(1_000, "Old task", &a), say(2_000), wait.clone()],
    )?;
    journal(&s, "two", &[ready(3_000, "New task", &b), say(9_000)])?;
    journal(
        &s,
        "three",
        &[json!({"type": "say", "ts": 5_000, "body": "Hi."})],
    )?;
    journal(&s, "waits", &[wait])?;

    let list = sessions(&s, "")?;
    let ids: Vec<&str> = list.iter().filter_map(|v| v["id"].as_str()).collect();
    assert_eq!(ids, ["two", "three", "one"], "{list:?}");
    assert_eq!(list[0]["label"], "New task");
    assert_eq!(list[0]["root"], "~/b");
    assert_eq!(list[0]["agent"], "claude");
    assert_eq!(
        (&list[0]["start"], &list[0]["end"]),
        (&json!(3_000), &json!(9_000))
    );
    assert_eq!(list[0]["records"], 2, "the ready and the say");
    assert_eq!(list[1]["root"], Value::Null);
    assert_eq!(list[1]["label"], Value::Null);
    assert_eq!(list[2]["root"], "~/a");
    assert_eq!(list[2]["end"], 2_000);
    Ok(())
}

/// #454: a word of a record's text finds only its session, with the words around the hit.
#[test]
fn the_search_finds_a_session_by_a_records_text() -> Result<()> {
    let s = Server::start()?;
    let a = root(&s, "a")?;
    let ready = json!({"type": "ready", "ts": 1, "pid": 1, "title": "Task", "root": a});
    let response = |ts: u64, body: &str| json!({"type": "response", "ts": ts, "body": body});
    journal(
        &s,
        "hit",
        &[
            ready.clone(),
            response(2, "The parser drops the Zebra token now."),
        ],
    )?;
    journal(&s, "miss", &[ready.clone(), response(3, "Nothing to see.")])?;
    let paste = "<pasted_content id=\"d8b7\">\nthe okapi log\n</pasted_content id=\"d8b7\">";
    journal(
        &s,
        "paste",
        &[
            ready,
            json!({"type": "prompt", "ts": 4, "body": paste}),
            json!({"type": "highlight", "ts": 5, "pane": 1, "start": 2, "end": 2, "path": "/w/main.rs"}),
            json!({"type": "review", "ts": 6, "pane": 2, "path": "/w/plan.md", "comments": 0,
                   "body": "Ok.", "block": "[laura review · pane #2 · /w/plan.md]\n\nOk.\n"}),
        ],
    )?;

    let found = sessions(&s, "?q=zebra%20TOKEN")?;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["id"], "hit");
    assert_eq!(found[0]["snippet"], "The parser drops the Zebra token now.");
    assert_eq!(sessions(&s, "?q=giraffe")?, Vec::<Value>::new());
    // The snippet shows the paste, not Claude Code's marks around it.
    assert_eq!(sessions(&s, "?q=okapi")?[0]["snippet"], "the okapi log");
    // A command's verb and a review's file, as the page shows them.
    for q in ["highlight", "plan.md"] {
        let found = sessions(&s, &format!("?q={q}"))?;
        let ids: Vec<&str> = found.iter().filter_map(|v| v["id"].as_str()).collect();
        assert_eq!(ids, ["paste"], "{q}: {found:?}");
    }
    // The label and the folder find a session too, with no snippet.
    assert_eq!(sessions(&s, "?q=task")?.len(), 3);
    // The folder as the page shows it, not as the journal holds it.
    assert_eq!(sessions(&s, "?q=%7E%2Fa")?.len(), 3);
    Ok(())
}

/// #454: a session shows each record in the journal's order: whose it is, its command's name and
/// file, and Laura's HTML of its text, with a paste as a quote and the user's HTML as text.
#[test]
fn a_session_shows_each_kind_of_record_in_order() -> Result<()> {
    let s = Server::start()?;
    let a = root(&s, "a")?;
    let notes = format!("{a}/notes.md");
    let paste = "Look <script>x()</script>:\n\n<pasted_content id=\"d8b7\">\n# not a heading\n*raw*\n</pasted_content id=\"d8b7\">\n<div id=\"x\">kept</div>\n";
    let body = "Ship it.\n\n<details>x</details>";
    let block = format!(
        "[laura review · pane #1 · {notes}]\n\n{body}\n\nL3  ## Plan\n      > [user] Say why.\n"
    );
    journal(
        &s,
        "kinds",
        &[
            json!({"type": "ready", "ts": 1, "pid": 1, "title": "Notes", "root": a}),
            json!({"type": "prompt", "ts": 2, "body": paste}),
            json!({"type": "open", "ts": 3, "pane": 1, "path": notes}),
            json!({"type": "highlight", "ts": 4, "pane": 1, "start": 3, "end": 5, "path": notes}),
            json!({"type": "response", "ts": 5, "body": "See **the plan**."}),
            json!({"type": "wait", "ts": 6, "said": false}),
            // The user's own close shows no record, as in the History.
            json!({"type": "close", "ts": 6, "pane": 1, "all": false, "by": "user"}),
            json!({"type": "review", "ts": 7, "pane": 1, "path": notes, "comments": 1,
                   "body": body, "block": block}),
            json!({"type": "response", "ts": 8, "body": "Fixed."}),
            // As the History: one ready record, with the latest title.
            json!({"type": "ready", "ts": 9, "pid": 1, "title": "Notes v2", "root": a}),
            json!({"type": "ready", "ts": 10, "pid": 1, "root": a}),
        ],
    )?;

    let v = session(&s, "kinds")?;
    assert_eq!(v["label"], "Notes v2");
    assert_eq!(v["root"], "~/a");
    let r = v["records"].as_array().expect("records");
    let kinds: Vec<(&str, &str)> = r
        .iter()
        .map(|r| {
            (
                r["kind"].as_str().unwrap_or(""),
                r["by"].as_str().unwrap_or(""),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("command", "agent"),
            ("prompt", "user"),
            ("command", "agent"),
            ("command", "agent"),
            ("response", "agent"),
            ("review", "user"),
            ("response", "agent"),
        ]
    );
    assert_eq!(
        (&r[0]["verb"], &r[0]["target"]),
        (&json!("ready"), &json!("Notes v2"))
    );
    let prompt = r[1]["html"].as_str().expect("html");
    assert!(prompt.contains("&lt;script&gt;"), "{prompt}");
    assert!(!prompt.contains("<script"), "{prompt}");
    assert!(
        prompt
            .contains("<blockquote class=\"paste\"><pre># not a heading\n*raw*</pre></blockquote>"),
        "{prompt}"
    );
    assert!(!prompt.contains("pasted_content"), "{prompt}");
    // The user typed the HTML block as text.
    assert!(
        prompt.contains("&lt;div id=&quot;x&quot;&gt;kept&lt;/div&gt;"),
        "{prompt}"
    );
    assert_eq!(
        (&r[2]["verb"], &r[2]["target"]),
        (&json!("open"), &json!("notes.md"))
    );
    assert_eq!(
        (&r[3]["verb"], &r[3]["target"]),
        (&json!("highlight"), &json!("notes.md:L3–5"))
    );
    assert!(
        r[4]["html"]
            .as_str()
            .expect("html")
            .contains("<strong>the plan</strong>")
    );
    assert_eq!(
        (&r[5]["path"], &r[5]["comments"]),
        (&json!("notes.md"), &json!(1))
    );
    let review = r[5]["html"].as_str().expect("html");
    assert!(review.starts_with("<p>Ship it.</p>"), "{review}");
    assert!(
        review.contains("L3  ## Plan\n      &gt; [user] Say why."),
        "{review}"
    );
    assert!(!review.contains("[laura review"), "{review}");
    assert!(
        review.contains("&lt;details&gt;x&lt;/details&gt;"),
        "{review}"
    );
    assert!(!review.contains("<details>"), "{review}");
    Ok(())
}

/// #454: a journal from before #453 shows its says, replies and reviews. A highlight with no path
/// names the file of its pane's last open.
#[test]
fn a_journal_from_before_453_shows_says_replies_and_reviews() -> Result<()> {
    let s = Server::start()?;
    journal(
        &s,
        "old",
        &[
            json!({"type": "ready", "ts": 1, "pid": 1, "title": null, "root": null}),
            json!({"type": "open", "ts": 2, "pane": 2, "path": "/w/main.rs"}),
            json!({"type": "highlight", "ts": 3, "pane": 2, "start": 7, "end": 7}),
            json!({"type": "say", "ts": 4, "body": "Look at line 7."}),
            json!({"type": "reply", "ts": 5, "body": "Why?"}),
            json!({"type": "reply", "ts": 6, "body": "Lost.", "error": "no shell"}),
            json!({"type": "review", "ts": 7, "pane": 2, "path": "/w/main.rs", "comments": 2,
                   "body": "Rename it."}),
            // Between #274 and #276, Laura wrote the chat's message box as `message`.
            json!({"type": "message", "ts": 8, "body": "Thanks."}),
        ],
    )?;
    let v = session(&s, "old")?;
    let r = v["records"].as_array().expect("records");
    let kinds: Vec<&str> = r.iter().filter_map(|r| r["kind"].as_str()).collect();
    assert_eq!(
        kinds,
        [
            "command", "command", "command", "say", "reply", "review", "prompt"
        ]
    );
    assert_eq!(r[2]["target"], "main.rs:L7");
    assert_eq!(r[4]["html"], "<p>Why?</p>\n");
    assert_eq!(
        (&r[5]["path"], &r[5]["comments"]),
        (&json!("main.rs"), &json!(2))
    );
    assert_eq!(r[5]["html"], "<p>Rename it.</p>\n");
    assert_eq!(
        (&r[6]["by"], &r[6]["html"]),
        (&json!("user"), &json!("<p>Thanks.</p>\n"))
    );
    Ok(())
}

/// #454: an id names a journal in the sessions folder only.
#[test]
fn a_session_outside_the_sessions_folder_is_not_found() -> Result<()> {
    let s = Server::start()?;
    journal(&s, "x", &[json!({"type": "say", "ts": 1, "body": "Hi."})])?;
    for id in ["../serve", "..%2Fserve", "nope"] {
        let resp = s.get(&format!("/session?id={id}"))?;
        assert_eq!(status(&resp), "HTTP/1.1 404 Not Found", "{id}: {resp}");
    }
    assert_eq!(
        session(&s, "x")?["records"].as_array().map(Vec::len),
        Some(1)
    );
    Ok(())
}
