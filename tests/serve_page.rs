//! The Laura server's page in Chrome: the list, the frames, the rail and the side nav. The whole
//! binary is in nextest's `chrome` group (`.config/nextest.toml`).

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
#[path = "common/serve.rs"]
#[allow(dead_code)] // each crate uses part of the Laura server's rig
mod serve_rig;

use std::io;
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;

use common::Result;
use serde_json::{Value, json};

use rig::*;
use serve_rig::*;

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
    page_on(s, chrome, n, "127.0.0.1")
}

/// `page_with`, with the page at `host`.
fn page_on(s: &Server, chrome: &Path, n: usize, host: &str) -> client_rig::Client {
    let url = format!("http://{host}:{}/?t={}", s.port, s.token);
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

/// The center of the page's element `id`, in CSS px from the viewport's top left.
fn center(c: &client_rig::Client, id: &str) -> Result<(f64, f64)> {
    let js = format!(
        "(() => {{ const r = document.getElementById({id:?}).getBoundingClientRect();
            return [r.x + r.width / 2, r.y + r.height / 2]; }})()"
    );
    let v = c.eval(&js).map_err(anyhow::Error::msg)?;
    Ok((v[0].as_f64().expect("x"), v[1].as_f64().expect("y")))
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

/// #356: **New workspace…** in a framed workspace's pane selector shows the start form with the
/// focus in Folder and its text selected, as `+` on the rail does. #369: a second **Open** of the
/// kept frame gives the keystrokes to the shell again, after the hidden frame lost its inner focus.
#[test]
fn new_workspace_in_the_pane_selector_shows_the_start_form_ready() -> Result<()> {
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
    c.press(client_rig::CTRL_P);
    let open = "!document.getElementById('popup').hidden";
    in_frame(&c, &url, "the pane selector", open)?;
    c.type_text("new workspace");
    let row = format!(
        "(() => {{ const r = document.querySelector('#prows .prow.on');
            return !!r && new URL(r.dataset.url).origin === 'http://127.0.0.1:{}'; }})()",
        s.port
    );
    in_frame(&c, &url, "the New workspace row", &row)?;
    c.press(client_rig::ENTER);
    let ready = "document.getElementById('stage').hidden
        && document.activeElement?.id === 'folder'
        && document.activeElement.selectionStart === 0
        && document.activeElement.selectionEnd === document.activeElement.value.length";
    c.wait("the start form with the focus in Folder", ready, || {});

    open_row(&c, dir.path());
    in_frame(
        &c,
        &url,
        "the shell's focus again",
        "!!document.activeElement?.closest('#p0 .term')",
    )?;
    // Ctrl+P's keyup can reach the pane selector, not the shell: xterm drops inserted text until a
    // key comes up in the shell.
    c.press(client_rig::ENTER);
    // The frame's world can't read the shell's buffer, so the shell writes a file.
    c.type_text("echo x> xq");
    c.press(client_rig::ENTER);
    until("the shell's file", || Ok(dir.path().join("xq").exists()))?;
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #360: at `localhost`, the page frames a workspace, takes its title and gives it the keyboard,
/// and **New workspace…** in its pane selector shows the start form, as at 127.0.0.1. #369: a
/// second **Open** gives the keystrokes to the shell again, in a frame from another site.
#[test]
fn the_page_at_localhost_shows_a_workspace_in_a_frame() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let dir = temp()?;
    let (_ws, url) = s.workspace(dir.path())?;
    until("the workspace's row", || Ok(s.record(&url)?.is_some()))?;
    let c = page_on(&s, &chrome, 1, "localhost");
    open_row(&c, dir.path());
    // The title comes from the framed web app once it paints.
    let name = dir.path().file_name().expect("a name").to_string_lossy();
    c.wait(
        "the workspace's title on the browser tab",
        &format!("document.title === 'Laura · {name}'"),
        || {},
    );
    // The frame sends its title before its layout comes, and takes no Ctrl+P without a layout.
    in_frame(
        &c,
        &url,
        "the framed shell",
        &format!("{PAINTED} && !!document.activeElement?.closest('#p0 .term')"),
    )?;

    // The frame knows the Laura server once it sends its title, so its pane selector has the row.
    c.press(client_rig::CTRL_P);
    c.type_text("new workspace");
    c.press(client_rig::ENTER);
    let ready = "document.getElementById('stage').hidden
        && document.activeElement?.id === 'folder'";
    c.wait("the start form with the focus in Folder", ready, || {});

    open_row(&c, dir.path());
    in_frame(
        &c,
        &url,
        "the shell's focus again",
        "!!document.activeElement?.closest('#p0 .term')",
    )?;
    c.press(client_rig::ENTER); // see `new_workspace_in_the_pane_selector_shows_the_start_form_ready`
    // The frame's world can't read the shell's buffer, so the shell writes a file.
    c.type_text("echo x> xq");
    c.press(client_rig::ENTER);
    until("the shell's file", || Ok(dir.path().join("xq").exists()))?;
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

/// #356: `+` on the rail shows the start form with the focus in Folder, and with no error or
/// folder browser of the last start, over a shown workspace;
/// the new workspace shows in its own frame, and the one that showed before stays live.
#[test]
fn the_rails_plus_starts_a_workspace_beside_the_shown_one() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let (dir_a, dir_b) = (temp()?, temp()?);
    let (_a, url_a) = s.workspace(dir_a.path())?;
    until("A's row", || Ok(s.record(&url_a)?.is_some()))?;
    let c = page_with(&s, &chrome, 1);
    // A failed start and an open folder browser, which `+` must not keep.
    let (x, y) = center(&c, "folder")?;
    c.hover(x, y);
    c.click(x, y);
    // Any insert into a path gives a missing folder.
    c.type_text("/no-such-folder");
    c.press(client_rig::ENTER);
    c.wait(
        "the start's error",
        "!document.getElementById('err').hidden",
        || {},
    );
    let (x, y) = center(&c, "browse")?;
    c.hover(x, y);
    c.click(x, y);
    c.wait(
        "the folder browser",
        "!document.getElementById('fb').hidden",
        || {},
    );
    c.eval("document.getElementById('pin').click()")
        .map_err(anyhow::Error::msg)?;
    nav_row(&c, dir_a.path());
    in_frame(&c, &url_a, "A's framed shell", PAINTED)?;

    let (x, y) = center(&c, "new")?;
    c.hover(x, y);
    c.click(x, y);
    let form = "document.getElementById('stage').hidden \
        && document.activeElement?.id === 'folder' \
        && document.getElementById('err').hidden && document.getElementById('fb').hidden";
    assert_eq!(c.eval(form), Ok(json!(true)));
    // Folder's text is selected, so the typed folder replaces it.
    c.type_text(&dir_b.path().to_string_lossy());
    c.press(client_rig::ENTER);

    let root = dir_b.path().canonicalize()?;
    let mut started = None;
    until("B's row", || {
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
    let url_b = row["url"].as_str().expect("a url").to_string();
    let b = dir_b
        .path()
        .file_name()
        .expect("a name")
        .to_string_lossy()
        .into_owned();
    let kept = format!(
        "(() => {{ const fs = [...document.querySelectorAll('#stage iframe')];
            const a = fs.find(f => f.src.startsWith({url_a:?}));
            const b = fs.find(f => f.src.startsWith({url_b:?}));
            return !document.getElementById('stage').hidden
                && !!a?.classList.contains('off') && !!b && !b.classList.contains('off')
                && document.querySelector('#navp .nr.cur')?.textContent === {b:?}; }})()"
    );
    c.wait("B shows, and A keeps its frame", &kept, || {});
    in_frame(&c, &url_b, "B's framed shell", PAINTED)?;
    assert!(s.record(&url_a)?.is_some(), "A still runs");
    assert_eq!(c.eval_in_frame(&url_a, PAINTED), Ok(json!(true)));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #355: while the side nav is condensed, the rail's Workspaces tab shows a workspace's wait, with
/// no reload; the pinned side nav shows the wait on the workspace's row, and the rail shows it
/// again while Sessions shows (#454).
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
                && r.title === r.querySelector('.t').textContent + ' · Waiting for you'; }})()"
    );
    c.wait("the wait on the side nav's row", &row, || {});
    // Sessions hides the pinned side nav, so the rail shows the wait (#454).
    c.eval("document.getElementById('sstab').click()")
        .map_err(anyhow::Error::msg)?;
    c.wait("the dot while Sessions shows", dot, || {});
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #404: a session label too long for the side nav ends in "…" inside the side nav, and the row's
/// tooltip shows the whole session label.
#[test]
fn a_long_label_ends_in_an_ellipsis_with_its_title() -> Result<()> {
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
    let laura = env!("CARGO_BIN_EXE_laura");
    let title = "a-session-label-much-too-long-for-the-side-nav-of-the-laura-server";
    type_in(
        &mut v,
        format!("\"{laura}\" ready --session s --title {title}\r").as_bytes(),
    );
    let clipped = format!(
        "(() => {{ const r = document.querySelector('#navp .nr'), t = r?.querySelector('.t');
            const nav = document.getElementById('navp');
            return t?.textContent === {title:?} && r.title === {title:?}
                && t.scrollWidth > t.clientWidth && nav.scrollWidth === nav.clientWidth; }})()"
    );
    c.wait("the clipped session label", &clipped, || {
        while read(&mut v).is_some() {}
    });
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #404: with the hooks, a side nav row's dot pulses while the agent works, is amber at a
/// permission prompt, and is plain once the agent's turn ends.
#[cfg(unix)] // the hooks' JSON goes through `printf` in the shell
#[test]
fn the_side_nav_dot_pulses_while_the_agent_works() -> Result<()> {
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
    let laura = env!("CARGO_BIN_EXE_laura");
    type_in(
        &mut v,
        format!("\"{laura}\" ready --session s\r").as_bytes(),
    );
    let mut hook = |event: &str, dot: &str| {
        let hook = json!({"hook_event_name": event, "session_id": "s", "cwd": "/"});
        type_in(
            &mut v,
            format!("printf '%s' '{hook}' | \"{laura}\" hook\r").as_bytes(),
        );
        let js = format!(
            "(() => {{ const d = document.querySelector('#navp .nr .wdot'); return !!d && {dot}; }})()"
        );
        c.wait(event, &js, || while read(&mut v).is_some() {});
    };
    hook(
        "UserPromptSubmit",
        "d.className === 'wdot wk' && d.getAnimations()[0]?.playState === 'running'",
    );
    hook("PermissionRequest", "d.className === 'wdot w'");
    hook("Stop", "d.className === 'wdot'");
    c.call(
        "Emulation.setEmulatedMedia",
        json!({"features": [{"name": "prefers-reduced-motion", "value": "reduce"}]}),
    );
    hook(
        "UserPromptSubmit",
        "d.className === 'wdot wk' && !d.getAnimations().length",
    );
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
        document.getElementById('navp').checkVisibility(), document.getElementById('pin').title]";
    c.wait(
        "the page",
        "!document.getElementById('signed').hidden",
        || {},
    );
    assert_eq!(
        c.eval(pinned),
        Ok(json!(["false", false, "Pin the side nav beside the page"]))
    );
    c.eval("document.getElementById('pin').click()")
        .map_err(anyhow::Error::msg)?;
    reload(&c);
    assert_eq!(
        c.eval(pinned),
        Ok(json!(["true", true, "Pin the side nav beside the page"]))
    );
    c.eval("document.getElementById('pin').click()")
        .map_err(anyhow::Error::msg)?;
    reload(&c);
    assert_eq!(
        c.eval(pinned),
        Ok(json!(["false", false, "Pin the side nav beside the page"]))
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #355: a click on the rail's **Workspaces** keeps the side nav that the rail's hover showed, and
/// `Enter` on **Workspaces** hides it; an unpin under the pointer keeps the side nav, and
/// **Workspaces** tells whether the side nav shows.
#[test]
fn the_workspaces_tab_shows_the_side_nav() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let c = page_with(&s, &chrome, 0);
    let (x, y) = center(&c, "wstab")?;
    let shown = "[document.getElementById('navp').checkVisibility(), \
        document.getElementById('wstab').getAttribute('aria-expanded')]";
    c.hover(x, y);
    c.click(x, y);
    assert_eq!(c.eval(shown), Ok(json!([true, "true"])));
    c.eval("document.getElementById('wstab').focus()")
        .map_err(anyhow::Error::msg)?;
    c.press(client_rig::ENTER);
    assert_eq!(c.eval(shown), Ok(json!([false, "false"])));
    // An unpin under the pointer keeps the side nav, as the rail's hover shows it.
    let (x, y) = center(&c, "pin")?;
    c.hover(x, y);
    c.click(x, y);
    c.click(x, y);
    assert_eq!(c.eval(shown), Ok(json!([true, "true"])));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #355: the side nav that `Enter` on the rail's **Workspaces** showed hides on `Esc`, and on a
/// click in the shown workspace, as no pointer leaves it.
#[test]
fn a_floating_side_nav_closes_when_the_focus_leaves() -> Result<()> {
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
    let shown = "document.getElementById('navp').checkVisibility()";
    c.eval("document.getElementById('wstab').focus()")
        .map_err(anyhow::Error::msg)?;
    c.press(client_rig::ENTER);
    assert_eq!(c.eval(shown), Ok(json!(true)));
    c.press(client_rig::ESCAPE);
    assert_eq!(c.eval(shown), Ok(json!(false)));
    c.press(client_rig::ENTER);
    assert_eq!(c.eval(shown), Ok(json!(true)));
    let (x, y) = center(&c, "stage")?;
    c.click(x, y);
    c.wait("the side nav hides", &format!("!{shown}"), || {});
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #355: the stopped card shows when the Laura server stops while the page shows a workspace.
#[test]
fn the_stopped_card_shows_over_a_shown_workspace() -> Result<()> {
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
    s.post("/quit", json!({}))?;
    c.wait(
        "the stopped card",
        "document.getElementById('stopped').checkVisibility() \
         && document.getElementById('stage').hidden",
        || {},
    );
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

/// #355: a list read that fails while the network is down shows the stopped card; the stream that
/// connects again takes the stopped card away, so it does not hide the list. Chrome's offline mode
/// keeps an open stream, so the page goes through a proxy that drops its connections.
#[test]
fn the_list_shows_again_when_its_stream_connects_after_a_drop() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let p = Proxy::start(s.port)?;
    let url = format!("http://127.0.0.1:{}/?t={}", p.port, s.token);
    let c = client_rig::Client::launch(&chrome, &url, || {});
    c.wait(
        "the list",
        "document.querySelector('#rows li') !== null",
        || {},
    );
    p.down(true);
    c.wait(
        "the stopped card",
        "document.getElementById('stopped').checkVisibility()",
        || {},
    );
    p.down(false);
    // `EventSource` connects again after about 3 s.
    c.wait(
        "the list again",
        "!document.getElementById('signed').hidden && document.getElementById('stopped').hidden",
        || {},
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A TCP proxy to the Laura server, as a network that drops: while it is down, the proxy ends each
/// connection and closes each new one.
struct Proxy {
    port: u16,
    /// Down, and each connection, both sides.
    state: Arc<Mutex<(bool, Vec<TcpStream>)>>,
}

impl Proxy {
    fn start(to: u16) -> Result<Proxy> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let state = Arc::new(Mutex::new((false, vec![])));
        let st = Arc::clone(&state);
        thread::spawn(move || {
            for page in listener.incoming().flatten() {
                let mut st = st.lock().expect("the proxy's state");
                let up = match st.0 {
                    false => TcpStream::connect(("127.0.0.1", to)),
                    true => Err(io::ErrorKind::ConnectionRefused.into()),
                };
                let Ok(up) = up else {
                    // Closed: the page reads no reply.
                    let _ = page.shutdown(Shutdown::Both);
                    continue;
                };
                for (from, to) in [(&page, &up), (&up, &page)] {
                    let (mut from, mut to) = (
                        from.try_clone().expect("a clone"),
                        to.try_clone().expect("a clone"),
                    );
                    thread::spawn(move || {
                        // The copy ends when either side closes: the error says which.
                        let _ = io::copy(&mut from, &mut to);
                        let _ = from.shutdown(Shutdown::Both);
                        let _ = to.shutdown(Shutdown::Both);
                    });
                }
                st.1.extend([page, up]);
            }
        });
        Ok(Proxy { port, state })
    }

    fn down(&self, down: bool) {
        let mut st = self.state.lock().expect("the proxy's state");
        st.0 = down;
        for c in st.1.drain(..) {
            // A connection that already closed has nothing to end.
            let _ = c.shutdown(Shutdown::Both);
        }
    }
}

/// #355: a stop that the Laura server answers with an error keeps the list: the Laura server
/// still runs.
#[test]
fn a_failed_stop_keeps_the_list() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let c = page_with(&s, &chrome, 0);
    c.eval(
        "(() => {
            const fetch = window.fetch;
            window.fetch = (url, opts) => new URL(url, location).pathname === '/quit'
                ? Promise.resolve(new Response('', { status: 403 }))
                : fetch(url, opts);
        })()",
    )
    .map_err(anyhow::Error::msg)?;
    let reads = "performance.getEntriesByType('resource')\
        .filter(e => new URL(e.name).pathname === '/workspaces').length";
    let before = c.eval(reads).map_err(anyhow::Error::msg)?;
    c.eval(
        "document.getElementById('stopSrv').click(); document.getElementById('stopYes').click()",
    )
    .map_err(anyhow::Error::msg)?;
    c.wait("the list read again", &format!("{reads} > {before}"), || {});
    let shown =
        "document.getElementById('stopped').hidden && !document.getElementById('signed').hidden";
    c.wait("the list", shown, || {});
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

/// Hold the body of the page's next reply to `path`: `__hold()` releases the body, and `__held`
/// settles once the page has the body.
fn hold(path: &str) -> String {
    format!(
        "(() => {{
    const fetch = window.fetch;
    window.__hold = null;
    window.fetch = async (...args) => {{
        const res = await fetch(...args);
        if (new URL(res.url).pathname !== {path:?}) return res;
        window.fetch = fetch;
        const gate = new Promise(r => (window.__hold = r));
        for (const k of ['text', 'json']) {{
            const read = res[k].bind(res);
            res[k] = () => (window.__held = gate.then(read));
        }}
        return res;
    }};
}})()"
    )
}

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
    c.eval(&hold("/workspaces")).map_err(anyhow::Error::msg)?;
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
    c.eval(&hold("/workspaces")).map_err(anyhow::Error::msg)?;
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

/// The center of the page's first element that `selector` finds, in CSS px.
fn center_of(c: &client_rig::Client, selector: &str) -> Result<(f64, f64)> {
    let js = format!(
        "(() => {{ const r = document.querySelector({selector:?}).getBoundingClientRect();
            return [r.x + r.width / 2, r.y + r.height / 2]; }})()"
    );
    let v = c.eval(&js).map_err(anyhow::Error::msg)?;
    Ok((v[0].as_f64().expect("x"), v[1].as_f64().expect("y")))
}

/// A click in the middle of the page's first element that `selector` finds.
fn click_on(c: &client_rig::Client, selector: &str) -> Result<()> {
    let (x, y) = center_of(c, selector)?;
    c.hover(x, y);
    c.click(x, y);
    Ok(())
}

/// #454: the magnifying glass on the rail shows the past sessions by folder, newest first, and the
/// newest session's records under one avatar for each run. The folder filter and the search keep
/// only the sessions that match, and the chosen folder stays across a search; **Workspaces** shows
/// the list of the workspaces again.
#[test]
fn the_magnifying_glass_shows_past_sessions() -> Result<()> {
    let Some((chrome, _one)) = browser_rig::chrome() else {
        return Ok(());
    };
    let s = Server::start()?;
    let home = s.home.path().canonicalize()?;
    let home = home.to_string_lossy();
    let home = home.strip_prefix(r"\\?\").unwrap_or(&home);
    let dir = s.home.path().join(".laura").join("sessions");
    std::fs::create_dir_all(&dir)?;
    // A folder name, a title and a review's URL too long for the window's width.
    let alpha = format!("alpha-{}", "a".repeat(70));
    let old_title = format!("Old task {}", "g".repeat(60));
    let url = format!("http://127.0.0.1:41000/?t={}", "0123456789abcdef".repeat(4));
    let write = |id: &str, events: &[Value]| -> Result<()> {
        let text: String = events.iter().map(|e| format!("{e}\n")).collect();
        Ok(std::fs::write(dir.join(format!("{id}.ndjson")), text)?)
    };
    write(
        "old",
        &[
            json!({"type": "ready", "ts": 1_000, "pid": 1, "title": old_title, "root": format!("{home}/{alpha}/{alpha}")}),
            json!({"type": "prompt", "ts": 1_500, "body": "See:\n<pasted_content id=\"1\">\nline one\nline two\n</pasted_content id=\"1\">"}),
            json!({"type": "say", "ts": 2_000, "body": "> The giraffe is done."}),
        ],
    )?;
    write(
        "new",
        &[
            json!({"type": "prompt", "ts": 3_000, "body": "Find the zebra."}),
            json!({"type": "ready", "ts": 4_000, "pid": 1, "title": "New task", "root": format!("{home}/beta")}),
            json!({"type": "open", "ts": 4_500, "pane": 1, "path": url}),
            json!({"type": "response", "ts": 5_000, "body": "Found it.", "agent": "claude"}),
            json!({"type": "review", "ts": 6_000, "path": url, "comments": 2,
                "block": format!("[laura review · pane #1 · {url}]\nL1 \"a\"\n> [user] The first thread.\n\nL2 \"b\"\n> [user] The second thread.")}),
        ],
    )?;
    let c = page_with(&s, &chrome, 0);

    click_on(&c, "#sstab")?;
    let shown = format!("(() => {{ const rows = [...document.querySelectorAll('#slist .srow')].map(b => b.dataset.key);
        const gs = [...document.querySelectorAll('#slist .gh')].map(g => g.textContent);
        return document.getElementById('snav').checkVisibility() && document.getElementById('signed').hidden
            && rows.join() === 'new,old' && gs.join() === '~/beta,~/{alpha}/{alpha}'
            && document.querySelector('#sessions h1')?.textContent === 'New task'
            && document.querySelectorAll('#sessions .sgrp').length === 3
            && document.querySelectorAll('#sessions .av').length === 3
            && document.querySelectorAll('#sessions .scard').length === 5; }})()");
    c.wait("the newest session", &shown, || {});
    // The review's threads show in full, and the agent's avatar keeps Sessions' size and color:
    // the web app's `.threads` and `.av` rules share `style.css`.
    let threads = "(() => { const p = document.querySelector('#sessions pre.sthreads');
        return p.textContent.includes('> [user] The second thread.') && p.scrollHeight <= p.clientHeight; })()";
    assert_eq!(c.eval(threads), Ok(json!(true)));
    let agent = "(() => { const a = document.querySelector('#sessions .sgrp .av.agent');
        return [getComputedStyle(a).backgroundColor, a.getBoundingClientRect().width]; })()";
    assert_eq!(c.eval(agent), Ok(json!(["rgb(79, 91, 213)", 24])));

    // In a narrow window, no Sessions text is cut or overflows its box: a long URL, title or
    // folder wraps. Only a box that scrolls (`.md pre`, the popover's list) may be wider inside.
    const CUT: &str = "[...document.querySelectorAll('#snav *, #sessions *, #sfpop *')]
        .filter(e => e.scrollWidth > e.clientWidth + 1 && !['auto', 'scroll'].includes(getComputedStyle(e).overflowX))
        .map(e => e.className || e.tagName)";
    c.resize(760, 900);
    assert_eq!(c.eval(CUT), Ok(json!([])), "the newest session");

    click_on(&c, "#slist .srow[data-key='old']")?;
    let marked = format!(
        "[...document.querySelectorAll('#slist [aria-current]')].map(b => b.dataset.key).join() === 'old' \
        && document.querySelector('#sessions h1')?.textContent === '{old_title}'"
    );
    c.wait("the mark on the chosen row alone", &marked, || {});
    assert_eq!(c.eval(CUT), Ok(json!([])), "a long title and folder");
    // A paste and a `>` quote end with their text, with no empty band under it.
    let bands = format!("{}('#sessions blockquote')", client_rig::QUOTE_BANDS);
    assert_eq!(c.eval(&bands), Ok(json!([0, 0])), "the paste and the quote");

    // The filter button opens the folders: name, parent and count, newest first.
    click_on(&c, "#sfbtn")?;
    let open = "document.getElementById('sfpop').matches(':popover-open') \
        && document.activeElement?.id === 'sfq'";
    c.wait("the folder popover", open, || {});
    assert_eq!(c.eval(CUT), Ok(json!([])), "the folder popover");
    let options = "[...document.querySelectorAll('#sfolders li')] \
        .map(li => [...li.children].map(e => e.textContent).join(' ')).join()";
    assert_eq!(
        c.eval(options),
        Ok(json!(format!("All folders 2,beta ~ 1,{alpha} ~/{alpha} 1")))
    );
    let chosen = "[...document.querySelectorAll('#sfolders [aria-selected]')].map(li => li.textContent).join()";
    assert_eq!(c.eval(chosen), Ok(json!("All folders2")));
    c.type_text("alp");
    c.press(client_rig::ENTER);
    let alpha = "[...document.querySelectorAll('#slist .srow')].map(b => b.dataset.key).join() === 'old' \
        && !document.getElementById('sfpop').matches(':popover-open') \
        && document.getElementById('sfbtn').classList.contains('on')";
    c.wait("the folder's session", alpha, || {});

    // A search with no hit in the chosen folder keeps the folder.
    click_on(&c, "#sq")?;
    c.type_text("zebra");
    let none = "document.querySelector('#slist .gh')?.textContent === 'No session matches.' \
        && document.getElementById('sfbtn').classList.contains('on')";
    c.wait("no session in the folder", none, || {});

    click_on(&c, "#sfbtn")?;
    c.wait("the folder popover", open, || {});
    click_on(&c, "#sfolders li[data-root='']")?;
    let found = "[...document.querySelectorAll('#slist .srow')].map(b => b.dataset.key).join() === 'new' \
        && document.querySelector('#slist .srow .s')?.textContent === 'Find the zebra.' \
        && document.getElementById('scount').textContent === '1 found' \
        && !document.getElementById('sfbtn').classList.contains('on')";
    c.wait("the session that holds the word", found, || {});

    // A list that comes while the popover is open keeps the folder that `↓` marked.
    c.eval(&hold("/sessions")).map_err(anyhow::Error::msg)?;
    click_on(&c, "#sq")?;
    c.type_text(" ");
    c.wait("the held search", "window.__hold !== null", || {});
    click_on(&c, "#sfbtn")?;
    c.wait("the folder popover", open, || {});
    const ARROW_DOWN: browser_rig::Keystroke = ("ArrowDown", "ArrowDown", 40, 0, "");
    c.press(ARROW_DOWN);
    c.press(ARROW_DOWN);
    c.eval(RELEASE).map_err(anyhow::Error::msg)?;
    c.press(client_rig::ENTER);
    let beta = "document.getElementById('sfbtn').classList.contains('on') \
        && document.getElementById('sfbtn').getAttribute('aria-label') === 'Filter by folder: ~/beta'";
    c.wait("the marked folder", beta, || {});

    // **Workspaces** by keyboard closes the popover with Sessions.
    click_on(&c, "#sfbtn")?;
    c.wait("the folder popover", open, || {});
    c.eval("document.getElementById('wstab').focus()")
        .map_err(anyhow::Error::msg)?;
    c.press(client_rig::ENTER);
    let list = "!document.getElementById('signed').hidden && document.getElementById('snav').hidden \
        && document.getElementById('sessions').hidden \
        && !document.getElementById('sfpop').matches(':popover-open')";
    c.wait("the list of the workspaces", list, || {});
    assert_eq!(c.errors(), json!([]));
    Ok(())
}
