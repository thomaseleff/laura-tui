use super::browser_rig::Keystroke;
use super::line_marks::{with_file, with_page};
use super::*;

pub(super) const D: Keystroke = ("d", "KeyD", 68, 0, "d");
const P: Keystroke = ("p", "KeyP", 80, 0, "p");
const R: Keystroke = ("r", "KeyR", 82, 0, "r");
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

/// The user scrolls to `line` and clicks it: the cursor moves, and the pane doesn't scroll by itself.
#[track_caller]
pub(super) fn cursor(r: &mut Rig, c: &Client, line: u32) {
    let row = format!("document.querySelector('#p1 .rows > [data-line=\"{line}\"]')");
    c.until(r, "the line", &row);
    c.eval(&format!(
        "{row}.scrollIntoView({{ block: 'center', behavior: 'instant' }}); \
         act({{ act: 'set_cursor', pane: 1, line: {line} }})"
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

/// #243: a page keeps its scroll when the pane gets the focus back.
#[test]
fn a_page_keeps_its_scroll_when_the_focus_comes_back() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_page(
        &path,
        "<!doctype html>\n<p>Top</p>\n<div style='height: 5000px'></div>\n",
    )?;
    // Also with the cursor's thread, whose element has the outline.
    r.drive(&["comment", "2", "a thread", "--pane", "1"]);
    c.press(N);
    const CUR: &str = "document.querySelector('[data-laura-cur]')";
    in_page(&mut r, &c, "the outline", CUR);
    in_page(
        &mut r,
        &c,
        "a scroll",
        "(scrollTo(0, 2000), scrollY === 2000)",
    );
    c.focus(&mut r, 0);
    in_page(&mut r, &c, "no focus", &format!("!{CUR}"));
    c.focus(&mut r, 1);
    in_page(&mut r, &c, "the focus again", CUR);
    assert_eq!(in_page(&mut r, &c, "the scroll", "scrollY"), 2000);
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

/// The first line in view in pane 1, which the user reads. A card that goes above it changes the
/// scroll's offset, but not this line.
fn top_line(c: &Client) -> Value {
    c.eval(
        "(v => +[...document.querySelectorAll('#p1 .rows > [data-line]')] \
           .find(e => e.getBoundingClientRect().bottom > v.top + 1).dataset.line) \
         (document.querySelector('#p1 .rows').getBoundingClientRect())",
    )
    .unwrap()
}

/// The final review of PR 413: a scroll away from the cursor's open thread stays when the pane loses
/// and gets the focus, when the thread collapses, and when the user submits.
#[test]
fn a_pane_keeps_its_scroll_when_its_cursor_stays() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "a.txt", &lines("line"))?;
    r.drive(&["comment", "9", "a thread", "--pane", "1"]);
    let on = "!acts.length && document.querySelector('#p1 .card.on')";
    let off = "!acts.length && !document.querySelector('#p1 .card.on')";
    c.press(N);
    c.until(&mut r, "the thread", on);
    scroll_to(&c, 1500);
    let top = top_line(&c);
    assert!(top.as_u64() > Some(20), "{top}");

    c.press(ESCAPE);
    c.until(&mut r, "the shell's focus", off);
    assert_eq!(top_line(&c), top, "Esc");
    c.eval("document.querySelector('#p1 .head [data-act=cm]').click()")
        .unwrap();
    c.until(&mut r, "the focus again", on);
    assert_eq!(top_line(&c), top, "the comment-mode button");
    c.press(ESCAPE); // comment mode off

    let folded = "document.querySelector('#p1 .card.shut')";
    c.press(R);
    c.until(
        &mut r,
        "the collapsed thread",
        &format!("!acts.length && {folded}"),
    );
    assert_eq!(top_line(&c), top, "a collapse");
    c.press(R);
    c.until(
        &mut r,
        "the expanded thread",
        &format!("!acts.length && !{folded} && {}", line_in_view(9)),
    );

    scroll_to(&c, 1500);
    let top = top_line(&c);
    c.press(SHIFT_S);
    c.until(
        &mut r,
        "the review body",
        "!acts.length && layout.draft?.kind === 'review' && document.activeElement?.matches('textarea')",
    );
    c.press(ENTER);
    c.until(
        &mut r,
        "the submit",
        "!acts.length && !layout.draft && !document.querySelector('#p1 .card')",
    );
    assert_eq!(top_line(&c), top, "a submit");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

#[test]
fn a_reload_that_adds_lines_above_keeps_the_scroll() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let text: String = (1..=200).map(|n| format!("line {n}\n\n")).collect();
    let (mut r, c, dir) = with_file(&path, "a.md", &text)?;
    cursor(&mut r, &c, 21);
    scroll_to(&c, 3000);
    std::fs::write(
        dir.path().join("a.md"),
        format!("added\nabove\nthe cursor\n\n{text}"),
    )?;
    c.until(
        &mut r,
        "the reload",
        "document.querySelector('#p1 .rows').textContent.includes('above')",
    );
    let top = top_line(&c);
    assert!(top.as_u64() > Some(60), "{top}");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// `r` on a line at the bottom edge shows the card that it expands.
#[test]
fn r_shows_the_thread_it_expands() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "a.txt", &lines("line"))?;
    r.drive(&["comment", "100", "a thread", "--pane", "1"]);
    let card = ".card[data-th=\"100\"]";
    let folded = "document.querySelector('#p1 .card.shut')";
    c.press(N);
    c.until(
        &mut r,
        "the thread",
        &format!("!acts.length && {}", in_view(card)),
    );
    c.press(R);
    c.until(
        &mut r,
        "the collapsed thread",
        &format!("!acts.length && {folded}"),
    );
    c.eval(&format!(
        "(rows => rows.scrollBy({{ behavior: 'instant', top: document.querySelector('#p1 .rows {card}') \
           .getBoundingClientRect().bottom - rows.getBoundingClientRect().bottom + 4 }}))(document.querySelector('#p1 .rows'))"
    ))
    .unwrap();
    c.press(R);
    c.until(
        &mut r,
        "the whole card",
        &format!(
            "!acts.length && !{folded} && {} && {}",
            in_view(card),
            line_in_view(100)
        ),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

#[test]
fn a_follow_pane_shows_new_output_after_a_scroll() -> Result<()> {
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
    scroll_to(&c, 0);
    std::fs::write(&file, lines("line") + "new\n")?;
    c.until(&mut r, "the new line", &line_in_view(201));
    // An edit that adds no line keeps the scroll.
    scroll_to(&c, 0);
    std::fs::write(&file, lines("edited") + "new\n")?;
    c.until(
        &mut r,
        "the edit",
        "document.querySelector('#p1 .rows').textContent.includes('edited 1')",
    );
    assert_eq!(top_line(&c), json!(1));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A new view, as after a reload of the browser tab, has no scroll to keep, so it shows the
/// cursor's line.
#[test]
fn a_new_view_shows_the_cursors_line() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "a.txt", &lines("line"))?;
    cursor(&mut r, &c, 150);
    drop(c);
    let c = Client::open(&mut r, &path);
    c.until(&mut r, "L150 in the new view", &line_in_view(150));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}
