//! The web app's client (#228): the real page in Chrome, driven by the user's keys, with Laura's
//! state and the page's DOM checked after each step. Each test skips when neither Chrome nor Edge
//! is installed; under `CI`, it fails.

#[path = "common/browser.rs"]
#[allow(dead_code)] // each browser test crate uses part of the browser rig
mod browser_rig;
#[path = "common/client.rs"]
mod client_rig;
mod common;
#[path = "common/web.rs"]
#[allow(dead_code)] // each test crate uses part of the rig
mod rig;

use common::Result;
use laura::tab::{Jump, Mode, UserAction};
use serde_json::{Value, json};

use browser_rig::{bare, chrome};
use client_rig::*;
use rig::{Rig, fake_nvim};

/// What a file pane shows when the diff view flips or a link goes to a line, and the line that the
/// pointer picks (#406).
#[path = "client/cursor_view.rs"]
mod cursor_view;
/// An HTML page and a browser pane scroll in one way (#418).
#[path = "client/each_pane.rs"]
mod each_pane;
/// The space between a markdown pane's blocks, a copy across them (#407), and a jump to a thread (#418).
#[path = "client/markdown_blocks.rs"]
mod markdown_blocks;

/// The user collapsed the shell (#455).
const COLLAPSED: &str = "layout.panes.find(p => p.id === 0).collapsed";

/// The user collapses the shell before the page opens, so the panes fill the workspace and the
/// first line is between panes 1 and 2. The focus goes to pane `to`.
fn collapse(r: &mut Rig, to: u64) {
    r.tab
        .act(UserAction::ToggleShell { to: Some(to) })
        .expect("the web app's shell collapses");
}

/// A file of five lines, `line 1` to `line 5`, open in pane 1.
fn open_five(r: &mut Rig) -> Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("five.txt");
    std::fs::write(
        &path,
        (1..=5).map(|n| format!("line {n}\n")).collect::<String>(),
    )?;
    assert_eq!(r.drive(&["open", &path.to_string_lossy()]), "1");
    Ok(dir)
}

#[test]
fn the_web_app_loads_and_paints() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    // The URL holds the token, so Chrome's log holds the token unless Laura drops a page's console.
    // shortcut: no reply orders Chrome's log write; a late write passes the check falsely, so the
    // steps below run before the check reads the log.
    c.eval("console.log('token check', location.href)")
        .map_err(anyhow::Error::msg)?;
    let token = r
        .web
        .url()
        .split("t=")
        .nth(1)
        .expect("the URL holds a token")
        .to_string();
    // Before the page's 100 events roll past its socket's first records.
    let events = c.events();
    assert!(
        events.contains("ws new /ws")
            && events.contains("ws open")
            && events.contains("console.log token check"),
        "{events}"
    );
    assert!(!events.contains(&token), "the page's events hold the token");
    assert_eq!(c.errors(), json!([]));
    c.type_text("echo client-smoke");
    c.press(ENTER);
    c.until(
        &mut r,
        "the echo in the shell",
        &format!("{SHELL_LINES}.some(l => l.trim() === 'client-smoke')"),
    );
    let _dir = open_five(&mut r)?;
    let text = c.until(
        &mut r,
        "the file's rows",
        "document.querySelector('#p1 .rows')?.textContent.includes('line 5') && document.querySelector('#p1 .rows').textContent",
    );
    for n in 1..=5 {
        assert!(text.to_string().contains(&format!("line {n}")), "{text}");
    }
    assert_eq!(c.errors(), json!([]));
    // CI keeps Chrome's log, so the log holds no line with the page's URL and its token.
    let mut logs = 0;
    for entry in std::fs::read_dir(common::log_dir())? {
        let path = entry?.path();
        if path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("chrome-"))
        {
            logs += 1;
            let log = String::from_utf8_lossy(&std::fs::read(&path)?).into_owned();
            assert!(!log.contains(&token), "{} holds the token", path.display());
        }
    }
    assert!(
        logs > 0,
        "Chrome wrote no log in {}",
        common::log_dir().display()
    );
    Ok(())
}

/// Laura keeps each connection of a page load open, so Chrome loads the page's files on a few
/// connections: on Windows each closed connection holds a port in `TIME_WAIT` for 2 minutes, and a
/// host with no free port fails a file of the page with `ERR_NO_BUFFER_SPACE` (#296). The test
/// reads Laura's `Connection` header, not Chrome's count: a fresh Chrome drops its connections
/// once when it sets up its certificate verifier ("Socket generation out of date"), and then
/// opens new ones.
#[test]
fn laura_keeps_the_page_s_connections_open() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let net = c.network();
    assert!(
        net["connections"]
            .as_object()
            .is_some_and(|c| !c.is_empty())
            && net["closed"] == json!([]),
        "{net}"
    );
    Ok(())
}

/// A failed test prints what went wrong on the page's network, as Chrome reports it (#317): the
/// last failure of #296 stopped at the load of `main.js`, which the page can't explain.
#[test]
fn a_failed_request_shows_chromes_error() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    // Chrome holds `/held` until the test continues it, which it never does: the request stays
    // unfinished.
    c.call(
        "Fetch.enable",
        json!({"patterns": [{"urlPattern": "*/held"}]}),
    );
    c.eval("(fetch('/held'), fetch('/missing'), 0)")
        .expect("the fetches");
    let has = |net: &Value, key: &str, f: &dyn Fn(&Value) -> bool| {
        net[key].as_array().is_some_and(|a| a.iter().any(f))
    };
    let missing = |v: &Value| v.as_str().is_some_and(|u| u.ends_with("/missing"));
    let held = |v: &Value| v.as_str().is_some_and(|u| u.ends_with("/held"));
    // Each wait is for Chrome's event, not the eval's reply: the two come from two sources.
    let t0 = std::time::Instant::now();
    loop {
        let net = c.network();
        if has(&net, "unfinished", &held) {
            break;
        }
        assert!(
            t0.elapsed() < common::DEADLINE,
            "no unfinished request: {net}"
        );
    }
    // The web app's CSP blocks the image: Chrome gives no `errorText` for it, only the reason.
    c.eval(
        "(new Image().src = 'http://127.0.0.1:9/x.png', \
         new WebSocket('ws://' + location.host + '/missing'), 0)",
    )
    .expect("the image and the socket");
    let t0 = std::time::Instant::now();
    loop {
        r.pump();
        let net = c.network();
        let blocked = json!({"failed": "http://127.0.0.1:9/x.png", "error": "", "why": "csp"});
        let found = [
            has(&net, "problems", &|p| *p == blocked),
            has(&net, "problems", &|p| {
                p["status"] == 404 && missing(&p["url"])
            }),
            has(&net, "problems", &|p| {
                missing(&p["ws"]) && p["error"].as_str().is_some_and(|e| e.contains("404"))
            }),
            has(&net, "problems", &|p| {
                p["log"] == "error" && p["source"] == "security"
            }),
            has(&net, "unfinished", &held),
            !has(&net, "unfinished", &missing),
        ];
        if found.iter().all(|&f| f) {
            return Ok(());
        }
        assert!(
            t0.elapsed() < common::DEADLINE,
            "not each problem: {found:?} in {net}"
        );
    }
}

/// `c.txt` committed as `keep`, `old`, `last`, `gone`, then changed on disk to `keep`, `new`, `last`,
/// open in pane 1.
fn changed_open(r: &mut Rig) -> Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    let path = committed(dir.path(), "c.txt", "keep\nold\nlast\ngone\n")?;
    std::fs::write(&path, "keep\nnew\nlast\n")?;
    assert_eq!(r.drive(&["open", &path.to_string_lossy()]), "1");
    Ok(dir)
}

/// `name` in a new git repository in `dir`, committed as `before`.
fn committed(dir: &std::path::Path, name: &str, before: &str) -> Result<std::path::PathBuf> {
    let path = dir.join(name);
    std::fs::write(&path, before)?;
    for args in [
        &["init", "-q"][..],
        &["add", name],
        &["commit", "-q", "-m", "init"],
    ] {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.email=t@t",
                "-c",
                "user.name=t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()?;
        assert!(out.status.success(), "git {args:?} failed");
    }
    Ok(path)
}

/// Pane 1 holds a file, and the pane selector focused pane 1.
fn file_focused(r: &mut Rig, c: &Client) -> Result<tempfile::TempDir> {
    let dir = open_five(r)?;
    c.until(
        r,
        "the file's rows",
        "document.querySelector('#p1 .rows > [data-row]')",
    );
    c.focus(r, 1);
    Ok(dir)
}

/// The user points at line `line` of pane 1, so `c` comments on that line.
#[track_caller]
fn point_at_line(r: &mut Rig, c: &Client, line: usize) -> (f64, f64) {
    let js = format!(
        "(b => [b.x + b.width / 2, b.y + b.height / 2])(document.querySelector('#p1 .rows > [data-line=\"{line}\"]').getBoundingClientRect())"
    );
    let at = c.eval(&js).unwrap();
    let at = (at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    c.hover(at.0, at.1);
    c.until(
        r,
        "the line under the pointer",
        &format!("[...document.querySelectorAll('#p1 .rows [data-line]:hover')].at(-1)?.dataset.line === '{line}'"),
    );
    at
}

#[test]
fn f12_from_a_file_pane_gives_the_shell_the_keystrokes() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    c.press(F12);
    // `press` and `type_text` don't pump Laura: the shell takes the keystrokes before the reply.
    c.type_text("echo early");
    c.press(ENTER);
    c.until(
        &mut r,
        "the shell's focus and the echo",
        &format!(
            "document.activeElement?.closest('#p0 .xterm') != null \
             && {SHELL_LINES}.some(l => l.trim() === 'early')"
        ),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// On unix, the shell rings the terminal bell, and the workspace waits. Elsewhere the shell can't
/// ring it, and the tests check the wait only on unix, as `tests/web/shell.rs` does.
fn ring(r: &mut Rig, c: &Client) -> Result<()> {
    if cfg!(unix) {
        r.tab.pty.write(b"printf '\\007'\r")?;
        c.until(r, "the wait", "layout.waiting");
    }
    Ok(())
}

/// #230: with a file pane focused and the shell waiting, `route` moves the focus to the shell.
/// Laura's focus moves to the shell, and the wait ends.
fn into_the_shell(
    r: &mut Rig,
    c: &Client,
    route: impl FnOnce(&mut Rig),
) -> Result<tempfile::TempDir> {
    let dir = file_focused(r, c)?;
    ring(r, c)?;
    route(r);
    c.until(
        r,
        "the shell's focus, with no wait",
        "layout.focus === 0 && !layout.waiting",
    );
    assert_eq!(r.tab.focus, 0, "Laura's focus");
    assert!(!r.tab.waiting(), "the wait");
    assert_eq!(c.errors(), json!([]));
    Ok(dir)
}

#[test]
fn f12_from_a_file_pane_focuses_the_shell() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = into_the_shell(&mut r, &c, |_| c.press(F12))?;
    Ok(())
}

#[test]
fn a_second_f12_focuses_the_file_pane_again() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = into_the_shell(&mut r, &c, |_| c.press(F12))?;
    c.press(F12);
    // `press` doesn't pump Laura, so the reply hasn't come yet.
    assert_eq!(
        c.eval("document.activeElement?.closest('#p0') == null"),
        Ok(json!(true)),
        "the shell has the keystrokes before Laura's reply"
    );
    c.until(&mut r, "the file pane's focus", "layout.focus === 1");
    assert_eq!(r.tab.focus, 1, "Laura's focus");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #230: the user moves the focus to pane 2 and back to the shell under the lock, so the unlock
/// leaves the focus on the shell. The agent's moves come in a frame, as a click's do.
#[test]
fn the_unlock_keeps_the_shell_after_a_focus_move() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let dir = file_focused(&mut r, &c)?;
    let other = dir.path().join("b.rs");
    std::fs::write(&other, "fn b() {}\n")?;
    r.drive(&["open", "--no-focus", &other.to_string_lossy()]);
    c.until(
        &mut r,
        "pane 2",
        "layout.focus === 1 && layout.panes.length === 3",
    );
    c.press(F12);
    c.until(
        &mut r,
        "the lock, with the shell's focus",
        "layout.modes.includes('locked') && layout.focus === 0",
    );
    r.drive(&["focus", "2"]);
    c.until(&mut r, "pane 2's focus", "layout.focus === 2");
    r.drive(&["focus", "0"]);
    c.until(&mut r, "the shell's focus", "layout.focus === 0");
    c.press(F12);
    c.until(&mut r, "the unlock", "!layout.modes.includes('locked')");
    assert_eq!(r.tab.focus, 0, "the unlock gave pane 1 its focus back");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #455: `Ctrl+`` collapses the shell, and the focus stays on the file pane; the next `Ctrl+``
/// opens the shell with the focus on it.
#[test]
fn ctrl_backquote_collapses_and_opens_the_shell() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = into_the_shell(&mut r, &c, |r| {
        c.press(CTRL_BACKQUOTE);
        c.until(
            r,
            "the collapsed shell",
            &format!(
                "{COLLAPSED} && layout.focus === 1 && !acts.length \
                 && !document.getElementById('p0').checkVisibility({{visibilityProperty: true}})"
            ),
        );
        c.press(CTRL_BACKQUOTE);
    })?;
    c.until(
        &mut r,
        "the open shell",
        &format!(
            "!{COLLAPSED} && document.getElementById('p0').checkVisibility({{visibilityProperty: true}})"
        ),
    );
    Ok(())
}

/// #455: the collapse button in the shell's pane header collapses the shell, and the bubble,
/// `Esc` in a pane and `Ctrl+P 0` open it, each with the focus on the shell, also while the
/// collapsed shell has the focus.
#[test]
fn the_collapse_button_collapses_the_shell_and_each_way_back_opens_it() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    let collapse = |r: &mut Rig, what: &str| {
        c.eval("document.querySelector('#p0 [data-act=collapse]').click()")
            .unwrap();
        c.until(
            r,
            what,
            &format!("{COLLAPSED} && layout.focus === 1 && !acts.length"),
        );
    };
    let open = &format!("!{COLLAPSED} && layout.focus === 0 && !acts.length");
    collapse(&mut r, "collapsed by the button");
    let (x, y) = center(&c, "#bubble");
    c.click(x, y);
    c.until(&mut r, "opened by the bubble", open);
    collapse(&mut r, "collapsed again");
    c.press(ESCAPE);
    c.until(&mut r, "opened by Esc", open);
    collapse(&mut r, "collapsed once more");
    c.focus(&mut r, 0);
    c.until(&mut r, "opened by Ctrl+P 0", open);
    r.drive(&["close", "--all"]);
    c.press(CTRL_BACKQUOTE);
    c.until(
        &mut r,
        "collapsed with the focus",
        &format!("{COLLAPSED} && layout.focus === 0 && !acts.length"),
    );
    c.focus(&mut r, 0);
    c.until(&mut r, "opened by Ctrl+P 0 from the collapsed shell", open);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The element at the search field's center is inside the spotlight: a click there reaches the field.
const ON_FIELD: &str = "(b => !!document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2)?.closest('#spot'))\
    (document.querySelector('#spot .find').getBoundingClientRect())";

/// The first element that `sel` finds shows, inside the window.
fn inside(sel: &str) -> String {
    format!(
        "(b => b.width > 0 && b.left >= 0 && b.top >= 0 && b.right <= document.body.clientWidth \
         && b.bottom <= document.body.clientHeight)(document.querySelector({sel:?}).getBoundingClientRect())"
    )
}

/// The center of the first element that `sel` finds, as the pointer clicks it.
#[track_caller]
fn center(c: &Client, sel: &str) -> (f64, f64) {
    let js = format!(
        "(b => [b.x + b.width / 2, b.y + b.height / 2])(document.querySelector({sel:?}).getBoundingClientRect())"
    );
    let at = c.eval(&js).unwrap();
    (at[0].as_f64().unwrap(), at[1].as_f64().unwrap())
}

/// #456: the spotlight sits 6px below the grid's last row and above the hint line, which sits at
/// the body's bottom edge, at each window size, with the shell open and collapsed. In a narrow
/// window, the spotlight, the last tile's tile menu, the pane selector and the help stay inside
/// the window.
#[test]
fn the_spotlight_sits_6px_below_the_last_row() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    // Four tiles, with the doc tile of 2 last, so its menu opens at the spotlight's right end.
    for (name, body) in [
        ("c.rs", "fn c() {}\n"),
        ("d.log", "d\n"),
        ("e.html", "<p>e</p>\n"),
        ("a.md", "# A\n"),
        ("b.md", "# B\n"),
    ] {
        let p = dir.path().join(name);
        std::fs::write(&p, body)?;
        r.drive(&["open", &p.to_string_lossy()]);
    }
    c.until(
        &mut r,
        "four tiles, the doc tile last",
        "document.querySelectorAll('#tiles .tile').length === 4 \
         && document.querySelector('#tiles > :last-child').dataset.type === 'doc'",
    );
    let placed = "(() => {
        const at = id => document.getElementById(id).getBoundingClientRect();
        const g = at('grid'), s = at('spot'), h = at('status');
        const collapsed = layout.panes.find(p => p.id === 0).collapsed;
        return Math.abs(s.top - g.bottom - 6) < 0.5 && s.bottom <= h.top
            && Math.abs(h.bottom - document.body.clientHeight) < 0.5 && !acts.length
            && s.left >= 0 && s.right <= document.body.clientWidth
            && (!collapsed || document.querySelector('#bubble .tx').getBoundingClientRect().width > 0);
    })()";
    for collapsed in [false, true] {
        if collapsed {
            c.press(CTRL_BACKQUOTE);
            c.until(&mut r, "the collapsed shell", COLLAPSED);
        }
        for (w, h) in [(900, 600), (1280, 800), (1517, 911), (600, 700), (400, 700)] {
            c.resize(w, h);
            let at = format!("at {w}x{h}, collapsed: {collapsed}");
            c.until(&mut r, &format!("the spotlight {at}"), placed);
            if !collapsed {
                continue;
            }
            let tile = center(&c, "[data-type=doc] .tile");
            c.click(tile.0, tile.1);
            c.until(
                &mut r,
                &format!("the doc tile's menu {at}"),
                &format!(
                    "document.querySelector('.tw.open') && {}",
                    inside("[data-type=doc] .tmenu")
                ),
            );
            let grid = center(&c, "#grid");
            c.click(grid.0, grid.1);
            c.until(
                &mut r,
                &format!("the closed menu {at}"),
                "!document.querySelector('.tw.open') && !acts.length",
            );
            c.press(CTRL_P);
            c.until(
                &mut r,
                &format!("the pane selector {at}"),
                &format!(
                    "!document.getElementById('popup').hidden && {}",
                    inside("#popup")
                ),
            );
            c.press(CTRL_H);
            c.until(
                &mut r,
                &format!("the help {at}"),
                &format!(
                    "!document.getElementById('help').hidden && {}",
                    inside("#help")
                ),
            );
            c.press(ESCAPE);
            c.until(
                &mut r,
                &format!("the closed help {at}"),
                "document.getElementById('veil').hidden && !acts.length",
            );
        }
    }
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #456: in a window 300px tall, the tile menu of 8 markdown files stays inside the window and
/// scrolls. The pointer goes up from the tile to the menu with the menu open, and a click on a row
/// focuses its pane.
#[test]
fn a_long_tile_menu_scrolls_inside_a_short_window() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    for n in 1..=8 {
        let p = dir.path().join(format!("{n}.md"));
        std::fs::write(&p, format!("# {n}\n"))?;
        r.drive(&["open", &p.to_string_lossy()]);
    }
    c.resize(900, 300);
    c.until(
        &mut r,
        "a doc tile of 8",
        "document.querySelector('[data-type=doc] .n')?.textContent === '8'",
    );
    assert_ne!(r.tab.focus, 1, "the focus before the click on a row");
    let tile = center(&c, "[data-type=doc] .tile");
    c.click(tile.0, tile.1);
    c.until(
        &mut r,
        "the doc tile's menu inside the window, with a scroll bar",
        &format!(
            "(m => document.querySelector('.tw.open') && m.scrollHeight > m.clientHeight)\
             (document.querySelector('[data-type=doc] .tmenu')) && {}",
            inside("[data-type=doc] .tmenu")
        ),
    );
    c.click(tile.0, tile.1);
    c.until(
        &mut r,
        "the closed menu",
        "!document.querySelector('.tw.open')",
    );
    let top = c
        .eval("document.getElementById('spot').getBoundingClientRect().top")
        .unwrap()
        .as_f64()
        .unwrap();
    c.hover(tile.0, top - 3.0);
    c.until(
        &mut r,
        "the menu over the pointer's way up",
        "getComputedStyle(document.querySelector('[data-type=doc] .tmenu')).display === 'block'",
    );
    let row = center(&c, "[data-type=doc] .tmi[data-id='1']");
    c.hover(row.0, row.1);
    c.click(row.0, row.1);
    c.until(
        &mut r,
        "pane 1 focused from the menu",
        "layout.focus === 1 && !acts.length",
    );
    assert_eq!(r.tab.focus, 1, "Laura's focus");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #456: two markdown files and a code file show a doc tile with its count 2 and a code tile. A
/// click on the doc tile shows its tile menu, a menu row focuses its pane, a click on the code tile
/// focuses its pane and closes the open tile menu, and the focused pane's tile shows its mark.
#[test]
fn two_markdown_files_and_a_code_file_show_two_tiles() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    for (name, body) in [
        ("a.md", "# A\n"),
        ("b.md", "# B\n"),
        ("c.rs", "fn c() {}\n"),
    ] {
        let p = dir.path().join(name);
        std::fs::write(&p, body)?;
        r.drive(&["open", &p.to_string_lossy()]);
    }
    let tiles = "[...document.querySelectorAll('#tiles .tile')].map(t => [t.classList[1], t.querySelector('.n')?.textContent ?? null])";
    c.until(
        &mut r,
        "a doc tile of 2 and a code tile",
        &format!("JSON.stringify({tiles}) === JSON.stringify([['doc', '2'], ['code', null]])"),
    );
    let at = center(&c, "[data-type=doc] .tile");
    c.click(at.0, at.1);
    c.until(
        &mut r,
        "the doc tile's menu",
        "getComputedStyle(document.querySelector('[data-type=doc] .tmenu')).display === 'block' \
         && document.querySelectorAll('[data-type=doc] .tmi').length === 2",
    );
    let row = center(&c, "[data-type=doc] .tmi[data-id='1']");
    c.click(row.0, row.1);
    c.until(
        &mut r,
        "pane 1 focused from the menu",
        "layout.focus === 1 && !acts.length && document.querySelector('[data-type=doc] .tile').matches('.on') \
         && !document.querySelector('#tiles [data-id=\"3\"]').matches('.on') && !document.querySelector('.tw.open')",
    );
    assert_eq!(r.tab.focus, 1, "Laura's focus");
    c.click(at.0, at.1);
    c.until(
        &mut r,
        "the doc tile's menu again",
        "!!document.querySelector('.tw.open')",
    );
    let code = center(&c, "#tiles [data-id='3']");
    c.click(code.0, code.1);
    c.until(
        &mut r,
        "pane 3 focused from its tile, with the menu closed",
        "layout.focus === 3 && !acts.length && document.querySelector('#tiles [data-id=\"3\"]').matches('.on') \
         && !document.querySelector('.tw.open')",
    );
    assert_eq!(r.tab.focus, 3, "Laura's focus");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #456: a click on the search field and `Ctrl+P` put the focus in the field. A query lists the
/// matching rows above the spotlight, centered over the workspace, with the shell open and
/// collapsed. `Enter` focuses the pane, and `Esc` closes the list and empties the field.
#[test]
fn the_search_field_lists_the_matches_above_the_spotlight() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    assert_eq!(
        c.eval(
            "[!document.getElementById('findbtn'), document.querySelector('#top .find') === null]"
        ),
        Ok(json!([true, true]))
    );
    let listed = "(() => {
        const at = id => document.getElementById(id).getBoundingClientRect();
        const p = at('popup'), s = at('spot'), g = at('grid');
        return !document.getElementById('popup').hidden && document.activeElement?.id === 'pq'
            && p.bottom <= s.top && Math.abs((p.left + p.right) / 2 - (g.left + g.right) / 2) < 1
            && document.querySelector('#prows .prow.on')?.dataset.id === '1';
    })()";
    for collapsed in [false, true] {
        if collapsed {
            c.press(CTRL_BACKQUOTE);
            c.until(&mut r, "the collapsed shell", COLLAPSED);
        }
        let field = center(&c, "#spot .find");
        c.click(field.0, field.1);
        c.until(
            &mut r,
            "the field's focus from a click",
            "document.activeElement?.id === 'pq' && !document.getElementById('popup').hidden",
        );
        c.type_text("five");
        c.until(&mut r, "the rows above the spotlight", listed);
        // The spotlight stays over the list's clear veil, so the field keeps its clicks.
        assert_eq!(c.eval(ON_FIELD), Ok(json!(true)));
        c.press(ESCAPE);
        c.until(
            &mut r,
            "the closed list",
            "document.getElementById('popup').hidden && document.getElementById('pq').value === '' \
             && document.activeElement?.id !== 'pq' && !acts.length",
        );
    }
    c.press(CTRL_P);
    c.until(
        &mut r,
        "the field's focus from Ctrl+P",
        "document.activeElement?.id === 'pq' && !document.getElementById('popup').hidden",
    );
    c.type_text("five");
    c.until(&mut r, "the rows from Ctrl+P", listed);
    c.press(ENTER);
    c.until(
        &mut r,
        "pane 1 focused",
        "document.getElementById('popup').hidden && layout.focus === 1 && !acts.length \
         && document.getElementById('pq').value === ''",
    );
    assert_eq!(r.tab.focus, 1, "Laura's focus");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A `>` quote in a markdown file pane ends with its text, with no empty band under it (#454).
#[test]
fn a_quote_ends_with_its_text() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    r.drive(&["ready", "--agent", "claude"]);
    let dir = tempfile::tempdir()?;
    let q = dir.path().join("q.md");
    std::fs::write(&q, "# Q\n\n> A quote.\n")?;
    r.drive(&["open", "--no-focus", &q.to_string_lossy()]);
    let sel = "#p1 .md blockquote";
    c.until(
        &mut r,
        "the quote in view",
        &format!("!acts.length && !!document.querySelector({sel:?})?.checkVisibility()"),
    );
    assert_eq!(c.eval(&format!("{QUOTE_BANDS}({sel:?})")), Ok(json!([0])));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The diff view shows each thread's card below its line's own row: below `keep`, and below `+new`,
/// not below the `-old` row before it, which carries the same line. The last line's card follows the
/// deleted end of the file, `-gone`.
#[test]
fn the_diff_view_shows_each_thread_below_its_line() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = changed_open(&mut r)?;
    r.drive(&["ready"]);
    r.drive(&["comment", "1", "first", "--pane", "1"]);
    r.drive(&["comment", "2", "second", "--pane", "1"]);
    r.drive(&["comment", "3", "third", "--pane", "1"]);
    r.drive(&["diff", "--pane", "1"]);
    // The row before the thread's card, as `data-line` and its text.
    const ABOVE: &str = "(n => { const r = document.querySelector(`#p1 .card[data-th=\"${n}\"]`)\
        ?.closest('.inl')?.previousElementSibling; \
        return r ? [r.dataset.line, r.textContent.slice(r.querySelector('.g').textContent.length).trimEnd()] : null; })";
    let above = c.until(
        &mut r,
        "the three cards in the diff view",
        &format!(
            "[...document.querySelectorAll('#p1 .row[data-change=\"removed\"]')].some(r => r.textContent.includes('-gone')) \
             && (a => a.every(Boolean) && a)([{ABOVE}(1), {ABOVE}(2), {ABOVE}(3)])"
        ),
    );
    assert_eq!(
        above,
        json!([["1", " keep"], ["2", "+new"], ["3", "-gone"]])
    );
    assert_eq!(
        c.eval("document.querySelectorAll('#p1 .card .reply').length"),
        Ok(json!(0)),
        "a diff view card offers no Reply, Edit or Delete"
    );
    // The Laura server's Sessions rules share `style.css` and keep to their own `.av`.
    assert_eq!(
        c.eval("document.querySelector('#p1 .card .av').getBoundingClientRect().width"),
        Ok(json!(20))
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #327: a markdown pane's text starts past a margin that grows with the pane, and a line's length
/// has a cap. Past the cap, the text has equal space on both sides. The thread's card and each
/// removed-lines row start and end with the text, the highlight still covers the gutter and the
/// text, and the outline of the thread's line starts with the text.
#[test]
fn a_markdown_panes_margin_grows_with_the_pane() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    let words = "A paragraph long enough to wrap in a wide pane. ".repeat(12);
    // Removed since the commit: a paragraph above line 5's block, and one at the end of the file.
    let a = committed(
        dir.path(),
        "a.md",
        &format!("# A\n\n{words}\n\ngone\n\n{words}\n\ngone\n"),
    )?;
    std::fs::write(&a, format!("# A\n\n{words}\n\n{words}\n"))?;
    assert_eq!(r.drive(&["open", &a.to_string_lossy()]), "1");
    // The pane takes the whole width, past the text column's cap.
    collapse(&mut r, 1);
    r.drive(&["ready"]);
    r.drive(&["comment", "3", "a thread", "--pane", "1"]);
    r.drive(&["highlight", "5", "--pane", "1"]);
    c.eval("act({ act: 'set_cursor', pane: 1, line: 3 })")
        .map_err(anyhow::Error::msg)?;
    // The text's left edge past the gutter, and the card's, the bands' and the removed-lines rows'
    // edges against the text's.
    let measure = "(() => { \
        const blk = document.querySelector('#p1 .blk[data-line=\"3\"]'), md = blk.querySelector('.md'); \
        const s = getComputedStyle(md), m = md.getBoundingClientRect(); \
        const g = blk.querySelector('.g').getBoundingClientRect(); \
        const left = m.left + parseFloat(s.paddingLeft), right = m.right - parseFloat(s.paddingRight); \
        const card = document.querySelector('#p1 .inl .card').getBoundingClientRect(); \
        const covers = sel => (b => b.left <= g.left + 1 && b.right >= right - 1) \
            (document.querySelector(`#p1 .blk${sel}`).getBoundingClientRect()); \
        return { gap: left - g.right, rest: blk.getBoundingClientRect().right - right, width: right - left, \
            card: Math.abs(card.left - left) <= 1 && Math.abs(card.right - right) <= 1, \
            cur: (b => Math.abs(b.left - left) <= 1 && b.right <= right + 1) \
                (document.querySelector('#p1 .rows > .marks .mk.cur').getBoundingClientRect()), \
            hl: covers('.hl'), \
            gaps: [...document.querySelectorAll('#p1 .row.gap > span:last-child')] \
                .map(e => e.getBoundingClientRect()) \
                .map(b => Math.abs(b.left - left) <= 1 && b.right <= right + 1) }; })()";
    let at_size = |r: &mut Rig, what: &str| {
        c.until(
            r,
            what,
            "(p => p?.x + p?.w === +document.documentElement.style.getPropertyValue('--cols') \
               && !acts.length && document.querySelector('#p1 .inl .card') \
               && document.querySelector('#p1 .rows > .marks .mk.cur') && document.querySelector('#p1 .blk.hl') \
             )(layout.panes.find(p => p.id === 1))",
        );
        c.eval(measure).expect("the text column's measures")
    };
    c.resize(1600, 900);
    let wide = at_size(
        &mut r,
        "the card, the outline and the highlight, at 1600 px",
    );
    c.resize(600, 900);
    let narrow = at_size(&mut r, "the card, the outline and the highlight, at 600 px");
    let num = |v: &Value, k: &str| v[k].as_f64().unwrap_or(f64::NAN);
    assert!(
        num(&wide, "gap") > num(&narrow, "gap") + 4.0,
        "the margin grows: {wide} {narrow}"
    );
    assert!(num(&wide, "width") <= 830.5, "a line has a cap: {wide}");
    assert!(
        (num(&wide, "gap") - num(&wide, "rest")).abs() <= 1.0,
        "past the cap, equal space on both sides: {wide}"
    );
    for m in [&wide, &narrow] {
        assert_eq!(
            (&m["card"], &m["cur"], &m["hl"], &m["gaps"]),
            (
                &json!(true),
                &json!(true),
                &json!(true),
                &json!([true, true])
            ),
            "the card, the outline and the removed-lines rows start with the text, the band covers it: {m}"
        );
    }
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// `Enter` under the help closes the help.
#[test]
fn enter_under_the_help_closes_the_help() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.until(&mut r, "the shell", "layout.focus === 0 && !acts.length");
    c.press(CTRL_H);
    c.until(
        &mut r,
        "the help",
        "layout.modes.includes('help') && !acts.length",
    );
    c.press(ENTER);
    c.until(
        &mut r,
        "no help",
        "!layout.modes.includes('help') && !acts.length",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

#[test]
fn esc_from_a_file_pane_focuses_the_shell() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = into_the_shell(&mut r, &c, |_| c.press(ESCAPE))?;
    Ok(())
}

#[test]
fn the_pane_selector_focuses_the_shell() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = into_the_shell(&mut r, &c, |r| c.focus(r, 0))?;
    Ok(())
}

/// In a file pane, the comment-mode button turns comment mode on, and a click on a line opens the
/// comment's box on that line, in a text file and in rendered markdown.
#[test]
fn a_click_in_comment_mode_opens_the_comment_box_on_its_line() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    for name in ["a.txt", "a.md"] {
        eprintln!("{name}");
        let mut r = bare()?;
        r.tab.agent = true;
        let c = Client::open(&mut r, &path);
        let dir = tempfile::tempdir()?;
        let file = dir.path().join(name);
        std::fs::write(&file, "one\n\ntwo\n\nthree\n")?;
        assert_eq!(r.drive(&["open", &file.to_string_lossy()]), "1");
        c.until(
            &mut r,
            "the file's rows",
            "document.querySelector('#p1 .rows > [data-row]')",
        );
        c.eval("document.querySelector('#p1 .tool[data-act=cm]').click()")
            .map_err(anyhow::Error::msg)?;
        let at = c.until(
            &mut r,
            "comment mode, with its hint for lines",
            "document.getElementById('p1').classList.contains('comment-mode') \
             && document.querySelector('#p1 .cmhint .ln').checkVisibility() \
             && (b => [b.x + b.width / 2, b.y + b.height / 2])(document.querySelector('#p1 .rows > [data-line=\"3\"]').getBoundingClientRect())",
        );
        let (x, y) = (at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
        let cursor = format!("getComputedStyle(document.elementFromPoint({x}, {y})).cursor");
        assert_eq!(
            c.eval(&cursor),
            Ok(json!("crosshair")),
            "the pointer over the line"
        );
        c.click(x, y);
        c.until(
            &mut r,
            "the comment's box on the clicked line, with no selection",
            "!acts.length && layout.draft?.line === 3 \
             && document.activeElement?.matches('.draft textarea') \
             && getSelection().isCollapsed",
        );
        assert_eq!(c.errors(), json!([]));
    }
    Ok(())
}

/// #245: Laura ends the draft when the socket drops. The web app begins the draft again on the
/// new socket and keeps the text in the comment's box.
#[test]
fn a_reconnect_begins_the_draft_again() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    point_at_line(&mut r, &c, 1);
    c.press(C);
    c.until(
        &mut r,
        "the comment's box",
        "document.activeElement?.matches('.draft textarea')",
    );
    c.type_text("Kept text");
    c.eval("globalThis.old = ws; ws.close()")
        .map_err(anyhow::Error::msg)?;
    c.until(
        &mut r,
        "the draft on the new socket",
        "ws !== globalThis.old && ws.readyState === 1 && layout.modes.includes('draft') \
         && document.querySelector('.draft textarea')?.value === 'Kept text'",
    );
    // The client shows `draft` in its copy of the modes before Laura begins the draft.
    let t0 = std::time::Instant::now();
    while !r.tab.held() {
        assert!(t0.elapsed().as_secs() < 10, "Laura begins the draft again");
        r.pump();
    }
    c.press(ENTER);
    c.until(
        &mut r,
        "the saved comment",
        "!document.querySelector('.draft textarea')",
    );
    let threads = &r.tab.panels[&1].threads;
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].root.body, "Kept text");
    Ok(())
}

/// #245: after a reconnect, a draft that Laura can't begin again closes, and Laura's notice says why.
#[test]
fn a_failed_reconnect_closes_the_draft() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    point_at_line(&mut r, &c, 1);
    c.press(C);
    c.until(
        &mut r,
        "the comment's box",
        "document.activeElement?.matches('.draft textarea')",
    );
    c.type_text("Lost text");
    c.eval("globalThis.old = ws; ws.close()")
        .map_err(anyhow::Error::msg)?;
    // `begin_comment` on the new socket fails with `NEEDS_READY`.
    r.tab.agent = false;
    c.until(
        &mut r,
        "the box closes on the new socket",
        "ws !== globalThis.old && ws.readyState === 1 && !layout.modes.includes('draft') \
         && !document.querySelector('.draft textarea')",
    );
    assert!(!r.tab.held());
    Ok(())
}

#[test]
fn c_then_shift_s_submits_an_inline_review() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    point_at_line(&mut r, &c, 1);
    c.press(C);
    c.until(
        &mut r,
        "the comment's box",
        "document.activeElement?.matches('.draft textarea')",
    );
    // #216: the comment's box shows no note about the agent's commands.
    assert_eq!(
        c.eval("!!document.querySelector('.draft .holdnote')"),
        Ok(json!(false))
    );
    c.type_text("Check this line");
    c.press(ENTER);
    c.until(
        &mut r,
        "the saved comment",
        "!document.querySelector('.draft textarea')",
    );
    assert_eq!(r.tab.panels[&1].thread_count(), 1);
    c.press(SHIFT_S);
    c.until(
        &mut r,
        "the review body's box",
        "document.activeElement?.matches('.pop.review textarea')",
    );
    // #216: the review body's box is its text box and buttons, with no header or paragraph.
    assert_eq!(
        c.eval("[...document.querySelectorAll('.pop.review .holdnote, .pop.review .ph, .pop.review p')].length"),
        Ok(json!(0))
    );
    assert_eq!(
        c.eval("document.querySelector('.pop.review textarea').placeholder"),
        Ok(json!("Review body (optional)"))
    );
    c.type_text("Looks good");
    c.press(ENTER);
    c.until(
        &mut r,
        "the inline review in the shell",
        &format!("{SHELL_LINES}.some(l => l.includes('[laura review · pane #1'))"),
    );
    assert_eq!(r.tab.panels[&1].thread_count(), 0);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// `Ctrl+Enter` in the comment box submits the comment's thread at once, with no `Shift+S`.
#[test]
fn ctrl_enter_submits_the_comment_at_once() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = Rig::cat("cat")?;
    r.tab.agent = true;
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    point_at_line(&mut r, &c, 1);
    c.press(C);
    c.until(
        &mut r,
        "the comment's box",
        "document.activeElement?.matches('.draft textarea') \
         && document.querySelector('.draft .fhint')?.textContent === 'Ctrl+Enter submit now'",
    );
    c.type_text("Fix this now");
    c.press(CTRL_ENTER);
    c.until(
        &mut r,
        "the one-thread inline review in the shell",
        &format!(
            "!document.querySelector('.draft textarea') \
             && {SHELL_LINES}.some(l => l.includes('[user] Fix this now'))"
        ),
    );
    assert_eq!(r.tab.panels[&1].thread_count(), 0);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The box `root` (the comment box `.draft`, or the review body `.pop.review`) shows `verb`, with its
/// `Ctrl+Enter` hint and its buttons inside the card, and the hint clear of the buttons. On
/// `one_row`, the hint and the buttons share one row, with a bar in the middle between them;
/// otherwise the hint sits under the buttons, with no bar.
#[track_caller]
fn box_row_fits(c: &Client, r: &mut Rig, root: &str, verb: &str, one_row: bool) {
    c.until(
        r,
        &format!("the {verb} box"),
        &format!(
            "document.activeElement?.matches('{root} textarea') \
             && document.querySelector('{root} .btn.pri')?.textContent.startsWith('{verb}')"
        ),
    );
    let fit = c.eval(&format!(
        "(() => {{ const d = document.querySelector('{root}'), \
           card = d.closest('.card, .pop').getBoundingClientRect(), \
           h = d.querySelector('.fhint').getBoundingClientRect(), \
           sep = d.querySelector('.fa .sep'), p = sep.getBoundingClientRect(), \
           clear = b => h.right <= b.left || b.right <= h.left || h.bottom <= b.top || b.bottom <= h.top, \
           inside = e => e.left >= card.left && e.right <= card.right, \
           btns = [...d.querySelectorAll('.fa .btn')].map(b => b.getBoundingClientRect()), \
           mid = (h.top + h.bottom) / 2, \
           row = btns.every(b => b.top <= mid && mid <= b.bottom) && sep.checkVisibility() \
             && h.right <= p.left && p.right <= btns[0].left \
             && Math.abs((p.left - h.right) - (btns[0].left - p.right)) <= 1, \
           under = btns.every(b => b.bottom <= h.top) && !sep.checkVisibility(); \
         return inside(h) && btns.every(inside) && btns.every(clear) && ({one_row} ? row : under); }})()"
    ));
    assert_eq!(
        fit,
        Ok(json!(true)),
        "the {verb} box's row fits (one row: {one_row})"
    );
}

/// The panes' layout reaches the page's `--cols`.
const AT_COLS: &str = "Math.max(...layout.panes.map(p => p.x + p.w)) \
                       === +document.documentElement.style.getPropertyValue('--cols')";

/// #352, #375: on an HTML page the comment box shows its `Ctrl+Enter` hint, a bar and its buttons on
/// one row, for a comment, a reply and an edit. In a narrow pane, the hint goes under the buttons,
/// with no bar. A thread card with no box keeps its 290 px width.
#[test]
fn the_comment_box_on_a_page_shows_its_hint_in_full() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    let page = dir.path().join("page.html");
    std::fs::write(&page, "<p>one</p>\n")?;
    assert_eq!(r.drive(&["open", &page.to_string_lossy()]), "1");
    c.until(
        &mut r,
        "the page loaded, at the page's size",
        &format!("document.getElementById('p1')?.marks && {AT_COLS}"),
    );
    c.focus(&mut r, 1);
    let c_on_the_text = |r: &mut Rig| {
        // The middle of the text: a new pane still eases up a few px.
        let at = c
            .eval("(b => [b.x + 30, b.y + 15])(document.querySelector('#p1 iframe').getBoundingClientRect())")
            .unwrap();
        c.hover(at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
        c.until(
            r,
            "the text under the pointer",
            "document.getElementById('p1').marks?.hov",
        );
        c.press(C);
    };

    c_on_the_text(&mut r);
    box_row_fits(&c, &mut r, ".draft", "Comment", true);
    assert_eq!(
        c.eval("document.querySelector('.draft .fhint').textContent"),
        Ok(json!("Ctrl+Enter submit now"))
    );
    c.press(ESCAPE);
    c.until(&mut r, "no box", "!layout.draft && !acts.length");

    // The page's least width holds one pane at about 380 px, so a second pane halves it.
    let other = dir.path().join("other.txt");
    std::fs::write(&other, "two\n")?;
    r.drive(&["open", "--no-focus", &other.to_string_lossy()]);
    c.resize(520, 800);
    c.until(
        &mut r,
        "the narrow layout",
        &format!("layout.panes.some(p => p.id === 2) && {AT_COLS}"),
    );
    c_on_the_text(&mut r);
    box_row_fits(&c, &mut r, ".draft", "Comment", false);
    c.press(ESCAPE);
    c.until(&mut r, "no box", "!layout.draft && !acts.length");
    c.resize(1280, 800);
    c.until(&mut r, "the wide layout", AT_COLS);

    r.drive(&["comment", "1", "A question", "--pane", "1"]);
    c_on_the_text(&mut r);
    box_row_fits(&c, &mut r, ".draft", "Reply", true);
    c.type_text("Mine");
    c.press(ENTER);
    c.until(&mut r, "the reply", "!layout.draft && !acts.length");

    c_on_the_text(&mut r);
    box_row_fits(&c, &mut r, ".draft", "Save", true);
    c.press(ESCAPE);
    c.until(
        &mut r,
        "the thread card, with no box",
        "!layout.draft && !acts.length && !!document.querySelector('#p1 .rows .card.on') \
         && !document.querySelector('#p1 .fa')",
    );
    assert_eq!(
        c.eval("document.querySelector('#p1 .rows').getBoundingClientRect().width <= 290"),
        Ok(json!(true)),
        "a thread card with no box keeps its width"
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #405: once a hook tells the agent's turn, the review body shows `Ctrl+Enter quiet submit`, a bar
/// and its buttons on one row, and in a narrow pane the hint goes under the buttons. Without the
/// hooks, `Ctrl+Enter` does what `Enter` does, so the review body doesn't name it, and keeps the
/// popover's 360px.
#[test]
fn the_review_body_names_ctrl_enter_left_of_its_buttons() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, &path);
    let dir = file_focused(&mut r, &c)?;
    r.drive(&["comment", "1", "A question", "--pane", "1"]);
    c.press(SHIFT_S);
    c.until(
        &mut r,
        "the review body with no Ctrl+Enter, at the page's size",
        &format!(
            "{AT_COLS} && document.activeElement?.matches('.pop.review textarea') \
             && document.querySelector('.pop.review .btn.pri').checkVisibility() \
             && !document.querySelector('.pop.review .fhint').checkVisibility() \
             && !document.querySelector('.pop.review .sep').checkVisibility() \
             && document.querySelector('.pop.review').offsetWidth === 360"
        ),
    );
    c.press(ESCAPE);
    c.until(&mut r, "no review body", "!layout.draft && !acts.length");

    let session = format!("client-review-hint-{}", std::process::id());
    r.drive(&["ready", "--session", &session, "--agent", "claude"]);
    let json = json!({"hook_event_name": "Stop", "session_id": session});
    assert!(r.hook(&json.to_string()).status.success());
    c.until(&mut r, "the turn", "layout.stay && layout.focus === 1");
    c.press(SHIFT_S);
    box_row_fits(&c, &mut r, ".pop.review", "Submit review", true);
    assert_eq!(
        c.eval("document.querySelector('.pop.review').offsetWidth"),
        Ok(json!(466))
    );
    c.press(ESCAPE);
    c.until(&mut r, "no review body", "!layout.draft && !acts.length");

    let other = dir.path().join("other.txt");
    std::fs::write(&other, "two\n")?;
    r.drive(&["open", "--no-focus", &other.to_string_lossy()]);
    c.resize(520, 800);
    c.until(
        &mut r,
        "the narrow layout",
        &format!("layout.panes.some(p => p.id === 2) && {AT_COLS}"),
    );
    c.press(SHIFT_S);
    box_row_fits(&c, &mut r, ".pop.review", "Submit review", false);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #405: **Submit review** names `Shift+S` in a wide pane's header; a narrower header drops the
/// keystroke with the word `review`, and keeps **Submit**.
#[test]
fn submit_review_names_shift_s() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    // The header's width is the whole page's, beside the collapsed shell.
    c.press(CTRL_BACKQUOTE);
    c.until(&mut r, "the collapsed shell", COLLAPSED);
    r.drive(&["comment", "1", "A question", "--pane", "1"]);
    c.until(
        &mut r,
        "Submit review Shift+S in the header",
        "(() => { const el = document.getElementById('p1'), b = el.querySelector('.head .submit'), \
             k = b.querySelector('kbd'), bb = b.getBoundingClientRect(), kb = k?.getBoundingClientRect(); \
           return el.dataset.fit === '0' && b.innerText.replace(/\\s+/g, ' ').trim() === 'Submit review Shift+S' \
             && k.checkVisibility() && bb.left <= kb.left && kb.right <= bb.right; })()",
    );
    c.resize(480, 800);
    c.until(
        &mut r,
        "Submit, with no Shift+S, in a narrower header",
        &format!(
            "{AT_COLS} && document.getElementById('p1').dataset.fit === '1' \
             && document.querySelector('#p1 .head .submit').checkVisibility() \
             && document.querySelector('#p1 .head .submit').innerText.trim() === 'Submit' \
             && !document.querySelector('#p1 .head .submit kbd').checkVisibility()"
        ),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #443: a click on a pane's name copies the path that the tooltip shows, and the tooltip reads
/// **Copied ✓** for 2 seconds, only when the clipboard write resolves. The shell's name copies
/// nothing.
#[test]
fn a_click_on_a_panes_name_copies_its_path() -> Result<()> {
    const TIP: &str = "document.querySelector('#p1 .head .name').dataset.tip";
    const PATH_TIP: &str = "layout.panes.find(p => p.id === 1).path + '\\nClick to copy'";
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    let _five = open_five(&mut r)?;
    let dir = tempfile::tempdir()?;
    let b = dir.path().join("b.txt");
    std::fs::write(&b, "b\n")?;
    assert_eq!(r.drive(&["open", &b.to_string_lossy()]), "2");
    collapse(&mut r, 2);
    let c = Client::open(&mut r, &path);
    // A layout from before the page's size (`--cols`) moves the name from under the click.
    let name_at = |r: &mut Rig, focus: u64| {
        let at = c.until(
            r,
            "pane 1's name, at the page's size",
            &format!(
                "layout.focus === {focus} && !acts.length && {AT_COLS} && (() => {{ \
                   const n = document.querySelector('#p1 .head .name'), b = n?.getBoundingClientRect(); \
                   return b?.width && n.contains(document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2)) \
                     && [b.x + b.width / 2, b.y + b.height / 2]; }})()"
            ),
        );
        (at[0].as_f64().unwrap_or(0.0), at[1].as_f64().unwrap_or(0.0))
    };
    let (x, y) = name_at(&mut r, 2);
    assert_eq!(
        c.eval(
            "[document.querySelector('#p0 .head .name').dataset.act ?? null, \
              document.querySelector('#p1 .head .name').dataset.act]"
        ),
        Ok(json!([null, "copy_path"]))
    );
    // A rejected write shows no Copied ✓, and the click leaves the focus on pane 2. The page's
    // timer runs after the rejection's handler, and after an unhandled rejection would reach
    // `c.errors()`.
    c.eval("navigator.clipboard.writeText = () => Promise.reject(new Error('denied'))")
        .map_err(anyhow::Error::msg)?;
    c.click(x, y);
    c.eval("setTimeout(() => (window.settled = true))")
        .map_err(anyhow::Error::msg)?;
    c.until(
        &mut r,
        "the click settled",
        "window.settled && !acts.length",
    );
    assert_eq!(
        c.eval(&format!("[layout.focus, {TIP} === {PATH_TIP}]")),
        Ok(json!([2, true]))
    );
    assert_eq!(c.errors(), json!([]));
    // A click on the name clears a selection, as a click on text does, so the window's `mouseup`
    // copy can't write over the path.
    let line = c
        .eval(
            "navigator.clipboard.writeText = t => { window.writes.push(t); return Promise.resolve(); }; \
             window.writes = []; \
             (row => { const w = document.createTreeWalker(row, NodeFilter.SHOW_TEXT); let t; \
               while (w.nextNode()) t = w.currentNode; \
               const g = document.createRange(); g.selectNodeContents(t); const r = g.getClientRects()[0]; \
               return [r.right - 3, r.top + r.height / 2]; }) \
             (document.querySelector('#p1 .rows > [data-row]'))",
        )
        .map_err(anyhow::Error::msg)?;
    c.triple_click(
        line[0].as_f64().unwrap_or(0.0),
        line[1].as_f64().unwrap_or(0.0),
    );
    c.until(
        &mut r,
        "a selection in pane 1",
        "!getSelection().isCollapsed && window.writes.length && !acts.length",
    );
    c.eval("window.writes = []").map_err(anyhow::Error::msg)?;
    c.click(x, y);
    // Timers of one delay run in order, so this one runs after the click's `mouseup` copy.
    c.eval("setTimeout(() => (window.settled = true))")
        .map_err(anyhow::Error::msg)?;
    c.until(
        &mut r,
        "the path copied, and Copied ✓",
        &format!("window.settled && getSelection().isCollapsed && {TIP} === 'Copied ✓'"),
    );
    assert_eq!(
        c.eval("JSON.stringify(window.writes) === JSON.stringify([layout.panes.find(p => p.id === 1).path])"),
        Ok(json!(true)),
        "{:?}",
        c.eval("window.writes")
    );
    c.until(
        &mut r,
        "the path in the tooltip again",
        &format!("{TIP} === {PATH_TIP}"),
    );
    // A drag from the rows that ends on the name is a selection, and copies the selection. The
    // pointer goes through line 1, as the user's does: a selection can't end in the header.
    let rows = c
        .eval(
            "[3, 1].flatMap(n => (b => [b.x + b.width / 2, b.y + b.height / 2]) \
               (document.querySelector(`#p1 .rows > [data-line=\"${n}\"]`).getBoundingClientRect()))",
        )
        .map_err(anyhow::Error::msg)?;
    let at = |i: usize| rows[i].as_f64().unwrap_or(0.0);
    c.eval("window.writes = []; window.settled = false")
        .map_err(anyhow::Error::msg)?;
    c.drag_hold((at(0), at(1)), (at(2), at(3)));
    c.hold_to((x, y));
    c.release((x, y));
    c.eval("setTimeout(() => (window.settled = true))")
        .map_err(anyhow::Error::msg)?;
    c.until(
        &mut r,
        "the drag's selection copied",
        "window.settled && !acts.length",
    );
    assert_eq!(
        c.eval(&format!(
            "[window.writes.length === 1 && window.writes[0].includes('line 2'), \
              {TIP} !== 'Copied ✓']"
        )),
        Ok(json!([true, true])),
        "{:?}",
        c.eval("window.writes")
    );
    // With the focus in the shell, a click on the name copies the path, and the shell keeps the
    // focus, so the user can paste the path into the chat.
    c.eval("getSelection().removeAllRanges(); window.writes = []; window.settled = false")
        .map_err(anyhow::Error::msg)?;
    // The focus on the shell opens it, which moves pane 1's name.
    c.focus(&mut r, 0);
    let (x, y) = name_at(&mut r, 0);
    c.click(x, y);
    c.eval("setTimeout(() => (window.settled = true))")
        .map_err(anyhow::Error::msg)?;
    c.until(
        &mut r,
        "the click settled",
        "window.settled && !acts.length",
    );
    assert_eq!(
        c.eval(
            "[layout.focus, !!document.activeElement.closest('#p0 .term'), \
              JSON.stringify(window.writes) === JSON.stringify([layout.panes.find(p => p.id === 1).path])]"
        ),
        Ok(json!([0, true, true]))
    );
    // A click on the name during a comment copies the path, and the comment box keeps the focus,
    // its text and its caret.
    c.focus(&mut r, 1);
    point_at_line(&mut r, &c, 2);
    c.press(C);
    c.until(
        &mut r,
        "the comment's box",
        "document.activeElement?.matches('.draft textarea')",
    );
    c.type_text("abcdef");
    c.eval("document.activeElement.setSelectionRange(3, 3); window.writes = []; window.settled = false")
        .map_err(anyhow::Error::msg)?;
    c.click(x, y);
    c.eval("setTimeout(() => (window.settled = true))")
        .map_err(anyhow::Error::msg)?;
    c.until(
        &mut r,
        "the path copied during the comment",
        "window.settled && !acts.length && window.writes.length",
    );
    c.type_text("X");
    assert_eq!(
        c.eval(
            "[JSON.stringify(window.writes) === JSON.stringify([layout.panes.find(p => p.id === 1).path]), \
              document.activeElement?.matches('.draft textarea') && document.activeElement.value]"
        ),
        Ok(json!([true, "abcXdef"])),
        "{:?}",
        c.eval("window.writes")
    );
    // In a narrow header, the copy's tooltip changes no width: the fit, the id and the name stay.
    // The user's line gives the shell 55% of the window, so pane 1's header is narrow.
    r.tab
        .act(UserAction::Resize {
            a: 0,
            b: 1,
            ratio: 55,
        })
        .expect("the line between the shell and pane 1");
    c.resize(420, 800);
    let at = c.until(
        &mut r,
        "pane 1's narrow header, with the path in the tooltip",
        &format!(
            "{AT_COLS} && {TIP} === {PATH_TIP} && (() => {{ \
               const el = document.getElementById('p1'), n = el.querySelector('.head .name'), b = n.getBoundingClientRect(); \
               return +el.dataset.fit >= 2 && n.contains(document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2)) \
                 && [b.x + b.width / 2, b.y + b.height / 2]; }})()"
        ),
    );
    // A chip would fold into the dot, which can push the header to a narrower fit (#451).
    let head = "(el => [el.dataset.fit, el.querySelector('.head .pid').checkVisibility(), \
                 el.querySelector('.head .cdot').checkVisibility(), \
                 el.querySelector('.head .name').getBoundingClientRect().x])(document.getElementById('p1'))";
    let at = (at[0].as_f64().unwrap_or(0.0), at[1].as_f64().unwrap_or(0.0));
    // The pointer stays on the name, so its tooltip shows: a fit then would measure the tooltip.
    c.hover(at.0, at.1);
    let before = c.eval(head).map_err(anyhow::Error::msg)?;
    c.click(at.0, at.1);
    c.until(
        &mut r,
        "Copied ✓ in the narrow header's tooltip",
        &format!("{TIP} === 'Copied ✓' && !acts.length"),
    );
    assert_eq!(c.eval(head), Ok(before.clone()));
    c.until(
        &mut r,
        "the path in the narrow header's tooltip again",
        &format!("{TIP} === {PATH_TIP}"),
    );
    // The header's `MutationObserver` fits in a microtask after the tooltip's change.
    c.eval("new Promise(r => setTimeout(r))")
        .map_err(anyhow::Error::msg)?;
    assert_eq!(c.eval(head), Ok(before));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #443: a click on an editor pane's name clears the editor's selection, so the window's `mouseup`
/// copy of a terminal's selection can't write over the path. The click leaves the focus on pane 1,
/// where the pane's own `mousedown` would focus an editor pane.
#[test]
fn a_click_on_an_editor_panes_name_copies_only_its_path() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let (c, _cols, _dirs) = editor_beside(&mut r, &path)?;
    let at = c.until(
        &mut r,
        "pane 2's name, with the editor's text selected",
        "!acts.length && (() => { terms.get(2).selectAll(); \
           const n = document.querySelector('#p2 .head .name'), b = n.getBoundingClientRect(); \
           return n.dataset.act === 'copy_path' && terms.get(2).hasSelection() \
             && n.contains(document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2)) \
             && [b.x + b.width / 2, b.y + b.height / 2]; })()",
    );
    c.eval("window.writes = []; navigator.clipboard.writeText = t => { window.writes.push(t); return Promise.resolve(); }")
        .map_err(anyhow::Error::msg)?;
    c.click(at[0].as_f64().unwrap_or(0.0), at[1].as_f64().unwrap_or(0.0));
    // Timers of one delay run in order, so this one runs after the click's `mouseup` copy.
    c.eval("setTimeout(() => (window.settled = true))")
        .map_err(anyhow::Error::msg)?;
    c.until(
        &mut r,
        "the click settled",
        "window.settled && !acts.length",
    );
    assert_eq!(
        c.eval(
            "[JSON.stringify(window.writes) === JSON.stringify([layout.panes.find(p => p.id === 2).path]), \
              terms.get(2).hasSelection(), layout.focus]"
        ),
        Ok(json!([true, false, 1])),
        "{:?}",
        c.eval("window.writes")
    );
    // The pane closes before the tooltip's 2 s end.
    r.drive(&["close", "2"]);
    c.until(
        &mut r,
        "pane 2 closed",
        "!layout.panes.some(p => p.id === 2) && !acts.length",
    );
    c.eval("new Promise(r => setTimeout(r, 2100))")
        .map_err(anyhow::Error::msg)?;
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

#[test]
fn ctrl_p_opens_the_pane_selector() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.press(CTRL_P);
    c.until(
        &mut r,
        "the pane selector, with the focus",
        "!document.getElementById('popup').hidden && document.activeElement?.id === 'pq'",
    );
    c.press(ESCAPE);
    c.until(
        &mut r,
        "the pane selector closes",
        "document.getElementById('popup').hidden",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #353: the pane selector finds a file in Laura's folder by part of its name, and `Enter` opens
/// it in a new pane.
#[test]
fn the_pane_selector_opens_a_file_from_the_folder() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.press(CTRL_P);
    c.until(
        &mut r,
        "the pane selector, with the focus",
        "!document.getElementById('popup').hidden && document.activeElement?.id === 'pq'",
    );
    c.type_text("rust-toolchain");
    c.until(
        &mut r,
        "the file's row, selected",
        "document.querySelector('#prows .prow.on')?.dataset.path === 'rust-toolchain.toml'",
    );
    c.press(ENTER);
    c.until(
        &mut r,
        "the file in a focused pane, and the pane selector closed",
        "document.getElementById('popup').hidden && !acts.length
         && layout.panes.some(p => p.id === layout.focus && p.path === 'rust-toolchain.toml')",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #353: a `files` frame that adds a row above the selected file leaves that file selected, so
/// `Enter` opens the file the user saw selected.
#[test]
fn a_late_files_frame_keeps_the_selected_file() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.press(CTRL_P);
    c.until(
        &mut r,
        "the pane selector, with the focus",
        "!document.getElementById('popup').hidden && document.activeElement?.id === 'pq'",
    );
    c.type_text("rust-toolchain");
    c.until(
        &mut r,
        "the file's row, selected",
        "document.querySelector('#prows .prow.on')?.dataset.path === 'rust-toolchain.toml'",
    );
    // A `files` frame, replayed, with a new file before the selected one.
    let js = "(() => {
        ws.onmessage({ data: JSON.stringify({ t: 'files', files: ['a/rust-toolchain-x.md', 'rust-toolchain.toml'] }) });
        return document.querySelector('#prows .prow.on')?.dataset.path;
    })()";
    assert_eq!(c.eval(js), Ok(json!("rust-toolchain.toml")));
    c.press(ENTER);
    c.until(
        &mut r,
        "the file in a focused pane, and the pane selector closed",
        "document.getElementById('popup').hidden && !acts.length
         && layout.panes.some(p => p.id === layout.focus && p.path === 'rust-toolchain.toml')",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #245: `Ctrl+H` under the pane selector shows the help in its place, as in the TUI.
#[test]
fn ctrl_h_under_the_pane_selector_shows_the_help() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.press(CTRL_P);
    c.until(
        &mut r,
        "the pane selector",
        "!document.getElementById('popup').hidden",
    );
    c.press(CTRL_H);
    c.until(
        &mut r,
        "the help in place of the pane selector",
        "!document.getElementById('help').hidden && document.getElementById('popup').hidden",
    );
    // The help sheet's veil covers the spotlight, so the search field takes no click (#456).
    assert_eq!(c.eval(&format!("!{ON_FIELD}")), Ok(json!(true)));
    let t0 = std::time::Instant::now();
    while r.tab.modes() != [Mode::Help] {
        assert!(t0.elapsed().as_secs() < 10, "Laura holds the help");
        r.pump();
    }
    // The help hid the selector's input; the shell takes the keystrokes again once the help closes.
    c.press(ESCAPE);
    c.until(
        &mut r,
        "the shell with the focus",
        "document.getElementById('help').hidden && document.activeElement?.closest('#p0 .xterm')",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #245: a `layout` frame that Laura sent before it read `Ctrl+P` hides the pane selector for a
/// frame (#272); the input has the focus again when the selector shows.
#[test]
fn a_stale_layout_keeps_the_pane_selectors_focus() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.press(CTRL_P);
    c.until(
        &mut r,
        "the pane selector, with the focus",
        "!document.getElementById('popup').hidden && document.activeElement?.id === 'pq'",
    );
    // Laura's frames, replayed: one sent before the act, then one sent after. Chrome moves the
    // focus off the hidden input at its next render, at no fixed time, so the blur stands in.
    let js = "(() => {
        const frame = modes => ws.onmessage({ data: JSON.stringify({ ...layout, t: 'layout', modes }) });
        frame([]);
        document.activeElement.blur();
        frame(['selector']);
        return [!document.getElementById('popup').hidden, document.activeElement?.id];
    })()";
    assert_eq!(c.eval(js), Ok(json!([true, "pq"])));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #272: the user closes the pane selector before Laura's reply to `Ctrl+P`. Laura's frame from
/// before it read the close doesn't open the selector again, so `c` goes to the file pane.
#[test]
fn a_stale_layout_leaves_the_closed_pane_selector_closed() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    let at = point_at_line(&mut r, &c, 1);
    // No `until` between the keystrokes: Laura reads them only at the next pump.
    c.press(CTRL_P);
    c.type_text("1");
    let js = "(() => {
        ws.onmessage({ data: JSON.stringify({ ...layout, t: 'layout', modes: ['selector'] }) });
        return document.getElementById('popup').hidden;
    })()";
    assert_eq!(c.eval(js), Ok(json!(true)));
    // The selector covered the line, so Chrome reads the pointer's line again at its next move.
    c.hover(at.0, at.1);
    c.press(C);
    c.until(
        &mut r,
        "the comment's box",
        "document.activeElement?.matches('.draft textarea')",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #455: the user presses F12 in a pane beside the collapsed shell. Laura's frame from before it
/// read the lock doesn't take the DOM focus from the shell, so the keystrokes go to the shell.
#[test]
fn a_stale_layout_keeps_the_locks_keystrokes_in_the_collapsed_shell() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    collapse(&mut r, 1);
    c.until(
        &mut r,
        "the collapsed shell",
        &format!("{COLLAPSED} && layout.focus === 1 && !acts.length"),
    );
    c.eval("window.staleLayout = JSON.stringify({ ...layout, t: 'layout' })")?;
    // No `until` between the keystroke and the replay: Laura reads the lock only at the next pump.
    c.press(F12);
    let js = "(async () => {
        ws.onmessage({ data: staleLayout });
        for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame);
        return !!document.activeElement.closest('#p0 .term');
    })()";
    assert_eq!(c.eval(js), Ok(json!(true)));
    c.type_text("echo lock-key");
    c.press(ENTER);
    c.until(
        &mut r,
        "the open shell and the echo",
        &format!("!{COLLAPSED} && {SHELL_LINES}.some(l => l.trim() === 'lock-key')"),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #272: the user cancels the comment before Laura's reply to `Esc`. Laura's frame from before it
/// read the cancel doesn't open the comment's box again.
#[test]
fn a_stale_layout_leaves_the_cancelled_draft_closed() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    point_at_line(&mut r, &c, 1);
    c.press(C);
    c.until(
        &mut r,
        "the comment's box",
        "document.activeElement?.matches('.draft textarea')",
    );
    assert!(c.eval("!!(window.staleDraft = layout.draft)") == Ok(json!(true)));
    c.press(ESCAPE);
    let js = "(() => {
        ws.onmessage({ data: JSON.stringify({ ...layout, t: 'layout', modes: ['draft'], draft: staleDraft }) });
        return !!document.querySelector('.draft textarea');
    })()";
    assert_eq!(c.eval(js), Ok(json!(false)));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #245: the pane selector moves the focus before it closes, so the user, who never saw the
/// shell, keeps the wait.
#[test]
fn ctrl_p_to_a_file_pane_keeps_the_wait() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = open_five(&mut r)?;
    c.until(
        &mut r,
        "the file's rows",
        "document.querySelector('#p1 .rows > [data-row]')",
    );
    c.focus(&mut r, 0);
    ring(&mut r, &c)?;
    c.press(CTRL_P);
    c.until(
        &mut r,
        "the pane selector",
        "!document.getElementById('popup').hidden",
    );
    c.type_text("1");
    c.until(
        &mut r,
        "the file pane's focus",
        "document.getElementById('popup').hidden && layout.focus === 1",
    );
    if cfg!(unix) {
        assert!(r.tab.waiting(), "the wait");
    }
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #354: in a frame on the Laura server's page, the page shows the other workspaces, so the top bar
/// shows the session label without the Laura logo and the workspace switcher's menu.
#[test]
fn a_framed_web_app_shows_the_session_label_without_the_switcher() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let url = format!("{}&framed=1", r.web.url());
    let c = Client::launch(&path, &url, || {
        r.pump();
    });
    c.until(
        &mut r,
        "the layout",
        "layout !== null && document.getElementById('p0') !== null",
    );
    // A Laura server and a second workspace that waits: the menu, the logo and the amber dot would
    // show, but the Laura server's rail and side nav show the waits.
    let js = "(() => {
        const list = [
            { url: location.href, title: 'my task', root: '/home/u/proj', program: 'sh', current: true },
            { url: 'http://127.0.0.1:1/?t=x', root: '/home/u/other', program: 'sh', status: 'waiting' },
        ];
        ws.onmessage({ data: JSON.stringify({ t: 'workspaces', list, server: 'http://127.0.0.1:2/?t=y' }) });
        const $ = id => document.getElementById(id);
        const shown = id => $(id).checkVisibility();
        return [shown('brand'), shown('caret'), shown('wwait'), $('wsw').disabled, $('wlabel').textContent];
    })()";
    assert_eq!(
        c.eval(js),
        Ok(json!([false, false, false, true, "my task"]))
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #245: F12 under the workspace switcher's menu closes the menu, then locks. The user sees the
/// shell, and the wait ends.
#[test]
fn f12_closes_the_workspace_menu_and_locks() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    ring(&mut r, &c)?;
    // The rig hosts one workspace and no Laura server, so the test enables the button as a second
    // workspace would.
    c.eval("const w = document.getElementById('wsw'); w.disabled = false; w.click()")
        .unwrap();
    c.until(
        &mut r,
        "the workspace switcher's menu",
        "!document.getElementById('menu').hidden",
    );
    c.press(F12);
    let waits = if cfg!(unix) {
        " && !layout.waiting"
    } else {
        ""
    };
    c.until(
        &mut r,
        "the menu closes, with the shell's focus",
        &format!("document.getElementById('menu').hidden && layout.focus === 0{waits}"),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The hint line shows the quit question.
const QUIT: &str =
    "document.getElementById('hint').textContent.includes('quit? press y to confirm')";

/// #229: the quit question takes the keystroke after F12, as the help and the pane selector do.
/// Before, F12 turned on the lock under the question, and the question came back after the unlock.
#[test]
fn the_quit_question_takes_the_keystroke_after_f12() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.press(CTRL_Q);
    c.until(&mut r, "the quit question", QUIT);
    c.press(F12);
    c.press(N);
    c.press(F12);
    c.until(&mut r, "the quit question closes", &format!("!({QUIT})"));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The hint line's text.
const HINT: &str = "document.getElementById('hint').textContent";

/// Opens the help with `open`, resizes the window, which repaints the hint line, and closes the help.
/// The hint line shows `hint` all along.
fn help_keeps_the_hint(r: &mut Rig, c: &Client, open: impl Fn(), hint: &Value) {
    open();
    c.until(r, "the help", "!document.getElementById('help').hidden");
    c.eval("dispatchEvent(new Event('resize'))").unwrap();
    assert_eq!(&c.eval(HINT).unwrap(), hint, "the hint line under the help");
    c.press(ESCAPE);
    c.until(
        r,
        "the help closes",
        "document.getElementById('help').hidden",
    );
    assert_eq!(&c.eval(HINT).unwrap(), hint, "the hint line after the help");
}

#[test]
fn the_hint_line_keeps_the_modes_keystrokes_under_the_help() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    let pane = c.eval(HINT).unwrap();
    point_at_line(&mut r, &c, 1);
    c.press(C);
    c.until(
        &mut r,
        "the comment's box",
        "document.querySelector('.draft textarea')",
    );
    let draft = c.eval(HINT).unwrap();
    assert_ne!(draft, pane, "the draft's hint");
    help_keeps_the_hint(&mut r, &c, || c.press(CTRL_H), &draft);

    c.press(ESCAPE);
    c.until(
        &mut r,
        "the draft closes",
        "!document.querySelector('.draft textarea')",
    );
    c.press(F12);
    let locked = c.until(
        &mut r,
        "the lock's hint",
        &format!("{HINT}.includes('🔒 locked') && {HINT}"),
    );
    let click = || {
        c.eval("document.getElementById('helpbtn').click()")
            .unwrap();
    };
    help_keeps_the_hint(&mut r, &c, click, &locked);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #213, #455: the shell starts at the left of the start canvas. `Ctrl+`` collapses the shell, and
/// the canvas fills the workspace; the shell keeps the focus and takes the first keystroke, which
/// opens it. The help shows *Get started*'s steps.
#[test]
fn the_shell_starts_at_the_left_of_the_canvas() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    // The shared home can hold another test's inline review, so either canvas can show.
    c.until(
        &mut r,
        "the canvas's text beside the shell",
        "!document.getElementById('canvas').hidden && document.getElementById('canvas').innerText\
         .includes({start: 'Welcome to Laura', glance: 'Open as a pane', calm: 'Ask your agent'}[layout.canvas]) \
         && document.getElementById('p0').getBoundingClientRect().right \
            <= document.getElementById('canvas').getBoundingClientRect().left + 1",
    );
    c.press(CTRL_BACKQUOTE);
    c.until(
        &mut r,
        "the canvas over the whole workspace",
        &format!(
            "{COLLAPSED} && layout.focus === 0 && !acts.length \
             && document.getElementById('canvas').getBoundingClientRect().left \
                <= document.getElementById('ws').getBoundingClientRect().left + 1 \
             && !document.getElementById('p0').checkVisibility({{opacityProperty: true}}) \
             && !!document.activeElement.closest('#p0 .term')"
        ),
    );
    c.type_text("echo first");
    c.press(ENTER);
    c.until(
        &mut r,
        "the open shell and the echo",
        &format!("!{COLLAPSED} && {SHELL_LINES}.some(l => l.trim() === 'first')"),
    );
    c.press(CTRL_H);
    c.until(
        &mut r,
        "the help's steps",
        "!document.getElementById('help').hidden && document.querySelectorAll('#help .step').length === 3",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #289: over the canvas, the collapsed shell's bubble shows the response's first line. The shell
/// keeps the keystrokes: the first letter opens the shell and reaches it, and `Enter` on the
/// keyboard-focused bubble opens the shell with its keystrokes.
#[test]
fn a_collapsed_shell_shows_the_bubble_and_opens_on_a_keystroke() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let session = format!("client-bubble-key-{}", std::process::id());
    r.drive(&["ready", "--session", &session, "--agent", "claude"]);
    let c = Client::open(&mut r, &path);
    c.until(
        &mut r,
        "the canvas",
        "!document.getElementById('canvas').hidden",
    );
    c.press(CTRL_BACKQUOTE);
    let stop = json!({"hook_event_name": "Stop", "session_id": session,
        "last_assistant_message": "collapsed-response"});
    assert!(r.hook(&stop.to_string()).status.success());
    c.until(
        &mut r,
        "the response in the bubble",
        &format!(
            "{COLLAPSED} && !acts.length \
             && !document.getElementById('p0').checkVisibility({{opacityProperty: true}}) \
             && document.querySelector('#bubble .ln').textContent === 'collapsed-response' \
             && document.getElementById('bubble').dataset.tip.startsWith('Open the shell') \
             && !!document.activeElement.closest('#p0 .term')"
        ),
    );
    c.type_text("echo collapsed");
    c.press(ENTER);
    c.until(
        &mut r,
        "the open shell and the echo",
        &format!(
            "!{COLLAPSED} && document.getElementById('bubble').hidden \
             && {SHELL_LINES}.some(l => l.trim() === 'collapsed')"
        ),
    );
    c.press(CTRL_BACKQUOTE);
    c.until(
        &mut r,
        "the bubble",
        &format!("{COLLAPSED} && !acts.length && !document.getElementById('bubble').hidden"),
    );
    c.eval("document.getElementById('bubble').focus()")
        .map_err(anyhow::Error::msg)?;
    c.press(ENTER);
    c.until(
        &mut r,
        "the open shell from the bubble",
        &format!("!{COLLAPSED} && !acts.length && !!document.activeElement.closest('#p0 .term')"),
    );
    c.type_text("echo bubble");
    c.press(ENTER);
    c.until(
        &mut r,
        "the echo from the bubble",
        &format!("{SHELL_LINES}.some(l => l.trim() === 'bubble')"),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #456: the bubble shows only while the shell is collapsed, at the spotlight's left: the agent's
/// name, one line of the frame's `bubble`, cut with "…", and `Ctrl+``. A click opens the shell
/// with the focus.
#[test]
fn the_bubble_shows_while_the_shell_is_collapsed() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let session = format!("client-bubble-{}", std::process::id());
    r.drive(&["ready", "--session", &session, "--agent", "claude"]);
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    assert_eq!(
        c.eval("document.getElementById('bubble').checkVisibility()"),
        Ok(json!(false)),
        "the bubble while the shell is open"
    );
    c.press(CTRL_BACKQUOTE);
    let long = "A long response that the bubble cuts at its edge. ".repeat(3);
    let stop = json!({"hook_event_name": "Stop", "session_id": session,
        "last_assistant_message": long});
    assert!(r.hook(&stop.to_string()).status.success());
    c.until(
        &mut r,
        "the response's line in the bubble",
        &format!(
            "{COLLAPSED} && layout.focus === 1 && !acts.length \
             && layout.bubble.state === 'response' \
             && document.querySelector('#bubble .ln').textContent === layout.bubble.text \
             && document.querySelector('#bubble b').textContent === 'claude' \
             && document.querySelector('#bubble kbd').textContent === 'Ctrl+`' \
             && (b => b.left < document.querySelector('#spot .find').getBoundingClientRect().left)(document.getElementById('bubble').getBoundingClientRect())"
        ),
    );
    assert_eq!(
        c.eval(
            "(t => t.scrollWidth > t.clientWidth && t.getClientRects().length === 1 \
               && getComputedStyle(t).textOverflow)(document.querySelector('#bubble .tx'))"
        ),
        Ok(json!("ellipsis")),
        "one line, cut with …"
    );
    let (x, y) = center(&c, "#bubble");
    c.click(x, y);
    c.until(
        &mut r,
        "the open shell with the focus",
        &format!(
            "!{COLLAPSED} && layout.focus === 0 && !acts.length \
             && document.getElementById('bubble').hidden \
             && !!document.activeElement.closest('#p0 .term')"
        ),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #213: the start canvas is not a pane, so a click on its text leaves the keystrokes in the shell.
#[test]
fn a_click_on_the_canvas_keeps_the_shell() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    // The center of the canvas's visible heading.
    let at = c.until(
        &mut r,
        "the canvas's heading",
        "!document.getElementById('canvas').hidden && (() => { \
           const h = [...document.querySelectorAll('#canvas h1')].find(h => h.offsetParent); \
           const b = h?.getBoundingClientRect(); \
           return b?.width && document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2)\
             ?.closest('#canvas') && [b.x + b.width / 2, b.y + b.height / 2]; })()",
    );
    c.click(at[0].as_f64().unwrap_or(0.0), at[1].as_f64().unwrap_or(0.0));
    c.until(
        &mut r,
        "the shell's DOM focus",
        "document.activeElement?.closest('#p0 .xterm')",
    );
    c.type_text("echo canvas-click");
    c.press(ENTER);
    c.until(
        &mut r,
        "the echo in the shell",
        &format!("{SHELL_LINES}.some(l => l.trim() === 'canvas-click')"),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// Each line in the shell, and the links that the shell's link provider finds in it: each link's
/// text and first column. From `PATH`'s comment in `term.js`.
const LINKS: &[(&str, &[(&str, u64)])] = &[
    ("src/tab.rs:41", &[("src/tab.rs:41", 1)]),
    ("src/foo.test.ts", &[("src/foo.test.ts", 1)]),
    // No `/` or `\`: a word, not a path.
    ("foo.test.ts", &[]),
    ("app/[slug]/page.tsx", &[("app/[slug]/page.tsx", 1)]),
    ("app/(group)/page.tsx", &[("app/(group)/page.tsx", 1)]),
    (
        "packages/@scope/pkg/index.ts",
        &[("packages/@scope/pkg/index.ts", 1)],
    ),
    ("routes/+page.svelte", &[("routes/+page.svelte", 1)]),
    ("Update(src/a.rs)", &[("src/a.rs", 8)]),
    ("\"src/a.rs\"", &[("src/a.rs", 2)]),
    ("**src/a.rs**", &[("src/a.rs", 3)]),
    ("src/**/a.rs", &[]),
    ("**/a.rs", &[]),
    ("https://x.com/@a/b.js", &[]),
    ("~/a/b.rs", &[]),
    ("foo.test.js/index", &[]),
    ("logs/app.log.1", &[]),
    (r"C:\src\main.rs:12", &[(r"C:\src\main.rs:12", 1)]),
    ("./a/b.rs", &[("./a/b.rs", 1)]),
    ("../x/y.py:3", &[("../x/y.py:3", 1)]),
    ("see src/a.rs.", &[("src/a.rs", 5)]),
    (
        "src/a.rs and lib/b.py",
        &[("src/a.rs", 1), ("lib/b.py", 14)],
    ),
    // The emoji takes two columns.
    ("🚀 src/a.rs", &[("src/a.rs", 4)]),
];

/// Each of `lines`, alone in the shell's xterm, and its links from the shell's link provider. The
/// test writes into xterm, not into the shell. The shell's replay and prompt can reach xterm at any
/// time, so the JS turns off the shell's writes to xterm and lets xterm finish the bytes it holds
/// before the first row. xterm has no public way to ask a link provider, so the JS reads xterm's
/// private `_core`, where Laura's provider comes after xterm's own (OSC 8).
const PROVIDE_LINKS: &str = "async lines => {
  const t = terms.get(0), write = t.write.bind(t), p = t._core?._linkProviderService?.linkProviders?.at(-1);
  if (!p) return 'xterm has no term._core._linkProviderService.linkProviders';
  t.write = () => {};
  try {
    await new Promise(done => write('', done));
    const out = [];
    for (const line of lines) {
      t.reset();
      await new Promise(done => write(line, done));
      out.push(await new Promise(done => p.provideLinks(1, ls => done((ls ?? []).map(l => [l.text, l.range.start.x])))));
    }
    return out;
  } finally {
    delete t.write;
  }
}";

#[test]
fn the_shell_links_these_paths() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let lines: Vec<&str> = LINKS.iter().map(|(l, _)| *l).collect();
    let got = c
        .eval(&format!("({PROVIDE_LINKS})({})", json!(lines)))
        .unwrap_or_else(|e| panic!("the links: {e}"));
    let want: Vec<_> = LINKS.iter().map(|(_, links)| json!(links)).collect();
    for ((line, want), got) in lines
        .iter()
        .zip(&want)
        .zip(got.as_array().into_iter().flatten())
    {
        assert_eq!(got, want, "{line}");
    }
    assert_eq!(got.as_array().map(Vec::len), Some(lines.len()), "{got}");
    Ok(())
}

/// The center of the line between two panes, in CSS px, once the web app shows it at the page's
/// size: a layout from before the page's size (`--cols`) puts the line elsewhere, and the next
/// layout moves it from under the press.
fn split_center(r: &mut Rig, c: &Client) -> (f64, f64) {
    let at = c.until(
        r,
        "the line between the panes, at the page's size",
        "(() => { const s = layout.splits[0], b = document.querySelector('#ws > .split')?.getBoundingClientRect(); \
           return s?.x + s?.w === +document.documentElement.style.getPropertyValue('--cols') \
             && b?.height && [b.x + b.width / 2, b.y + b.height / 2]; })()",
    );
    (at[0].as_f64().unwrap_or(0.0), at[1].as_f64().unwrap_or(0.0))
}

/// #211: a drag on the line between two panes resizes them, and Laura keeps the size; a
/// double-click on the line gives the size back to Laura.
#[test]
fn a_drag_on_a_split_resizes_the_panes() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let _five = open_five(&mut r)?;
    let dir = tempfile::tempdir()?;
    let b = dir.path().join("b.txt");
    std::fs::write(&b, "b\n")?;
    r.drive(&["open", &b.to_string_lossy(), "--split", "1", "--dir", "h"]);
    collapse(&mut r, 2);
    let c = Client::open(&mut r, &path);
    // Ratios, not widths: the first layout can come before the page's size.
    c.until(&mut r, "one split at 50%", "layout.splits[0]?.ratio === 50");
    let (x, y) = split_center(&mut r, &c);
    c.drag((x, y), (x + 200.0, y));
    let w = c.until(
        &mut r,
        "a pinned split, wider for pane 1",
        "layout.splits[0].pinned && layout.splits[0].ratio > 50 \
           && layout.panes.find(p => p.id === 1).w",
    );
    let report: Value = serde_json::from_str(&r.drive(&["layout"]))?;
    assert_eq!(report["panes"][1]["pinned"], true, "{report}");
    assert_eq!(report["panes"][1]["rect"]["width"], w, "{report}");
    let (x, y) = split_center(&mut r, &c);
    c.double_click(x, y);
    c.until(
        &mut r,
        "Laura's ratio again",
        "!layout.splits[0].pinned && layout.splits[0].ratio === 50",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #211: a screen reader and the keyboard reach the line between two panes: `→` moves it 5 points,
/// and `Home` gives the size back to Laura.
#[test]
fn the_keyboard_moves_the_line_between_panes() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let _five = open_five(&mut r)?;
    let dir = tempfile::tempdir()?;
    let b = dir.path().join("b.txt");
    std::fs::write(&b, "b\n")?;
    r.drive(&["open", &b.to_string_lossy(), "--split", "1", "--dir", "h"]);
    collapse(&mut r, 2);
    let c = Client::open(&mut r, &path);
    c.until(
        &mut r,
        "a separator at 50%",
        "(() => { const s = document.querySelector('#ws > .split'); \
           return s?.getAttribute('role') === 'separator' \
             && s.getAttribute('aria-valuenow') === '50' \
             && s.getAttribute('aria-orientation') === 'vertical'; })()",
    );
    c.eval("document.querySelector('#ws > .split').focus()")
        .map_err(anyhow::Error::msg)?;
    c.press(ARROW_RIGHT);
    c.until(
        &mut r,
        "a pinned split at 55%",
        "layout.splits[0].pinned && layout.splits[0].ratio === 55 \
           && document.querySelector('#ws > .split').getAttribute('aria-valuenow') === '55'",
    );
    c.press(HOME);
    c.until(
        &mut r,
        "Laura's ratio again",
        "!layout.splits[0].pinned && layout.splits[0].ratio === 50",
    );
    // Three presses before the next layout: each one steps from the last, not from the layout.
    for _ in 0..3 {
        c.press(ARROW_RIGHT);
    }
    c.until(&mut r, "a split at 65%", "layout.splits[0].ratio === 65");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #211: a pane that closes while the user drags a line ends the drag, so the shell fits again.
#[test]
fn a_pane_that_closes_during_a_drag_ends_the_drag() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let _five = open_five(&mut r)?;
    let dir = tempfile::tempdir()?;
    let b = dir.path().join("b.txt");
    std::fs::write(&b, "b\n")?;
    r.drive(&["open", &b.to_string_lossy(), "--split", "1", "--dir", "h"]);
    collapse(&mut r, 2);
    let c = Client::open(&mut r, &path);
    c.until(&mut r, "one split at 50%", "layout.splits[0]?.ratio === 50");
    let (x, y) = split_center(&mut r, &c);
    c.drag_hold((x, y), (x + 100.0, y));
    c.until(&mut r, "a drag", "ui.resizing");
    r.drive(&["close", "2"]);
    c.until(
        &mut r,
        "the drag's end",
        "!ui.resizing && !document.querySelector('#ws > .split')",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A stand-in Neovim in pane 2, beside pane 1, with one split at 50%: the client, the editor's
/// xterm's columns at its pane's size, and the folders of the two files.
fn editor_beside(
    r: &mut Rig,
    chrome: &std::path::Path,
) -> Result<(Client, Value, [tempfile::TempDir; 2])> {
    r.tab.editor = Ok(fake_nvim());
    let five = open_five(r)?;
    let dir = tempfile::tempdir()?;
    let b = dir.path().join("b.txt");
    std::fs::write(&b, "b\n")?;
    r.drive(&[
        "open",
        "--edit",
        &b.to_string_lossy(),
        "--split",
        "1",
        "--dir",
        "h",
    ]);
    collapse(r, 1);
    let c = Client::open(r, chrome);
    // A layout from before the page's size (`--cols`) would resize the xterm after this returns.
    let cols = c.until(
        r,
        "one split at 50% at the page's size, with the editor's xterm at its pane's size",
        "(p => layout.splits[0]?.ratio === 50 \
           && p.x + p.w === +document.documentElement.style.getPropertyValue('--cols') \
           && terms.get(2)?.cols === p.w - 2 && terms.get(2).cols)(layout.panes.find(p => p.id === 2))",
    );
    Ok((c, cols, [five, dir]))
}

/// The user flips the editor pane 1 to its `editor` or its `file` view.
#[track_caller]
fn flip(c: &Client, r: &mut Rig, view: &str) {
    c.eval("act({ act: 'toggle_editor_view', pane: 1 })")
        .unwrap();
    let on = format!("!acts.length && layout.panes.find(p => p.id === 1).kind === '{view}'");
    c.until(r, view, &on);
}

/// #418: a flip of an editor pane to its editor view and back keeps its file's scroll, and shows the line
/// of a link that came in between.
#[test]
fn a_flip_of_the_view_keeps_the_scroll() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    r.tab.editor = Ok(fake_nvim());
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("long.txt");
    std::fs::write(&file, "a line\n".repeat(400))?;
    let file = file.to_string_lossy().into_owned();
    r.drive(&["open", "--edit", &file]);
    let c = Client::open(&mut r, &path);
    flip(&c, &mut r, "file");
    let top = "document.querySelector('#p1 .rows').scrollTop";
    let scrolled = format!("({top} = 2000, {top} === 2000)");
    c.until(&mut r, "a scroll", &scrolled);
    flip(&c, &mut r, "editor");
    flip(&c, &mut r, "file");
    // The pane has Laura's rows again when it shows this thread.
    r.drive(&["comment", "400", "a thread", "--pane", "1"]);
    let thread = "document.getElementById('p1').threads?.length === 1";
    c.until(&mut r, "the thread", thread);
    assert_eq!(c.eval(top), Ok(json!(2000)), "two flips");
    flip(&c, &mut r, "editor");
    let link = json!({"act": "open_path", "path": file, "line": 300});
    c.eval(&format!("act({link})")).unwrap();
    flip(&c, &mut r, "file");
    c.until(
        &mut r,
        "the link's line",
        "((l, b) => l.top >= b.top && l.bottom <= b.bottom)(document.querySelector('#p1 .rows [data-row=\"299\"]').getBoundingClientRect(), document.querySelector('#p1 .rows').getBoundingClientRect())",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #418: a file that takes another's place (`open --panel`) starts at its top, also when its first block
/// is taller than the pane.
#[test]
fn a_file_in_an_open_pane_starts_at_its_top() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    let dir = tempfile::tempdir()?;
    let (long, tall) = (dir.path().join("long.txt"), dir.path().join("tall.md"));
    std::fs::write(&long, "a line\n".repeat(400))?;
    std::fs::write(&tall, "word ".repeat(4000) + "\n\nThe end\n")?;
    r.drive(&["open", &long.to_string_lossy()]);
    let c = Client::open(&mut r, &path);
    let top = "document.querySelector('#p1 .rows').scrollTop";
    c.until(
        &mut r,
        "a scroll",
        &format!("({top} = 2000, {top} === 2000)"),
    );
    r.drive(&["open", "--panel", "1", &tall.to_string_lossy()]);
    c.until(
        &mut r,
        "the new file",
        "(p => p && p.offsetHeight > p.closest('.rows').clientHeight)(document.querySelector('#p1 .rows .md p'))",
    );
    assert_eq!(c.eval(top), Ok(json!(0)));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #211: while the user drags a line, an editor pane's xterm keeps Neovim's size, which Laura holds
/// until the drag ends; after the release, the xterm takes the pane's new size.
#[test]
fn an_editor_pane_keeps_its_size_during_a_drag() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let (c, cols, _dirs) = editor_beside(&mut r, &path)?;
    let (x, y) = split_center(&mut r, &c);
    c.drag_hold((x, y), (x + 100.0, y));
    c.until(
        &mut r,
        "a drag's layout",
        "ui.resizing && layout.splits[0].ratio > 50",
    );
    assert_eq!(
        c.eval("terms.get(2).cols"),
        Ok(cols.clone()),
        "the editor's xterm during the drag"
    );
    c.release((x + 100.0, y));
    let after = c.until(
        &mut r,
        "the editor's xterm at the pane's new size",
        "!ui.resizing && terms.get(2).cols === layout.panes.find(p => p.id === 2).w - 2 \
           && terms.get(2).cols",
    );
    assert_ne!(after, cols, "the editor's xterm after the drag");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #211: after a keyboard step on a line, an editor pane's xterm keeps Neovim's size until Laura
/// fits the terminals (`RESIZE_SETTLE`, 200 ms), as after a drag. The times make the test
/// independent of the runner's speed.
#[test]
fn an_editor_pane_keeps_its_size_after_a_keyboard_step() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let (c, _cols, _dirs) = editor_beside(&mut r, &path)?;
    c.eval(
        "window.__resized = []; \
         terms.get(2).onResize(() => __resized.push(performance.now())); \
         document.querySelector('#ws > .split').focus(); \
         window.__key = performance.now()",
    )
    .map_err(anyhow::Error::msg)?;
    c.press(ARROW_RIGHT);
    c.until(
        &mut r,
        "the editor's xterm at the pane's new size",
        "layout.splits[0].ratio === 55 && __resized.length \
           && terms.get(2).cols === layout.panes.find(p => p.id === 2).w - 2",
    );
    let waited = c.eval("__resized[0] - __key").map_err(anyhow::Error::msg)?;
    assert!(
        waited.as_f64().is_some_and(|ms| ms >= 195.0),
        "the editor's xterm resized {waited} ms after the keystroke"
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// Once a hook tells the agent's turn, `Ctrl+Enter` sends to the agent and keeps the focus on the
/// pane: from the comment box and the review body.
#[test]
fn ctrl_enter_sends_and_stays_on_the_pane() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = Rig::cat("cat")?;
    let session = format!("client-stay-{}", std::process::id());
    r.drive(&["ready", "--session", &session, "--agent", "claude"]);
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    let hook = |r: &mut Rig, event: &str| {
        let json = json!({"hook_event_name": event, "session_id": session});
        assert!(r.hook(&json.to_string()).status.success());
    };
    let stayed = |what: &str| {
        format!(
            "layout.focus === 1 && !acts.length \
             && {SHELL_LINES}.some(l => l.includes('{what}'))"
        )
    };
    hook(&mut r, "Stop");
    point_at_line(&mut r, &c, 1);
    c.press(C);
    c.until(
        &mut r,
        "the comment's box, with quiet submit",
        "document.activeElement?.matches('.draft textarea') \
         && document.querySelector('.draft .fhint').textContent === 'Ctrl+Enter quiet submit' \
         && document.getElementById('hint').textContent.includes('Ctrl+Enterquiet submit')",
    );
    c.type_text("Stay thread");
    c.press(CTRL_ENTER);
    c.until(
        &mut r,
        "the one-thread inline review in the shell, with the pane's focus",
        &format!(
            "!document.querySelector('.draft textarea') && {}",
            stayed("[user] Stay thread")
        ),
    );

    point_at_line(&mut r, &c, 1);
    c.press(C);
    c.until(
        &mut r,
        "the comment's box",
        "document.activeElement?.matches('.draft textarea')",
    );
    c.type_text("Stay comment");
    c.press(ENTER);
    c.until(
        &mut r,
        "the comment",
        "!layout.draft && !acts.length && !document.querySelector('.draft textarea')",
    );
    c.press(SHIFT_S);
    c.until(
        &mut r,
        "the review body, with Ctrl+Enter",
        "document.activeElement?.matches('.pop.review textarea') \
         && document.getElementById('hint').textContent.includes('Ctrl+Enterquiet submit') \
         && document.getElementById('hint').textContent.includes('submit and show the shell') \
         && document.querySelector('.pop.review .fhint').checkVisibility() \
         && document.querySelector('.pop.review .fhint').textContent === 'Ctrl+Enter quiet submit'",
    );
    c.type_text("Stay body");
    c.press(CTRL_ENTER);
    c.until(
        &mut r,
        "the inline review in the shell, with the pane's focus",
        &format!(
            "!document.querySelector('.pop.review textarea') && {}",
            stayed("Stay body")
        ),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The `laura` plugin's hooks tell the bubble the agent's turn: `Working…` while the agent works,
/// the tool's label in its place while a tool runs, `Waiting for you` at a permission prompt and
/// after the user's `Esc` in the shell, and the response's first line at the turn's end.
#[test]
fn the_bubble_shows_the_agents_turn() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let session = format!("client-turn-{}", std::process::id());
    r.drive(&["ready", "--session", &session, "--agent", "claude"]);
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    c.press(CTRL_BACKQUOTE);
    c.until(
        &mut r,
        "the collapsed shell",
        &format!("{COLLAPSED} && !acts.length"),
    );
    let hook_with = |r: &mut Rig, event: &str, mut fields: Value| {
        fields["hook_event_name"] = json!(event);
        fields["session_id"] = json!(session);
        assert!(r.hook(&fields.to_string()).status.success());
    };
    let hook = |r: &mut Rig, event: &str| hook_with(r, event, json!({}));
    const WORKING: &str = "document.querySelector('#bubble .wk').checkVisibility() \
         && document.getElementById('bubble').innerText.replace(/\\s+/g, ' ').includes('claude Working...')";

    hook(&mut r, "UserPromptSubmit");
    c.until(
        &mut r,
        "Working…",
        &format!(
            "layout.turn === 'working' && {WORKING} \
             && document.getElementById('bubble').getAttribute('aria-label').endsWith(' · Working')"
        ),
    );

    // A tool's label takes the place of `Working…`.
    let bash = json!({"tool_name": "Bash", "tool_input": {"command": "cargo nextest run"}});
    hook_with(&mut r, "PreToolUse", bash);
    c.until(
        &mut r,
        "the tool's label",
        "layout.bubble.text === 'Bash cargo nextest run' \
         && !document.querySelector('#bubble .wk').checkVisibility() \
         && document.querySelector('#bubble .ln').textContent === 'Bash cargo nextest run' \
         && document.getElementById('bubble').getAttribute('aria-label').endsWith(' · Bash cargo nextest run')",
    );
    hook(&mut r, "PermissionRequest");
    c.until(
        &mut r,
        "Waiting for you at the prompt",
        "layout.turn === 'asking' && document.getElementById('bubble').dataset.state === 'waiting' \
         && document.querySelector('#bubble .ln').textContent === 'Waiting for you'",
    );

    // `Esc` in the shell ends the turn with no response: no hook comes after it.
    hook(&mut r, "UserPromptSubmit");
    c.until(&mut r, "Working… again", WORKING);
    c.focus(&mut r, 0);
    c.press(ESCAPE);
    c.until(&mut r, "the turn's end", "layout.turn === 'ended'");
    c.press(CTRL_BACKQUOTE);
    c.until(
        &mut r,
        "the bubble's Waiting for you, without Working…",
        &format!(
            "{COLLAPSED} && !acts.length \
             && document.getElementById('bubble').checkVisibility() && !({WORKING}) \
             && document.querySelector('#bubble .ln').textContent === 'Waiting for you'"
        ),
    );

    hook(&mut r, "UserPromptSubmit");
    hook_with(
        &mut r,
        "Stop",
        json!({"last_assistant_message": "## Done\n\nThe tests pass."}),
    );
    c.until(
        &mut r,
        "the response's first line",
        "document.getElementById('bubble').dataset.state === 'response' \
         && document.querySelector('#bubble .ln').textContent === 'Done…' \
         && document.getElementById('bubblelive').textContent === 'Done…'",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// `Working…` waves through its 10 letters, starts again at each turn, and stays still for a user
/// who asks for reduced motion.
#[test]
fn working_waves_through_its_letters() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let session = format!("client-wave-{}", std::process::id());
    r.drive(&["ready", "--session", &session, "--agent", "claude"]);
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    c.press(CTRL_BACKQUOTE);
    let hook = |r: &mut Rig, event: &str| {
        let json = json!({"hook_event_name": event, "session_id": session});
        assert!(r.hook(&json.to_string()).status.success());
    };
    const WAVES: &str = "document.querySelector('#bubble .wk').checkVisibility() \
         && [...document.querySelectorAll('#bubble .wk i')].every(i => i.getAnimations() \
              .some(a => a.animationName === 'wkwave' && a.playState === 'running'))";

    hook(&mut r, "UserPromptSubmit");
    c.until(&mut r, "the wave", WAVES);
    assert_eq!(
        c.eval("[...document.querySelectorAll('#bubble .wk i')].map(i => i.textContent + i.style.getPropertyValue('--i')).join(' ')"),
        Ok(json!("W0 o1 r2 k3 i4 n5 g6 .7 .8 .9"))
    );

    hook(&mut r, "Stop");
    c.until(
        &mut r,
        "no Working… after the turn",
        "layout.turn === 'idle' && !document.querySelector('#bubble .wk').checkVisibility()",
    );
    hook(&mut r, "UserPromptSubmit");
    c.until(&mut r, "the wave at the next turn", WAVES);

    c.call(
        "Emulation.setEmulatedMedia",
        json!({"features": [{"name": "prefers-reduced-motion", "value": "reduce"}]}),
    );
    c.until(
        &mut r,
        "Working… with no wave",
        "document.querySelector('#bubble .wk').checkVisibility() \
         && [...document.querySelectorAll('#bubble .wk i')].every(i => !i.getAnimations().length)",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}
