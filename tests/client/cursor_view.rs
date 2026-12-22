use super::browser_rig::Keystroke;
use super::line_marks::{with_file, with_page};
use super::*;

const D: Keystroke = ("d", "KeyD", 68, 0, "d");
const P: Keystroke = ("p", "KeyP", 80, 0, "p");
const CTRL_L: Keystroke = ("l", "KeyL", 76, 2, "");

pub(super) fn lines(name: &str) -> String {
    (1..=200).map(|n| format!("{name} {n}\n")).collect()
}

/// `el`, an element in pane 1's rows, is in view.
pub(super) fn in_view(el: &str) -> String {
    format!(
        "((e, v) => !!e && e.top >= v.top - 1 && e.bottom <= v.bottom + 1) \
         (document.querySelector('#p1 .rows {el}')?.getBoundingClientRect(), \
          document.querySelector('#p1 .rows').getBoundingClientRect())"
    )
}

pub(super) fn line_in_view(line: u32) -> String {
    in_view(&format!("> [data-line=\"{line}\"]"))
}

/// The user scrolls pane 1's rows to `top`.
pub(super) fn scroll_to(c: &Client, top: u32) {
    c.eval(&format!(
        "document.querySelector('#p1 .rows').scrollTo({{ top: {top}, behavior: 'instant' }})"
    ))
    .unwrap();
}

#[track_caller]
fn cursor(r: &mut Rig, c: &Client, line: u32) {
    c.eval(&format!(
        "act({{ act: 'set_cursor', pane: 1, line: {line} }})"
    ))
    .unwrap();
    c.until(
        r,
        "the cursor in view",
        &format!("!acts.length && {}", line_in_view(line)),
    );
}

/// `d` and `laura diff` bring the cursor's line into view, both ways.
#[test]
fn the_diff_view_shows_the_cursors_line() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    // The diff view shows 40 removed lines above the cursor's line.
    let gone: String = (1..=40).map(|n| format!("gone {n}\n")).collect();
    let file = committed(dir.path(), "a.txt", &(gone + &lines("line")))?;
    std::fs::write(&file, lines("line"))?;
    r.drive(&["open", &file.to_string_lossy()]);
    c.until(
        &mut r,
        "the rows",
        "document.querySelector('#p1 .rows > [data-line=\"200\"]')",
    );
    c.focus(&mut r, 1);
    cursor(&mut r, &c, 100);
    let removed = "document.querySelector('#p1 .row[data-change=\"removed\"]:not(.gap)')";
    c.press(D);
    c.until(
        &mut r,
        "L100 in the diff view",
        &format!("{removed} && {}", line_in_view(100)),
    );
    scroll_to(&c, 0);
    r.drive(&["diff", "--off", "--pane", "1"]);
    c.until(
        &mut r,
        "L100 in the file",
        &format!("!{removed} && {}", line_in_view(100)),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// `n` brings the thread into view when the cursor is already on it, and a thread's card below the
/// view into view with its line.
#[test]
fn n_shows_the_thread_again_after_a_scroll() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "a.txt", &lines("line"))?;
    r.drive(&["comment", "100", "a thread", "--pane", "1"]);
    c.press(N);
    let shown = format!(
        "!acts.length && {} && {}",
        line_in_view(100),
        in_view(".card[data-th=\"100\"]")
    );
    c.until(&mut r, "the thread", &shown);
    scroll_to(&c, 0);
    c.press(N);
    c.until(&mut r, "the thread again", &shown);
    // The line is 4px above the bottom edge, so its card is below the view.
    c.eval(
        "(rows => rows.scrollBy({ behavior: 'instant', top: document.querySelector('#p1 .rows > [data-line=\"100\"]') \
           .getBoundingClientRect().bottom - rows.getBoundingClientRect().bottom + 4 }))(document.querySelector('#p1 .rows'))",
    )
    .unwrap();
    c.press(N);
    c.until(&mut r, "the card", &shown);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

#[test]
fn n_shows_the_thread_again_on_a_page() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_page(
        &path,
        "<!doctype html>\n<p>Top</p>\n<div style='height: 5000px'></div>\n<p id='end'>End</p>\n",
    )?;
    r.drive(&["comment", "4", "a thread", "--pane", "1"]);
    let shown = "(b => b.top >= 0 && b.bottom <= innerHeight)(document.getElementById('end').getBoundingClientRect())";
    c.press(N);
    in_page(&mut r, &c, "the thread", shown);
    // The next frame, without the jump, leaves the scroll alone.
    in_page(
        &mut r,
        &c,
        "a scroll away",
        "(scrollTo(0, 0), scrollY === 0)",
    );
    r.drive(&["comment", "2", "another", "--pane", "1"]);
    in_page(
        &mut r,
        &c,
        "the other thread's pin",
        "document.querySelectorAll('[data-laura-pin] > [data-line]').length === 2",
    );
    assert_eq!(in_page(&mut r, &c, "the scroll", "'y' + scrollY"), "y0");
    r.drive(&["comment", "4", "more", "--pane", "1"]);
    c.press(N);
    c.press(N);
    in_page(&mut r, &c, "the thread again", shown);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

#[test]
fn n_shows_the_thread_again_in_a_browser_pane() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c) = tall_page(&path)?;
    r.drive(&["comment", "#top", "a thread", "--pane", "1"]);
    let top = "(m => m?.cur && m.cur[0][0] >= 0)(document.getElementById('p1').marks)";
    c.press(N);
    c.until(&mut r, "the thread", top);
    c.press(END);
    c.until(
        &mut r,
        "a scroll away",
        "document.getElementById('p1').marks.cur[0][2] < 0",
    );
    c.press(N);
    c.until(&mut r, "the thread again", top);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// `laura open --panel` shows the new file from its cursor's line, not at the last file's scroll.
#[test]
fn a_file_swap_shows_the_new_files_cursor() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, dir) = with_file(&path, "a.txt", &lines("line"))?;
    scroll_to(&c, 2000);
    let b = dir.path().join("b.txt");
    std::fs::write(&b, lines("other"))?;
    r.drive(&["open", "--panel", "1", &b.to_string_lossy()]);
    c.until(
        &mut r,
        "the top of the new file",
        &format!(
            "document.querySelector('#p1 .rows').textContent.includes('other 1') && {}",
            line_in_view(1)
        ),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// `p` resumes a `--follow` pane on its last line, also with no new output.
#[test]
fn a_resume_shows_the_last_line() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("a.txt");
    std::fs::write(&file, lines("line"))?;
    r.drive(&["open", "--follow", &file.to_string_lossy()]);
    c.until(&mut r, "the last line", &line_in_view(200));
    c.focus(&mut r, 1);
    let paused = "layout.panes.find(p => p.id === 1).paused";
    c.press(P);
    c.until(&mut r, "paused", &format!("!acts.length && {paused}"));
    scroll_to(&c, 0);
    c.press(P);
    c.until(
        &mut r,
        "the last line again",
        &format!("!acts.length && !{paused} && {}", line_in_view(200)),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// `Ctrl+L` back to the file view shows the cursor's line.
#[test]
fn a_flip_to_the_file_view_shows_the_cursors_line() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, dir) = with_file(&path, "a.txt", &lines("line"))?;
    r.tab.editor = Ok(fake_nvim());
    let file = dir.path().join("a.txt");
    // Laura attaches Neovim to a focused pane in its file view.
    r.drive(&["open", "--panel", "1", "--edit", &file.to_string_lossy()]);
    cursor(&mut r, &c, 100);
    scroll_to(&c, 0);
    let kind =
        |k: &str| format!("!acts.length && layout.panes.find(p => p.id === 1).kind === '{k}'");
    c.press(CTRL_L);
    c.until(&mut r, "the editor view", &kind("editor"));
    c.press(CTRL_L);
    c.until(
        &mut r,
        "L100 in the file view",
        &format!("{} && {}", kind("file"), line_in_view(100)),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}
