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
fn f12_from_a_file_pane_opens_the_drawer() -> Result<()> {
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
        "the drawer, with the shell's focus and the echo",
        &format!(
            "document.getElementById('p0').classList.contains('open') \
             && document.activeElement?.closest('#p0 .xterm') != null \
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
    c.until(
        &mut r,
        "the file pane's focus, with the drawer closed",
        "layout.focus === 1 && !document.getElementById('p0').classList.contains('open')",
    );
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

#[test]
fn ctrl_backquote_focuses_the_shell() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = into_the_shell(&mut r, &c, |_| c.press(CTRL_BACKQUOTE))?;
    Ok(())
}

/// The drawer stays on the shell through a say, minimized (#293), and its xterm takes the
/// keystrokes; `Ctrl+.` opens it, then flips the drawer to the History, which takes them, and back.
#[test]
fn ctrl_period_flips_the_drawer() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    r.drive(&["ready", "--agent", "claude"]);
    const SHELL: &str = concat!(
        "layout.drawer_view === 'shell' && !acts.length",
        " && !document.querySelector('#p0 .history').checkVisibility()",
        " && document.querySelector('#p0 .term').checkVisibility({visibilityProperty: true})",
        " && !!document.activeElement.closest('#p0 .term')"
    );
    r.drive(&["say", "hello from the agent"]);
    c.until(
        &mut r,
        "the say",
        "!!document.querySelector('#p0 .history .te.say')",
    );
    c.until(
        &mut r,
        "the minimized shell",
        &format!("{SHELL} && !layout.drawer_open"),
    );
    c.press(CTRL_PERIOD);
    c.until(
        &mut r,
        "the open shell",
        &format!("{SHELL} && layout.drawer_open"),
    );
    c.press(CTRL_PERIOD);
    c.until(
        &mut r,
        "the History",
        concat!(
            "layout.drawer_view === 'history' && !acts.length",
            " && document.querySelector('#p0 .history').checkVisibility()",
            " && !document.querySelector('#p0 .term').checkVisibility({visibilityProperty: true})",
            " && document.activeElement === document.querySelector('#p0 .history .list')",
            // The History keeps the shell's icon and the agent's name (#326).
            " && document.querySelector('#p0 .head > .ic').checkVisibility()",
            " && document.querySelector('#p0 .head .nm').textContent === 'claude'"
        ),
    );
    assert!(!r.tab.drawer_shows_shell(), "Laura's drawer view");
    c.press(CTRL_PERIOD);
    c.until(&mut r, "the shell again", SHELL);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A `>` quote in a markdown file pane and in a say in the History ends with its text, with no
/// empty band under it (#454).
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
    r.drive(&["say", "> A quoted say."]);
    c.until(
        &mut r,
        "the say",
        "!!document.querySelector('#p0 .history .te.hr .body blockquote')",
    );
    c.press(CTRL_PERIOD);
    c.until(
        &mut r,
        "the open shell",
        "layout.drawer_open && !acts.length",
    );
    c.press(CTRL_PERIOD);
    let sel = "#p1 .md blockquote, #p0 .te.hr .body blockquote";
    c.until(
        &mut r,
        "both quotes in view",
        &format!(
            "layout.drawer_view === 'history' && !acts.length \
             && [...document.querySelectorAll({sel:?})].filter(q => q.checkVisibility()).length === 2"
        ),
    );
    assert_eq!(
        c.eval(&format!("{QUOTE_BANDS}({sel:?})")),
        Ok(json!([0, 0]))
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A say that comes while the drawer shows the shell is in view once the History shows: the client
/// scrolls the History to its last row.
#[test]
fn a_say_while_the_shell_shows_is_in_view() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let tall = (1..=40)
        .map(|i| format!("p{i}"))
        .collect::<Vec<_>>()
        .join("\n\n");
    r.drive(&["say", &tall]);
    c.until(
        &mut r,
        "the tall say's row",
        "document.querySelector('#p0 .history .list').textContent.includes('p40') && layout.focus === 0 && !acts.length",
    );
    r.drive(&["say", "the-last-say"]);
    c.until(
        &mut r,
        "the last say's row",
        "document.querySelector('#p0 .history .list').textContent.includes('the-last-say')",
    );
    // The say minimized the drawer (#293): the first `Ctrl+.` opens it on the shell, the second
    // shows the History.
    c.press(CTRL_PERIOD);
    c.until(
        &mut r,
        "the open drawer",
        "layout.drawer_open && !acts.length",
    );
    c.press(CTRL_PERIOD);
    c.until(
        &mut r,
        "the last say in view",
        concat!(
            "layout.drawer_view === 'history' && !acts.length",
            " && (l => l.textContent.includes('the-last-say') && l.scrollHeight > l.clientHeight",
            " && l.scrollTop + l.clientHeight >= l.scrollHeight - 1)(document.querySelector('#p0 .history .list'))"
        ),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// `F12` over the History shows the shell, which takes the keystrokes, until the second `F12`
/// brings the History back.
#[test]
fn f12_shows_the_shell_until_the_unlock() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.until(&mut r, "the shell", "layout.focus === 0 && !acts.length");
    c.press(CTRL_PERIOD);
    c.until(
        &mut r,
        "the History",
        "layout.drawer_view === 'history' && !acts.length",
    );
    c.press(F12);
    c.until(
        &mut r,
        "the shell, with the keystrokes",
        "layout.drawer_view === 'shell' && !acts.length && !!document.activeElement.closest('#p0 .term')",
    );
    c.type_text("echo locked-key");
    c.press(ENTER);
    c.until(
        &mut r,
        "the echo in the shell",
        &format!("{SHELL_LINES}.some(l => l.trim() === 'locked-key')"),
    );
    c.press(F12);
    c.until(
        &mut r,
        "the History again",
        "layout.drawer_view === 'history' && !acts.length",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #275: a new say opens in full, as a card over the panes, and a click outside the shell button
/// folds it to one line. A mouse over the shell button opens it after a moment, and keyboard focus
/// opens it at once. The mouse or the focus leaving keeps it open (#293); `Esc` folds it. A hovered
/// pane never covers the card.
#[test]
fn the_shell_buttons_say_folds_while_the_user_works_in_a_pane() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    const CARD: &str = "document.getElementById('sbtn').classList.contains('long')";
    // Folded, the say keeps to one line, with each kind of markdown block in it.
    const FOLDED: &str = "!document.getElementById('sbtn').classList.contains('long') \
         && document.querySelector('#sbtn .said').checkVisibility() \
         && document.querySelector('#sbtn .said').getBoundingClientRect().height < 24";
    let xy = |v: Value| (v[0].as_f64().unwrap_or(0.0), v[1].as_f64().unwrap_or(0.0));
    let say = format!(
        "{}\n\n- One item.\n  - A nested one.\n- # A heading in an item.\n\n> > # A heading in a nested quote.\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n\
         ```rust\nfn x() {{}}\nlet y = 1;\n```\n\n> [!NOTE]\n> A callout.\n\n\
         Line one  \nline two\n\n# Heading\n\n---\n\nEnd.\n",
        "A long say about the change. ".repeat(6)
    );
    r.drive(&["say", &say]);
    let card = xy(c.until(
        &mut r,
        "the card",
        &format!(
            "{CARD} && (b => [b.x + b.width / 2, b.y + 8])(document.getElementById('sbtn').getBoundingClientRect())"
        ),
    ));
    let pane = xy(c.until(
        &mut r,
        "a point on the pane",
        "(b => [b.x + 40, b.y + 60])(document.getElementById('p1').getBoundingClientRect())",
    ));
    c.hover(pane.0, pane.1);
    c.until(
        &mut r,
        "the card over the hovered pane",
        &format!(
            "document.getElementById('p1').matches(':hover') \
             && !!document.elementFromPoint({}, {})?.closest('#sbtn')",
            card.0, card.1
        ),
    );
    c.click(pane.0, pane.1);
    c.until(&mut r, "the folded say", FOLDED);
    let button = xy(c.until(
        &mut r,
        "the shell button",
        "(b => [b.x + b.width / 2, b.y + b.height / 2])(document.getElementById('sbtn').getBoundingClientRect())",
    ));
    c.hover(button.0, button.1);
    c.until(&mut r, "the card on a mouse over", CARD);
    c.hover(pane.0, pane.1);
    c.until(
        &mut r,
        "the card after the mouse leaves",
        &format!("document.getElementById('p1').matches(':hover') && {CARD}"),
    );
    // A click anywhere outside the shell button folds the say, such as on the hint line.
    let hint = xy(c.until(
        &mut r,
        "a point on the hint line",
        "(b => [b.x + 4, b.y + b.height / 2])(document.getElementById('hint').getBoundingClientRect())",
    ));
    c.click(hint.0, hint.1);
    c.until(&mut r, "the folded say again", FOLDED);
    c.eval("document.getElementById('sbtn').focus()")
        .map_err(anyhow::Error::msg)?;
    c.until(&mut r, "the card on focus", CARD);
    c.press(TAB);
    c.until(
        &mut r,
        "the card after the focus leaves",
        &format!("document.activeElement !== document.getElementById('sbtn') && {CARD}"),
    );
    c.eval("document.getElementById('sbtn').focus()")
        .map_err(anyhow::Error::msg)?;
    c.until(&mut r, "the card on focus again", CARD);
    c.press(ESCAPE);
    c.until(
        &mut r,
        "the say folded on Esc",
        &format!("{FOLDED} && layout.focus === 1"),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #275: a click in an HTML file pane's page folds the shell button's say. The page's frame sends
/// its click as a message, which the window's `pointerdown` doesn't see.
#[test]
fn a_click_in_an_html_page_folds_the_shell_buttons_say() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    let page = dir.path().join("page.html");
    std::fs::write(&page, "<p>hi</p>\n")?;
    assert_eq!(r.drive(&["open", &page.to_string_lossy()]), "1");
    // The page's script posts its marks once the page loads and Laura's state comes.
    c.until(
        &mut r,
        "the page loaded",
        "document.getElementById('p1')?.marks",
    );
    r.drive(&["say", &"A long say about the change. ".repeat(6)]);
    c.until(
        &mut r,
        "the card",
        "document.getElementById('sbtn').classList.contains('long')",
    );
    // A layout from before the page's size (`--cols`) moves the page from under the click, which
    // then lands on the pane and folds the say through the window's `pointerdown`.
    let at = c.until(
        &mut r,
        "a point on the page, at the page's size",
        "(p => { const f = document.querySelector('#p1 iframe'), b = f?.getBoundingClientRect(); \
           return p?.x + p?.w === +document.documentElement.style.getPropertyValue('--cols') \
             && document.elementFromPoint(b.x + 20, b.y + 20) === f && [b.x + 20, b.y + 20]; \
         })(layout.panes.find(p => p.id === 1))",
    );
    c.hover(at[0].as_f64().unwrap_or(0.0), at[1].as_f64().unwrap_or(0.0));
    c.click(at[0].as_f64().unwrap_or(0.0), at[1].as_f64().unwrap_or(0.0));
    c.until(
        &mut r,
        "the folded say",
        "!document.getElementById('sbtn').classList.contains('long') \
         && document.querySelector('#sbtn .said').checkVisibility()",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The centre of the History's first row, once the drawer shows the History.
const ROW_AT: &str = "layout.drawer_view === 'history' && !acts.length && (() => { \
    const b = document.querySelector('#p0 .te.hr[data-i=\"0\"]')?.getBoundingClientRect(); \
    return b?.width && [b.x + b.width / 2, b.y + b.height / 2]; })()";

/// A click on a History row shows its command again: its pane takes the focus, which closes the
/// drawer, and `` Ctrl+` `` opens the drawer on the History again, with no say on the shell button.
/// A row whose file is gone shows its notice in the drawer.
#[test]
fn a_click_on_a_history_row_shows_its_command_again() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    let a = dir.path().join("a.md");
    std::fs::write(&a, "# A\n\none\n")?;
    let a = a.to_string_lossy().into_owned();
    r.drive(&["open", &a, "--no-focus"]);
    r.drive(&["close", "1"]);
    c.until(&mut r, "the shell", "layout.focus === 0 && !acts.length");
    c.press(CTRL_PERIOD);
    let at = c.until(&mut r, "the open row", ROW_AT);
    c.click(at[0].as_f64().unwrap_or(0.0), at[1].as_f64().unwrap_or(0.0));
    c.until(
        &mut r,
        "a.md focused, the drawer closed",
        "layout.focus === 2 && !acts.length && !document.getElementById('p0').classList.contains('open')",
    );
    c.press(CTRL_BACKQUOTE);
    c.until(
        &mut r,
        "the drawer on the History",
        "layout.focus === 0 && layout.drawer_view === 'history' && !acts.length \
         && document.getElementById('p0').classList.contains('open')",
    );
    r.drive(&["close", "2"]);
    std::fs::remove_file(&a)?;
    let at = c.until(&mut r, "the open row", ROW_AT);
    c.click(at[0].as_f64().unwrap_or(0.0), at[1].as_f64().unwrap_or(0.0));
    c.until(
        &mut r,
        "the notice in the drawer",
        "document.querySelector('#p0 #notice.on')?.textContent.endsWith('a.md no longer exists.')",
    );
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

/// A click on the shell button while it shows a say opens the drawer on the shell, where the user
/// answers, though the drawer last showed the History.
#[test]
fn a_click_on_the_shell_buttons_say_opens_the_drawer_on_the_shell() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.until(&mut r, "the shell", "layout.focus === 0 && !acts.length");
    c.press(CTRL_PERIOD);
    c.until(
        &mut r,
        "the History",
        "layout.drawer_view === 'history' && !acts.length",
    );
    let _dir = file_focused(&mut r, &c)?;
    r.drive(&["say", "Run the tests?"]);
    let at = c.until(
        &mut r,
        "the say on the shell button",
        "layout.said && !acts.length && document.querySelector('#sbtn .said').checkVisibility() \
         && (b => [b.x + b.width / 2, b.y + b.height / 2])(document.getElementById('sbtn').getBoundingClientRect())",
    );
    c.click(at[0].as_f64().unwrap_or(0.0), at[1].as_f64().unwrap_or(0.0));
    c.until(
        &mut r,
        "the drawer on the shell",
        "layout.focus === 0 && layout.drawer_view === 'shell' && !acts.length \
         && document.getElementById('p0').classList.contains('open')",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The History's first row keeps its time on one line in a 12-hour clock: the time fits its column,
/// and in a narrow window the long target ends in `…` instead.
#[test]
fn a_history_rows_time_stays_on_one_line() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.set_locale("en-US");
    let dir = tempfile::tempdir()?;
    let a = dir.path().join(format!("{}.md", "long-name-".repeat(12)));
    std::fs::write(&a, "# A\n")?;
    r.drive(&["open", &a.to_string_lossy(), "--no-focus"]);
    c.until(&mut r, "the shell", "layout.focus === 0 && !acts.length");
    c.press(CTRL_PERIOD);
    // Row `i`'s time ends in `clock`, on one line in its column. A text takes one rect for each line;
    // a target that doesn't wrap overflows its column.
    let one_line = |i: u32, clock: &str| {
        format!(
            "layout.drawer_view === 'history' && !acts.length && (row => {{ \
            if (!row) return false; \
            const lines = el => {{ const g = document.createRange(); g.selectNodeContents(el.firstChild); \
                return g.getClientRects().length; }}; \
            const tm = row.querySelector('.tm'), tg = row.querySelector('.tg'); \
            return {clock}.test(tm.textContent) && lines(tm) === 1 && tm.scrollWidth <= tm.clientWidth \
                && tg.scrollWidth > tg.clientWidth; \
            }})(document.querySelector('#p0 .te.hr[data-i=\"{i}\"]'))"
        )
    };
    c.until(&mut r, "the time on one line", &one_line(0, "/[AP]M$/"));
    c.resize(420, 800);
    c.until(
        &mut r,
        "the time on one line, narrow",
        &one_line(0, "/[AP]M$/"),
    );
    // A clock that is wider than "12:59 PM" widens the time column.
    c.set_locale("en-CA");
    let b = dir.path().join(format!("{}.md", "other-name-".repeat(12)));
    std::fs::write(&b, "# B\n")?;
    r.drive(&["open", &b.to_string_lossy(), "--no-focus"]);
    c.until(
        &mut r,
        "the en-CA time on one line",
        &one_line(1, "/[ap]\\.m\\.$/"),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// `Tab` from the History's list focuses a row that a click shows again, and `Enter` on the row
/// shows its command again.
#[test]
fn enter_on_a_focused_history_row_shows_its_command_again() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    let a = dir.path().join("a.md");
    std::fs::write(&a, "# A\n\none\n")?;
    r.drive(&["open", &a.to_string_lossy(), "--no-focus"]);
    c.until(
        &mut r,
        "the open row",
        "layout.focus === 0 && !acts.length && !!document.querySelector('#p0 .te.hr[data-i]')",
    );
    c.press(CTRL_PERIOD);
    c.until(
        &mut r,
        "the History's list focused",
        "layout.drawer_view === 'history' && !acts.length \
         && document.activeElement === document.querySelector('#p0 .history .list')",
    );
    c.press(TAB);
    c.until(
        &mut r,
        "the open row focused",
        "document.activeElement.matches('#p0 .te.hr[data-i]')",
    );
    c.press(ENTER);
    c.until(&mut r, "a.md focused", "layout.focus === 1 && !acts.length");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A mode takes `Enter` before a focused History row: under the quit question, `Enter` closes the
/// question and shows no command again.
#[test]
fn the_quit_question_takes_enter_from_a_focused_history_row() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    let a = dir.path().join("a.md");
    std::fs::write(&a, "# A\n\none\n")?;
    r.drive(&["open", &a.to_string_lossy(), "--no-focus"]);
    c.until(
        &mut r,
        "the open row",
        "layout.focus === 0 && !acts.length && !!document.querySelector('#p0 .te.hr[data-i]')",
    );
    c.press(CTRL_PERIOD);
    c.until(
        &mut r,
        "the History's list focused",
        "layout.drawer_view === 'history' && !acts.length \
         && document.activeElement === document.querySelector('#p0 .history .list')",
    );
    c.press(TAB);
    c.until(
        &mut r,
        "the open row focused",
        "document.activeElement.matches('#p0 .te.hr[data-i]')",
    );
    c.press(CTRL_Q);
    c.until(
        &mut r,
        "the quit question",
        &format!("{QUIT} && !acts.length"),
    );
    c.press(ENTER);
    c.until(
        &mut r,
        "the quit question closes, the shell keeps the focus",
        &format!("!({QUIT}) && !acts.length && layout.focus === 0"),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A view that opens after the agent's say shows the say in the History and in the shell button.
/// A screen reader reads only a say that comes while the page is open.
#[test]
fn a_view_that_opens_after_a_say_shows_it() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.drive(&["say", "said before the view"]);
    let c = Client::open(&mut r, &path);
    c.until(
        &mut r,
        "the say in the History, not read out",
        "document.querySelector('#p0 .history .te.say')?.textContent.includes('said before the view') \
         && document.getElementById('saylive').textContent === ''",
    );
    r.drive(&["say", "said after"]);
    c.until(
        &mut r,
        "the new say read out",
        "document.getElementById('saylive').textContent.includes('said after')",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A click on a markdown link in a say opens its file, from the folder Laura started in (the
/// crate, the rig's folder).
#[test]
fn a_link_in_a_say_opens_its_file() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    r.drive(&["say", "Read [the CLI](docs/cli.md#commands)"]);
    c.until(
        &mut r,
        "the say's row",
        "!!document.querySelector('#p0 .history a[data-href]') && layout.focus === 0 && !acts.length",
    );
    // The say minimized the drawer (#293): the first `Ctrl+.` opens it on the shell, the second
    // shows the History.
    c.press(CTRL_PERIOD);
    c.until(
        &mut r,
        "the open drawer",
        "layout.drawer_open && !acts.length",
    );
    c.press(CTRL_PERIOD);
    let at = c.until(
        &mut r,
        "the say's link",
        "(() => { \
           const b = document.querySelector('#p0 .history a[data-href]')?.getBoundingClientRect(); \
           return b?.width && [b.x + b.width / 2, b.y + b.height / 2]; })()",
    );
    c.click(at[0].as_f64().unwrap_or(0.0), at[1].as_f64().unwrap_or(0.0));
    c.until(
        &mut r,
        "cli.md in a focused file pane",
        "layout.panes.some(p => p.id === layout.focus && p.kind === 'file' && p.name === 'cli.md')",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// `Enter` under the help closes the help over the History, and writes nothing into the shell.
#[test]
fn enter_under_the_help_closes_the_help() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.until(&mut r, "the shell", "layout.focus === 0 && !acts.length");
    c.press(CTRL_PERIOD);
    c.until(
        &mut r,
        "the History's focus",
        "layout.drawer_view === 'history' && !acts.length && document.activeElement === document.querySelector('#p0 .history .list')",
    );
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
    assert_eq!(
        c.eval("layout.drawer_view"),
        Ok(json!("history")),
        "Enter flipped the drawer"
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

#[test]
fn the_shell_button_focuses_the_shell() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = into_the_shell(&mut r, &c, |_| {
        c.eval("document.getElementById('sbtn').click()").unwrap();
    })?;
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
    // The drawer's few rows scroll the block's first line off Laura's screen, not off xterm's.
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
    c.until(
        &mut r,
        "the History's review row counts one thread",
        "document.querySelector('#p0 .history .te.review')?.textContent.includes('1 thread')",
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
    let c = Client::open(&mut r, &path);
    // A layout from before the page's size (`--cols`) moves the name from under the click.
    let at = c.until(
        &mut r,
        "pane 1's name, at the page's size",
        &format!(
            "layout.focus === 2 && !acts.length && {AT_COLS} && (() => {{ \
               const n = document.querySelector('#p1 .head .name'), b = n?.getBoundingClientRect(); \
               return b?.width && n.contains(document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2)) \
                 && [b.x + b.width / 2, b.y + b.height / 2]; }})()"
        ),
    );
    let (x, y) = (at[0].as_f64().unwrap_or(0.0), at[1].as_f64().unwrap_or(0.0));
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
    // With the shell in the drawer, a click on the name copies the path, and the shell keeps the
    // focus, so the user can paste the path into the chat.
    c.eval("getSelection().removeAllRanges(); window.writes = []; window.settled = false")
        .map_err(anyhow::Error::msg)?;
    c.press(CTRL_BACKQUOTE);
    c.until(
        &mut r,
        "the shell in the open drawer",
        "layout.focus === 0 && layout.drawer_open && !acts.length",
    );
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
            "[layout.focus, layout.drawer_open, !!document.activeElement.closest('#p0 .term'), \
              JSON.stringify(window.writes) === JSON.stringify([layout.panes.find(p => p.id === 1).path])]"
        ),
        Ok(json!([0, true, true, true]))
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

/// A click in the History during a wait with no say keeps the wait: only the shell's own view ends it.
#[test]
fn a_click_in_the_history_keeps_the_wait() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    if !cfg!(unix) {
        return Ok(()); // the shell rings the bell only on unix, as in `ring`
    }
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.until(
        &mut r,
        "the shell",
        "layout.drawer_view === 'shell' && !acts.length && !!document.activeElement.closest('#p0 .term')",
    );
    // No say came, so the bell begins a wait with no say.
    c.type_text("printf '\\007'");
    c.press(ENTER);
    c.until(
        &mut r,
        "the wait with no say",
        "layout.waiting && layout.unsaid && layout.drawer_view === 'shell'",
    );
    c.press(CTRL_PERIOD);
    let at = c.until(
        &mut r,
        "the History",
        "layout.drawer_view === 'history' && !acts.length && (() => { \
           const b = document.querySelector('#p0 .history').getBoundingClientRect(); \
           return b.width && [b.x + b.width / 2, b.y + b.height / 2]; })()",
    );
    c.click(at[0].as_f64().unwrap_or(0.0), at[1].as_f64().unwrap_or(0.0));
    // A round trip after the click's `seen`, if any.
    c.press(CTRL_PERIOD);
    c.until(
        &mut r,
        "the shell again",
        "layout.drawer_view === 'shell' && !acts.length",
    );
    assert!(r.tab.waiting(), "the wait");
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

/// In a window `h` px high, once the shell's rows match `rows` (`>= 18`): the shell's rows, the
/// drawer's height and the workspace's height.
fn drawer_at(h: u32, rows: &str) -> String {
    format!(
        "innerHeight === {h} && terms.get(0).rows {rows} && [terms.get(0).rows, \
         document.getElementById('p0').offsetHeight, document.getElementById('ws').clientHeight]"
    )
}

/// #213: with no saved height, the shell starts in the drawer over the start canvas. The drawer
/// shows 18 rows of the shell, which hold an agent CLI's start screen, within 54% of the workspace.
/// In a laptop-high window (780 px), 54% holds fewer rows. `Ctrl+`` minimizes the drawer and opens
/// it again (#289), and the help shows *Get started*'s steps.
#[test]
fn the_shell_starts_in_the_drawer_over_the_canvas() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    // The shared home can hold another test's inline review, so either canvas can show.
    c.until(
        &mut r,
        "the canvas's text",
        "!document.getElementById('canvas').hidden && document.getElementById('canvas').innerText\
         .includes({start: 'Welcome to Laura', glance: 'Open as a pane', calm: 'Ask your agent'}[layout.canvas])",
    );
    let share = |at: &Value| at[1].as_f64().unwrap_or(0.0) / at[2].as_f64().unwrap_or(1.0);
    c.resize(1280, 1100);
    let tall = c.until(&mut r, "18 rows", &drawer_at(1100, ">= 18"));
    assert!(share(&tall) < 0.54, "{tall}");
    c.resize(1280, 780);
    let laptop = c.until(&mut r, "the 54% cap", &drawer_at(780, "< 18"));
    assert!((share(&laptop) - 0.54).abs() < 0.01, "{laptop}");
    c.press(CTRL_BACKQUOTE);
    c.until(
        &mut r,
        "the minimized drawer",
        "layout.focus === 0 && !acts.length && !document.getElementById('p0').classList.contains('open')",
    );
    c.press(CTRL_BACKQUOTE);
    c.until(
        &mut r,
        "the open drawer",
        "layout.focus === 0 && !acts.length && document.getElementById('p0').classList.contains('open')",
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

/// #293: beside a pane, a say minimizes the drawer while the shell has the focus, so the shell
/// button shows the say. The shell keeps the keystrokes: the first letter opens the drawer. `Esc`
/// never reaches the shell: the first folds the say's card, the next opens the drawer.
#[test]
fn a_say_minimizes_the_drawer_beside_a_pane() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    c.press(F12);
    c.until(
        &mut r,
        "the open drawer",
        "layout.focus === 0 && layout.drawer_open && !acts.length \
         && document.getElementById('p0').classList.contains('open')",
    );
    r.drive(&["say", "beside-say"]);
    c.until(
        &mut r,
        "the say on the shell button",
        "!layout.drawer_open && !acts.length \
         && !document.getElementById('p0').classList.contains('open') \
         && document.querySelector('#sbtn .said').checkVisibility() \
         && document.querySelector('#sbtn .said').textContent.includes('beside-say') \
         && !!document.activeElement.closest('#p0 .term')",
    );
    c.type_text("echo said-key");
    c.press(ENTER);
    c.until(
        &mut r,
        "the open drawer and the echo",
        &format!(
            "layout.drawer_open && document.getElementById('p0').classList.contains('open') \
             && {SHELL_LINES}.some(l => l.trim() === 'said-key')"
        ),
    );
    // Off the lock, which gives the shell every keystroke, `Esc` too.
    c.press(F12);
    c.until(
        &mut r,
        "the pane after the lock",
        "layout.focus === 1 && !acts.length",
    );
    c.press(CTRL_BACKQUOTE);
    c.until(
        &mut r,
        "the shell in the open drawer",
        "layout.focus === 0 && layout.drawer_open && !acts.length",
    );
    r.drive(&["say", &"A long second say about the change. ".repeat(4)]);
    c.until(
        &mut r,
        "the say's card on the shell button",
        "!layout.drawer_open && !acts.length \
         && !document.getElementById('p0').classList.contains('open') \
         && document.getElementById('sbtn').classList.contains('long') \
         && document.querySelector('#sbtn .said').textContent.includes('second say') \
         && !!document.activeElement.closest('#p0 .term')",
    );
    // A byte to the shell opens the drawer: while the drawer stays minimized, no `Esc` reached the
    // shell.
    c.press(ESCAPE);
    c.until(
        &mut r,
        "the folded say on Esc",
        "!document.getElementById('sbtn').classList.contains('long') \
         && !layout.drawer_open && layout.said && !acts.length",
    );
    c.press(ESCAPE);
    c.until(
        &mut r,
        "the open drawer on Esc",
        "layout.drawer_open && layout.said && !acts.length \
         && document.getElementById('p0').classList.contains('open')",
    );
    assert_eq!(c.errors(), json!([]), "{}", c.events());
    Ok(())
}

/// #289, #293: over the canvas, a say minimizes the drawer to the shell button, which shows the say.
/// The shell keeps the keystrokes: the first letter opens the drawer and reaches the shell.
#[test]
fn a_minimized_drawer_shows_the_say_and_opens_on_a_keystroke() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.until(
        &mut r,
        "the canvas",
        "!document.getElementById('canvas').hidden",
    );
    r.drive(&["say", "minimized-say"]);
    c.until(
        &mut r,
        "the say on the shell button",
        concat!(
            "!layout.drawer_open && !acts.length",
            " && !document.getElementById('p0').checkVisibility({opacityProperty: true})",
            " && document.querySelector('#sbtn .said').textContent.includes('minimized-say')",
            " && document.getElementById('sbtn').dataset.tip.startsWith('Show the drawer')",
            " && !!document.activeElement.closest('#p0 .term')"
        ),
    );
    c.type_text("echo minimized");
    c.press(ENTER);
    c.until(
        &mut r,
        "the open drawer and the echo",
        &format!(
            "layout.drawer_open && document.getElementById('p0').classList.contains('open') \
             && {SHELL_LINES}.some(l => l.trim() === 'minimized')"
        ),
    );
    // Enter on the keyboard-focused shell button minimizes and opens the drawer, and the shell
    // keeps the keystrokes.
    c.eval("document.getElementById('sbtn').focus()")
        .map_err(anyhow::Error::msg)?;
    c.press(ENTER);
    c.until(
        &mut r,
        "the minimized drawer from the button",
        "!layout.drawer_open && !acts.length && !!document.activeElement.closest('#p0 .term')",
    );
    c.eval("document.getElementById('sbtn').focus()")
        .map_err(anyhow::Error::msg)?;
    c.press(ENTER);
    c.until(
        &mut r,
        "the open drawer from the button",
        "layout.drawer_open && !acts.length && !!document.activeElement.closest('#p0 .term')",
    );
    c.type_text("echo button");
    c.press(ENTER);
    c.until(
        &mut r,
        "the echo from the button",
        &format!("{SHELL_LINES}.some(l => l.trim() === 'button')"),
    );
    // On the History, the History's list has the keystrokes: a keystroke there opens the drawer too.
    c.press(CTRL_PERIOD);
    c.until(
        &mut r,
        "the History",
        "layout.drawer_view === 'history' && !acts.length",
    );
    c.press(CTRL_BACKQUOTE);
    c.until(
        &mut r,
        "the minimized History",
        "!layout.drawer_open && !acts.length \
         && document.activeElement === document.querySelector('#p0 .history .list')",
    );
    c.press(N);
    c.until(
        &mut r,
        "the open History",
        "layout.drawer_open && layout.drawer_view === 'history' && !acts.length",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #297: the open say's card has a Reply field. The field keeps the pane's keystrokes, `Enter`
/// writes the reply into the shell under a block that names the say (#328) and opens the drawer on
/// it, and a folded say hides the field.
#[test]
fn the_reply_field_answers_a_say() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = Rig::cat("cat")?;
    r.tab.agent = true;
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    r.drive(&["say", "Run the tests?"]);
    let xy = |v: Value| (v[0].as_f64().unwrap_or(0.0), v[1].as_f64().unwrap_or(0.0));
    let field = xy(c.until(
        &mut r,
        "the Reply field on the say's card",
        "layout.said && layout.focus === 1 && !acts.length \
         && document.getElementById('reply').checkVisibility() \
         && (b => [b.x + 20, b.y + b.height / 2])(document.getElementById('reply').getBoundingClientRect())",
    ));
    c.click(field.0, field.1);
    c.until(
        &mut r,
        "the field's focus and hint",
        "document.activeElement?.id === 'reply' \
         && document.getElementById('hint').textContent.includes('fold the say')",
    );
    // `x` closes a focused file pane, but the field keeps it.
    c.type_text("x yes");
    c.press(ENTER);
    c.until(
        &mut r,
        "the reply in the shell and the open drawer",
        &format!(
            "layout.drawer_open && layout.focus === 0 && layout.drawer_view === 'shell' && !acts.length \
             && document.getElementById('reply').value === '' \
             && {SHELL_LINES}.some(l => l.includes('x yes')) \
             && {SHELL_LINES}.some(l => l.includes('[laura reply · re: \"Run the tests?\"]'))"
        ),
    );
    assert!(r.tab.panels.contains_key(&1), "the pane stays open");
    // A second `Enter` before Laura's answer sends nothing: the rig answers no act until `until`.
    // The shell shows the pasted line once for each reply.
    r.drive(&["say", "Once?"]);
    let field = xy(c.until(
        &mut r,
        "the Reply field over the minimized drawer",
        "!layout.drawer_open && layout.said && !acts.length \
         && document.getElementById('reply').checkVisibility() \
         && (b => [b.x + 20, b.y + b.height / 2])(document.getElementById('reply').getBoundingClientRect())",
    ));
    c.click(field.0, field.1);
    c.until(
        &mut r,
        "the field's focus",
        "document.activeElement?.id === 'reply'",
    );
    // On Windows the shell is cmd.exe, which runs each line: `echo` keeps cmd's "is not
    // recognized" line out of the count, and `echo done` gives the marker line.
    c.type_text("echo once-reply");
    c.press(ENTER);
    c.press(ENTER);
    c.until(
        &mut r,
        "the reply in the shell, with the shell's focus",
        &format!(
            "layout.drawer_open && !acts.length && !!document.activeElement.closest('#p0 .term') \
             && {SHELL_LINES}.some(l => l.includes('echo once-reply'))"
        ),
    );
    c.type_text("echo done");
    c.press(ENTER);
    let lines = c.until(
        &mut r,
        "the shell's next line",
        &format!(
            "{SHELL_LINES}.some(l => l.trim().endsWith('echo done')) \
             && {SHELL_LINES}.filter(l => l.includes('echo once-reply')).length"
        ),
    );
    assert_eq!(lines, json!(1), "Laura writes the reply once");
    r.drive(&["say", "Again?"]);
    c.until(
        &mut r,
        "the say's card over the minimized drawer",
        "!layout.drawer_open && layout.said && !acts.length \
         && document.getElementById('reply').checkVisibility()",
    );
    c.press(ESCAPE);
    c.until(
        &mut r,
        "the folded say, with no field",
        "!document.getElementById('sbtn').classList.contains('long') \
         && document.querySelector('#sbtn .said').checkVisibility() \
         && !document.getElementById('reply').checkVisibility()",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #297: `Esc` in the Reply field folds the say and gives the keystrokes back to the focused
/// pane, here the shell under the minimized drawer.
#[test]
fn esc_in_the_reply_field_gives_the_keystrokes_back() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.until(
        &mut r,
        "the canvas",
        "!document.getElementById('canvas').hidden",
    );
    r.drive(&["say", "Reply or not?"]);
    let xy = |v: Value| (v[0].as_f64().unwrap_or(0.0), v[1].as_f64().unwrap_or(0.0));
    let field = xy(c.until(
        &mut r,
        "the Reply field over the minimized drawer",
        "!layout.drawer_open && layout.said && !acts.length \
         && document.getElementById('reply').checkVisibility() \
         && (b => [b.x + 20, b.y + b.height / 2])(document.getElementById('reply').getBoundingClientRect())",
    ));
    c.click(field.0, field.1);
    c.until(
        &mut r,
        "the field's focus",
        "document.activeElement?.id === 'reply'",
    );
    c.type_text("never mind");
    c.press(ESCAPE);
    c.until(
        &mut r,
        "the folded say and the shell's focus",
        "!document.getElementById('reply').checkVisibility() && !acts.length \
         && !!document.activeElement.closest('#p0 .term')",
    );
    c.type_text("echo back");
    c.press(ENTER);
    c.until(
        &mut r,
        "the open drawer and the echo",
        &format!(
            "layout.drawer_open && {SHELL_LINES}.some(l => l.trim() === 'back') \
             && !{SHELL_LINES}.some(l => l.includes('never mind'))"
        ),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #325: while the shell is a pane, the shell button stays on the bottom line and shows a say, and
/// a click on it goes to the shell, then back to the panes. While the shell has the focus, the say
/// and its Reply field hide, as in the open drawer.
#[test]
fn the_shell_button_shows_a_say_while_the_shell_is_a_pane() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.eval("document.querySelector('#p0 [data-act=dock]').click()")
        .map_err(anyhow::Error::msg)?;
    c.until(
        &mut r,
        "the docked shell",
        "!layout.panes.find(p => p.id === 0).drawer && !acts.length",
    );
    let _dir = file_focused(&mut r, &c)?;
    r.drive(&["say", "pane-say"]);
    let at = c.until(
        &mut r,
        "the say on the shell button",
        "document.querySelector('#sbtn .said').checkVisibility() \
         && document.querySelector('#sbtn .said').textContent.includes('pane-say') \
         && document.getElementById('sbtn').dataset.tip.startsWith('Go to the shell') \
         && (b => [b.x + b.width / 2, b.y + b.height / 2])(document.getElementById('sbtn').getBoundingClientRect())",
    );
    let xy = |v: &Value| (v[0].as_f64().unwrap_or(0.0), v[1].as_f64().unwrap_or(0.0));
    let (x, y) = xy(&at);
    c.click(x, y);
    let at = c.until(
        &mut r,
        "the docked shell's focus",
        "layout.focus === 0 && !acts.length \
         && document.getElementById('sbtn').dataset.tip.startsWith('Back to the panes') \
         && !document.querySelector('#sbtn .said').checkVisibility() \
         && !document.querySelector('#sayc .reply').checkVisibility() \
         && (b => [b.x + b.width / 2, b.y + b.height / 2])(document.getElementById('sbtn').getBoundingClientRect())",
    );
    let (x, y) = xy(&at);
    c.click(x, y);
    c.until(
        &mut r,
        "the file pane again",
        "layout.focus === 1 && !acts.length \
         && document.querySelector('#sbtn .said').checkVisibility() \
         && document.querySelector('#sbtn .said').textContent.includes('pane-say')",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #325: `Ctrl+`` from the Reply field to the docked shell hides the field, and the shell takes the
/// keystrokes, as from the field to the open drawer.
#[test]
fn the_docked_shell_takes_the_focus_from_the_reply_field() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.eval("document.querySelector('#p0 [data-act=dock]').click()")
        .map_err(anyhow::Error::msg)?;
    c.until(
        &mut r,
        "the docked shell",
        "!layout.panes.find(p => p.id === 0).drawer && !acts.length",
    );
    let _dir = file_focused(&mut r, &c)?;
    r.drive(&["say", "dock-reply"]);
    let xy = |v: Value| (v[0].as_f64().unwrap_or(0.0), v[1].as_f64().unwrap_or(0.0));
    let field = xy(c.until(
        &mut r,
        "the Reply field beside the docked shell",
        "layout.said && layout.focus === 1 && !acts.length \
         && document.getElementById('reply').checkVisibility() \
         && (b => [b.x + 20, b.y + b.height / 2])(document.getElementById('reply').getBoundingClientRect())",
    ));
    c.click(field.0, field.1);
    c.until(
        &mut r,
        "the field's focus",
        "document.activeElement?.id === 'reply'",
    );
    c.press(CTRL_BACKQUOTE);
    c.until(
        &mut r,
        "the docked shell's focus, with no field",
        "layout.focus === 0 && !acts.length \
         && !document.getElementById('reply').checkVisibility() \
         && !!document.activeElement.closest('#p0 .term')",
    );
    c.type_text("echo at-shell");
    c.press(ENTER);
    c.until(
        &mut r,
        "the echo in the shell",
        &format!("{SHELL_LINES}.some(l => l.includes('echo at-shell'))"),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #325: beside the start canvas, the docked shell holds the focus, and the shell button hides: it
/// has no pane to go back to. The agent's pane takes the canvas's place, and the button shows again.
/// When the canvas comes back, the say's card hides with the button.
#[test]
fn the_shell_button_hides_beside_the_docked_shell_over_the_canvas() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.until(&mut r, "the start canvas", "layout.canvas");
    c.eval("document.querySelector('#p0 [data-act=dock]').click()")
        .map_err(anyhow::Error::msg)?;
    c.until(
        &mut r,
        "the docked shell over the canvas, with no shell button",
        "layout.canvas && layout.focus === 0 && !acts.length \
         && !layout.panes.find(p => p.id === 0).drawer \
         && !document.getElementById('sbtn').checkVisibility()",
    );
    let _dir = file_focused(&mut r, &c)?;
    c.until(
        &mut r,
        "the shell button beside the agent's pane",
        "!layout.canvas && document.getElementById('sbtn').checkVisibility()",
    );
    r.drive(&["say", "dock-card"]);
    c.until(
        &mut r,
        "the say's card beside the agent's pane",
        "layout.said && layout.focus === 1 && !acts.length \
         && document.getElementById('reply').checkVisibility()",
    );
    r.drive(&["close", "--all"]);
    c.until(
        &mut r,
        "the canvas, with no shell button and no card",
        "layout.canvas && layout.focus === 0 && !acts.length \
         && !document.getElementById('sbtn').checkVisibility() \
         && !document.getElementById('reply').checkVisibility() \
         && !document.querySelector('#sayc .long')",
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
    // The center of the canvas's visible heading, which the drawer doesn't cover.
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

/// #213: a drawer step while the web app reconnects keeps its height. Until the new connection's
/// layout, the old layout's start height must not take the drawer back.
#[test]
fn a_drawer_step_holds_while_the_web_app_reconnects() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    c.resize(1280, 1100);
    c.until(&mut r, "the start height", &drawer_at(1100, ">= 18"));
    let drawer = "parseFloat(document.getElementById('ws').style.getPropertyValue('--drawer'))";
    let shown = c
        .eval(&format!("Math.round({drawer})"))
        .map_err(anyhow::Error::msg)?;
    // Laura is out of reach, as in a network outage: the reconnect's socket never opens, so a slow
    // runner can't reach the new connection before the check. `close` puts the socket in CLOSING.
    c.eval("WebSocket = function () { return { readyState: 0 }; }; ws.close()")
        .map_err(anyhow::Error::msg)?;
    c.press(CTRL_SHIFT_UP);
    // A turn of the shell's `ResizeObserver`.
    let after = c
        .eval(&format!(
            "new Promise(r => setTimeout(() => r({drawer}), 100))"
        ))
        .map_err(anyhow::Error::msg)?;
    assert_eq!(
        after.as_f64(),
        shown.as_f64().map(|h| h + 5.0),
        "{shown} → {after}"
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
/// pane: from the Reply field, where `Shift+Enter` adds a line, the comment box and the review body.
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
            "layout.focus === 1 && !layout.drawer_open && !acts.length \
             && {SHELL_LINES}.some(l => l.includes('{what}'))"
        )
    };
    hook(&mut r, "Stop");
    r.drive(&["say", "Run the tests?"]);
    let xy = |v: Value| (v[0].as_f64().unwrap_or(0.0), v[1].as_f64().unwrap_or(0.0));
    let field = xy(c.until(
        &mut r,
        "the Reply field, with Ctrl+Enter",
        "layout.stay && layout.said && layout.focus === 1 && !acts.length \
         && document.querySelector('#sayc .stay').checkVisibility() \
         && !document.querySelector('#sayc .nostay').checkVisibility() \
         && (b => [b.x + 20, b.y + b.height / 2])(document.getElementById('reply').getBoundingClientRect())",
    ));
    c.click(field.0, field.1);
    c.until(
        &mut r,
        "the field's focus and hint",
        "document.activeElement?.id === 'reply' \
         && document.getElementById('hint').textContent.includes('Ctrl+Enterquiet send') \
         && document.querySelector('#sayc .stay').textContent.startsWith('Ctrl+Enter Quiet send')",
    );
    let one = c.until(
        &mut r,
        "the field's height",
        "document.getElementById('reply').offsetHeight",
    );
    c.type_text("stay-one");
    c.press(SHIFT_ENTER);
    c.type_text("stay-two");
    c.until(
        &mut r,
        "two lines in a taller field",
        &format!(
            "document.getElementById('reply').value === 'stay-one\\nstay-two' \
             && document.getElementById('reply').offsetHeight > {one}"
        ),
    );
    c.press(CTRL_ENTER);
    c.until(
        &mut r,
        "the reply in the shell, with the pane's focus",
        &format!(
            "{} && document.activeElement?.id !== 'reply' \
             && document.getElementById('reply').value === ''",
            stayed("stay-two")
        ),
    );
    hook(&mut r, "UserPromptSubmit");
    c.until(
        &mut r,
        "Working…",
        "document.getElementById('sbtn').innerText.replace(/\\s+/g, ' ').includes('claude Working...')",
    );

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

/// #375: the Reply field's text takes the field's full width, also in a narrow window, and the
/// field's keystrokes sit under the field's border, as in the comment box. A field of wrapped
/// lines grows with them, with no scrollbar. In a narrow window the two hints stack, each whole, with
/// no bar; in a wide window they share one line, with a bar between `Ctrl+Enter` and `Enter`.
#[test]
fn the_reply_field_shows_its_keystrokes_under_the_text() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let session = format!("client-narrow-{}", std::process::id());
    r.drive(&["ready", "--session", &session, "--agent", "claude"]);
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    let json = json!({"hook_event_name": "Stop", "session_id": session});
    assert!(r.hook(&json.to_string()).status.success());
    c.resize(400, 800);
    r.drive(&["say", "Run the tests?"]);
    let xy = |v: Value| (v[0].as_f64().unwrap_or(0.0), v[1].as_f64().unwrap_or(0.0));
    let field = xy(c.until(
        &mut r,
        "the Reply field, with Ctrl+Enter, at the page's size",
        &format!(
            "layout.stay && layout.said && !acts.length && {AT_COLS} \
             && document.querySelector('#sayc .stay').checkVisibility() \
             && document.querySelector('#sayc .stay').textContent === 'Ctrl+Enter Quiet sendEnter Send and show the shell' \
             && (b => [b.x + 20, b.y + b.height / 2])(document.getElementById('reply').getBoundingClientRect())"
        ),
    ));
    c.click(field.0, field.1);
    c.until(
        &mut r,
        "the field's focus",
        "document.activeElement?.id === 'reply'",
    );
    let long = "Yes, run the whole suite, then the client tests again under load";
    c.type_text(long);
    c.until(
        &mut r,
        "the long reply on the field's width, with no scrollbar, and the two hints under its border, one under the other",
        &format!(
            "document.getElementById('reply').value === '{long}' \
             && (() => {{ const f = document.querySelector('#sayc .reply'), s = getComputedStyle(f), \
                  inner = f.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight), \
                  b = f.getBoundingClientRect(), ta = document.getElementById('reply'), t = ta.getBoundingClientRect(), \
                  k = f.querySelector('.keys').getBoundingClientRect(), \
                  [k1, k2] = [...f.querySelectorAll('.stay kbd')].map(e => e.getBoundingClientRect()), \
                  hs = [...f.querySelectorAll('.stay > span')].map(e => e.getBoundingClientRect()); \
                return t.width >= 0.9 * inner && k.top >= t.bottom \
                  && parseFloat(getComputedStyle(ta).borderBottomWidth) > 0 && s.borderBottomStyle === 'none' \
                  && ta.scrollHeight <= ta.clientHeight \
                  && b.left <= k.left && k.right <= b.right && k.bottom <= b.bottom \
                  && !f.querySelector('.stay .sep').checkVisibility() && k1.bottom <= k2.top \
                  && hs.every(h => h.height < 24 && h.right <= k.right); }})()"
        ),
    );
    c.resize(1280, 800);
    c.until(
        &mut r,
        "the two hints on one line, with the bar between them",
        &format!(
            "{AT_COLS} && (() => {{ const f = document.querySelector('#sayc .reply'), \
                  p = f.querySelector('.stay .sep').getBoundingClientRect(), \
                  [k1, k2] = [...f.querySelectorAll('.stay kbd')].map(e => e.getBoundingClientRect()), \
                  mid = k => (k.top + k.bottom) / 2; \
                return f.querySelector('.stay .sep').checkVisibility() \
                  && k2.top < mid(k1) && mid(k1) < k2.bottom && k1.top < mid(k2) && mid(k2) < k1.bottom \
                  && k1.right <= p.left && p.right <= k2.left; }})()"
        ),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A click that folds the say before Laura answers a two-line reply leaves the Reply field one line
/// tall for the next say, not 0px: a hidden field measures no height.
#[test]
fn a_reply_as_the_say_folds_leaves_the_field_one_line_tall() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let session = format!("client-fold-reply-{}", std::process::id());
    r.drive(&["ready", "--session", &session, "--agent", "claude"]);
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    let json = json!({"hook_event_name": "Stop", "session_id": session});
    assert!(r.hook(&json.to_string()).status.success());
    r.drive(&["say", "Run the tests?"]);
    let xy = |v: &Value| (v[0].as_f64().unwrap_or(0.0), v[1].as_f64().unwrap_or(0.0));
    // The Reply field, and a point on the file pane outside the say's card.
    let at = c.until(
        &mut r,
        "the Reply field and the file pane",
        "layout.stay && layout.said && !acts.length \
         && document.getElementById('reply').checkVisibility() \
         && (([f, p]) => { const x = p.x + p.width / 2, y = p.y + p.height / 2; \
               return !document.elementFromPoint(x, y)?.closest('#sayc') \
                 && [[f.x + 20, f.y + f.height / 2], [x, y]]; \
             })(['reply', 'p1'].map(id => document.getElementById(id).getBoundingClientRect()))",
    );
    let (field, pane) = (xy(&at[0]), xy(&at[1]));
    c.click(field.0, field.1);
    c.until(
        &mut r,
        "the field's focus",
        "document.activeElement?.id === 'reply'",
    );
    c.type_text("echo fold-one");
    c.press(SHIFT_ENTER);
    c.type_text("echo fold-two");
    c.until(
        &mut r,
        "two lines",
        "document.getElementById('reply').value === 'echo fold-one\\necho fold-two'",
    );
    // No wait between: the click folds the say before Laura answers the reply.
    c.press(CTRL_ENTER);
    c.click(pane.0, pane.1);
    c.until(
        &mut r,
        "the reply in the shell, with an empty field",
        &format!(
            "!acts.length && document.getElementById('reply').value === '' \
             && {SHELL_LINES}.some(l => l.includes('fold-two'))"
        ),
    );
    assert!(r.hook(&json.to_string()).status.success());
    r.drive(&["say", "And the docs?"]);
    c.until(
        &mut r,
        "the next say's field, one line tall",
        "document.getElementById('reply').checkVisibility() \
         && document.getElementById('reply').offsetHeight > 0 \
         && document.getElementById('reply').style.height === ''",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The `laura` plugin's hooks tell the shell button the agent's turn: `Working…` while the agent
/// works, the tool's label in its place while a tool runs, and `Waiting for you` after the user's
/// `Esc` in the shell; and, while a permission prompt waits, the say's card reads `Waiting for you`
/// and hides its Reply field, so the user answers in the shell.
#[test]
fn the_shell_button_shows_the_agents_turn() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let session = format!("client-turn-{}", std::process::id());
    r.drive(&["ready", "--session", &session, "--agent", "claude"]);
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    let hook_with = |r: &mut Rig, event: &str, mut fields: Value| {
        fields["hook_event_name"] = json!(event);
        fields["session_id"] = json!(session);
        assert!(r.hook(&fields.to_string()).status.success());
    };
    let hook = |r: &mut Rig, event: &str| hook_with(r, event, json!({}));
    const WORKING: &str = "document.querySelector('#sbtn .wk').checkVisibility() \
         && document.getElementById('sbtn').innerText.replace(/\\s+/g, ' ').includes('claude Working...')";

    hook(&mut r, "UserPromptSubmit");
    c.until(
        &mut r,
        "Working…",
        &format!("layout.turn === 'working' && {WORKING}"),
    );
    // A say during the turn shows beside `Working…`, which stays in the name's row.
    r.drive(&["say", "Still on it"]);
    c.until(
        &mut r,
        "Working… beside the say",
        &format!(
            "{WORKING} && document.querySelector('#sbtn .who .wk').checkVisibility() \
             && document.getElementById('sbtn').innerText.includes('Still on it') \
             && document.getElementById('sbtn').getAttribute('aria-label').includes('Working · Still on it')"
        ),
    );

    // A tool's label takes the place of `Working…`.
    let bash = json!({"tool_name": "Bash", "tool_input": {"command": "cargo nextest run"}});
    hook_with(&mut r, "PreToolUse", bash);
    c.until(
        &mut r,
        "the tool's label",
        "layout.tool === 'Bash cargo nextest run' \
         && !document.querySelector('#sbtn .wk').checkVisibility() \
         && document.querySelector('#sbtn .tl').textContent === 'Bash cargo nextest run' \
         && document.querySelector('#sbtn .tl').checkVisibility() \
         && document.getElementById('sbtn').getAttribute('aria-label').includes('Bash cargo nextest run · Still on it')",
    );

    // `Esc` in the shell ends the turn with no response: no hook comes after it.
    c.focus(&mut r, 0);
    c.press(ESCAPE);
    c.until(&mut r, "the turn's end", "layout.turn === 'ended'");
    c.focus(&mut r, 1);
    c.until(
        &mut r,
        "the shell button's Waiting for you, without Working…",
        &format!(
            "layout.focus === 1 && !layout.drawer_open && !acts.length \
             && document.getElementById('sbtn').checkVisibility() && !({WORKING}) \
             && !document.querySelector('#sbtn .tl').checkVisibility() \
             && document.getElementById('sbtn').innerText.includes('Waiting for you')"
        ),
    );

    r.drive(&["say", "Run the tests?"]);
    c.until(
        &mut r,
        "the say's card with its Reply field",
        "document.getElementById('sbtn').classList.contains('long') \
         && document.getElementById('reply').checkVisibility()",
    );
    hook(&mut r, "PermissionRequest");
    c.until(
        &mut r,
        "the card's Waiting for you, with no Reply field",
        "layout.turn === 'asking' && document.getElementById('sbtn').classList.contains('long') \
         && document.querySelector('#sbtn .wt').checkVisibility() \
         && document.querySelector('#sbtn .wt').textContent === 'Waiting for you' \
         && document.querySelector('#sbtn .gt').checkVisibility() \
         && !document.querySelector('#sayc .reply').checkVisibility()",
    );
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
    let hook = |r: &mut Rig, event: &str| {
        let json = json!({"hook_event_name": event, "session_id": session});
        assert!(r.hook(&json.to_string()).status.success());
    };
    const WAVES: &str = "document.querySelector('#sbtn .wk').checkVisibility() \
         && [...document.querySelectorAll('#sbtn .wk i')].every(i => i.getAnimations() \
              .some(a => a.animationName === 'wkwave' && a.playState === 'running'))";

    hook(&mut r, "UserPromptSubmit");
    c.until(&mut r, "the wave", WAVES);
    assert_eq!(
        c.eval("[...document.querySelectorAll('#sbtn .wk i')].map(i => i.textContent + i.style.getPropertyValue('--i')).join(' ')"),
        Ok(json!("W0 o1 r2 k3 i4 n5 g6 .7 .8 .9"))
    );

    hook(&mut r, "Stop");
    c.until(
        &mut r,
        "no Working… after the turn",
        "layout.turn === 'idle' && !document.querySelector('#sbtn .wk').checkVisibility()",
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
        "document.querySelector('#sbtn .wk').checkVisibility() \
         && [...document.querySelectorAll('#sbtn .wk i')].every(i => !i.getAnimations().length)",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #295: without hooks, a bell after a say tops the say's card with the amber `Waiting for you` and
/// `Go to the shell`, and the card keeps its Reply field.
#[cfg(unix)]
#[test]
fn a_bell_after_a_say_shows_waiting_on_the_says_card() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    r.drive(&["say", "Run the tests?"]);
    c.until(
        &mut r,
        "the say's card with its Reply field",
        "document.getElementById('sbtn').classList.contains('long') \
         && document.getElementById('reply').checkVisibility() \
         && !document.querySelector('#sbtn .wt').checkVisibility()",
    );
    r.tab.pty.write(b"printf '\\007'\r")?;
    c.until(
        &mut r,
        "the card's Waiting for you, with its Reply field",
        "layout.waiting && layout.turn === 'unknown' \
         && document.getElementById('sbtn').classList.contains('long') \
         && document.querySelector('#sbtn .wt').checkVisibility() \
         && document.querySelector('#sbtn .gt').checkVisibility() \
         && document.getElementById('reply').checkVisibility() \
         && document.getElementById('sbtn').getAttribute('aria-label').includes('Waiting for you · ')",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #295: with the hooks, a bell after `Stop` only marks the end of the turn, so the say's card stays
/// plain, with its Reply field.
#[cfg(unix)]
#[test]
fn a_bell_after_a_turn_with_hooks_keeps_the_says_card_plain() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let session = format!("client-stop-bell-{}", std::process::id());
    r.drive(&["ready", "--session", &session, "--agent", "claude"]);
    let c = Client::open(&mut r, &path);
    let _dir = file_focused(&mut r, &c)?;
    let json = json!({"hook_event_name": "Stop", "session_id": session});
    assert!(r.hook(&json.to_string()).status.success());
    c.until(&mut r, "the turn's end", "layout.turn === 'idle'");
    r.drive(&["say", "Done. Run the tests?"]);
    c.until(
        &mut r,
        "the say's card",
        "document.getElementById('sbtn').classList.contains('long')",
    );
    r.tab.pty.write(b"printf '\\007'\r")?;
    c.until(
        &mut r,
        "the plain card with its Reply field",
        "layout.waiting && layout.turn === 'idle' \
         && document.getElementById('sbtn').classList.contains('long') \
         && !document.querySelector('#sbtn .wt').checkVisibility() \
         && !document.querySelector('#sbtn .gt').checkVisibility() \
         && document.getElementById('reply').checkVisibility() \
         && !document.getElementById('sbtn').getAttribute('aria-label').includes('Waiting for you')",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

mod os {
    //! The glance tests, which write Laura's sessions folder and match the folder's path, without
    //! Windows' `\\?\`: a pull request runs them on macOS and Windows too (#397).

    use super::*;

    /// #214: after a submitted inline review, the canvas shows the project at a glance, and its
    /// **Open as a pane** opens the README in a file pane, which takes the focus. The client rig's
    /// folder is the crate, which has a README.
    #[test]
    fn a_click_on_the_glance_opens_the_file() -> Result<()> {
        let Some((path, _one)) = chrome() else {
            return Ok(());
        };
        // The shared home (`isolate_home`): before the rig, which picks the canvas at its first turn.
        let sessions = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(".laura/sessions");
        std::fs::create_dir_all(&sessions)?;
        let review = json!({"type": "review", "ts": 1, "pane": 1, "path": "x"});
        std::fs::write(sessions.join("client-glance.ndjson"), format!("{review}\n"))?;
        let mut r = bare()?;
        let c = Client::open(&mut r, &path);
        let at = c.until(
        &mut r,
        "the README card's button",
        "layout?.canvas === 'glance' && (() => { \
           const b = document.querySelector('#canvas .glance [data-path=\"README.md\"]')?.getBoundingClientRect(); \
           return b?.width && [b.x + b.width / 2, b.y + b.height / 2]; })()",
    );
        c.click(at[0].as_f64().unwrap_or(0.0), at[1].as_f64().unwrap_or(0.0));
        c.until(
        &mut r,
        "README.md in a focused file pane",
        "layout.panes.some(p => p.id === layout.focus && p.kind === 'file' && p.name === 'README.md')",
    );
        assert_eq!(c.errors(), json!([]));
        Ok(())
    }

    /// The glance at 1280×870, with a session in the crate, the rig's folder, for the sessions card. The
    /// home is the shared one, as in `a_click_on_the_glance_opens_the_file`.
    fn open_glance(r: &mut Rig, path: &std::path::Path) -> Result<Client> {
        let sessions = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(".laura/sessions");
        std::fs::create_dir_all(&sessions)?;
        let root = std::fs::canonicalize(env!("CARGO_MANIFEST_DIR"))?;
        // As Laura names its folder: without Windows' `\\?\`.
        let root = root.to_string_lossy();
        let root = std::path::Path::new(root.strip_prefix(r"\\?\").unwrap_or(&root));
        let ready = json!({"type": "ready", "ts": 1, "root": root, "title": "Glance fit"});
        let review = json!({"type": "review", "ts": 2, "pane": 1, "path": root.join("README.md")});
        std::fs::write(
            sessions.join("client-glance-fit.ndjson"),
            format!("{ready}\n{review}\n"),
        )?;
        let c = Client::open(r, path);
        c.resize(1280, 870);
        c.until(
            r,
            "the glance's sessions card",
            "layout?.canvas === 'glance' && document.querySelector('#canvas .glance .sess')",
        );
        for _ in 0..10 {
            r.pump();
        }
        Ok(c)
    }

    /// #258: the glance shows README, Latest (or Changes) and Recently in this folder side by side, as
    /// tall as the room above the drawer at its least height. The drawer covers the cards' lower part;
    /// the user drags the drawer to its least height and sees each card in full, while the canvas holds
    /// still. The crate's README is long, so the README card scrolls inside itself.
    #[test]
    fn the_glance_shows_in_full_over_the_least_drawer() -> Result<()> {
        let Some((path, _one)) = chrome() else {
            return Ok(());
        };
        let mut r = bare()?;
        let c = open_glance(&mut r, &path)?;
        let measure = "(() => { const c = document.getElementById('canvas'), \
           cards = [...c.querySelectorAll('.gcard')], box = e => e.getBoundingClientRect(); \
         return { rects: cards.map(g => [box(g).left, box(g).top, box(g).width, box(g).height].map(Math.round)), \
           bottom: Math.max(...cards.map(g => box(g).bottom)), drawer: box(document.getElementById('p0')).top, \
           scrolls: c.scrollHeight > c.clientHeight + 1, \
           spill: cards.filter(g => [...g.children].some(k => box(k).bottom > box(g).bottom + 1)).length, \
           short: [...c.querySelectorAll('.md, .files, .sess')].filter(l => l.clientHeight < 20).map(l => l.className) }; })()";
        let before = c.eval(measure).map_err(anyhow::Error::msg)?;
        let rects = before["rects"].as_array().cloned().unwrap_or_default();
        let at = |i: usize, k: usize| rects[i][k].as_f64().unwrap_or(f64::NAN);
        assert_eq!(rects.len(), 3, "three cards: {before}");
        assert!(
            (0..3).all(|i| (at(i, 1) - at(0, 1)).abs() <= 1.0)
                && at(0, 0) < at(1, 0)
                && at(1, 0) < at(2, 0),
            "three cards side by side: {before}"
        );
        assert!(
            at(0, 2) > at(1, 2) && at(0, 2) > at(2, 2),
            "the README card is the widest: {before}"
        );
        assert_eq!(before["scrolls"], json!(false), "{before}");
        assert_eq!(before["spill"], json!(0), "{before}");
        assert_eq!(before["short"], json!([]), "{before}");
        // The recent sessions are rows, not the Laura server's Sessions cards.
        let borders = "(rs => rs.length > 0 && rs.every(e => getComputedStyle(e).borderLeftWidth === '0px')) \
            ([...document.querySelectorAll('#canvas .sess .srec')])";
        assert_eq!(c.eval(borders), Ok(json!(true)));
        let num = |v: &Value, k: &str| v[k].as_f64().unwrap_or(f64::NAN);
        assert!(
            num(&before, "drawer") < num(&before, "bottom"),
            "the drawer covers the cards: {before}"
        );
        // As in `a_drawer_step_holds_while_the_web_app_reconnects`: no socket, so the steps change the
        // drawer and save no height to the shared home.
        c.eval("WebSocket = function () { return { readyState: 0 }; }; ws.close()")
            .map_err(anyhow::Error::msg)?;
        for _ in 0..10 {
            c.press(CTRL_SHIFT_DOWN);
        }
        // A turn of the shell's `ResizeObserver`.
        let after = c
            .eval(&format!(
                "new Promise(r => setTimeout(() => r({measure}), 100))"
            ))
            .map_err(anyhow::Error::msg)?;
        assert_eq!(after["rects"], before["rects"], "the canvas holds still");
        assert!(
            num(&after, "bottom") <= num(&after, "drawer") + 1.0,
            "the whole glance shows: {after}"
        );
        assert_eq!(c.errors(), json!([]));
        Ok(())
    }

    /// #251: the canvas that comes back shows three skeleton cards, marked busy for a screen reader,
    /// also after a glance with one card, until Laura's glance replaces them.
    #[test]
    fn the_canvas_that_comes_back_shows_the_skeleton() -> Result<()> {
        let Some((path, _one)) = chrome() else {
            return Ok(());
        };
        let mut r = bare()?;
        let c = open_glance(&mut r, &path)?;
        // Laura's frames, replayed: a glance with one card, the canvas hidden, then the glance again.
        let js = "(() => {
        const g = document.querySelector('#canvas .glance'), frame = m => ws.onmessage({ data: JSON.stringify(m) });
        const state = () => [g.querySelectorAll('.gcard.skel').length, g.classList.contains('one'), g.getAttribute('aria-busy')];
        const glance = { t: 'glance', readme: { name: 'README.md', html: '<p>Hi</p>' }, project: null, sessions: [] };
        frame(glance);
        const one = state();
        frame({ ...layout, t: 'layout', canvas: null });
        const hidden = state();
        frame({ ...layout, t: 'layout', canvas: 'glance' });
        frame(glance);
        return [one, hidden, state()];
    })()";
        assert_eq!(
            c.eval(js),
            Ok(json!([
                [0, true, null],
                [3, false, "true"],
                [0, true, null]
            ]))
        );
        assert_eq!(c.errors(), json!([]));
        Ok(())
    }

    /// #258: beside the docked shell, the glance stacks its cards in line with the shell's card. The
    /// README card takes half of the height, and the two lists share the rest.
    #[test]
    fn the_glance_stacks_beside_the_docked_shell() -> Result<()> {
        let Some((path, _one)) = chrome() else {
            return Ok(());
        };
        let mut r = bare()?;
        let c = open_glance(&mut r, &path)?;
        c.eval("document.querySelector('#p0 [data-act=dock]').click()")
            .map_err(anyhow::Error::msg)?;
        c.until(
            &mut r,
            "the canvas beside the docked shell",
            "document.getElementById('canvas').classList.contains('docked')",
        );
        for _ in 0..10 {
            r.pump();
        }
        let fit = c.eval(
        "(() => { const c = document.getElementById('canvas'), box = e => e.getBoundingClientRect(), \
             cards = [...c.querySelectorAll('.gcard')].map(box), p0 = document.getElementById('p0'), \
             shell = box(p0), inset = parseFloat(getComputedStyle(p0, '::before').top); \
           return { stacked: cards.every((g, i) => !i || (Math.abs(g.left - cards[0].left) <= 1 && g.top >= cards[i - 1].bottom)), \
             top: cards[0].top - shell.top - inset, bottom: cards[2].bottom - shell.bottom + inset, \
             readme: cards[0].height / (cards[2].bottom - cards[0].top), lists: cards[1].height - cards[2].height, \
             scrolls: c.scrollHeight > c.clientHeight + 1, cards: cards.length }; })()",
    );
        let fit = fit.map_err(anyhow::Error::msg)?;
        let num = |k: &str| fit[k].as_f64().unwrap_or(f64::NAN);
        assert_eq!(fit["cards"], json!(3), "{fit}");
        assert_eq!(fit["stacked"], json!(true), "{fit}");
        assert!(
            num("top").abs() <= 1.0 && num("bottom").abs() <= 1.0,
            "in line with the shell's card: {fit}"
        );
        assert!(num("readme") >= 0.49, "the README card takes half: {fit}");
        assert!(num("lists").abs() <= 1.0, "the lists share the rest: {fit}");
        assert_eq!(fit["scrolls"], json!(false), "{fit}");
        assert_eq!(c.errors(), json!([]));
        Ok(())
    }
}
