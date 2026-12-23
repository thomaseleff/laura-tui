use super::browser_rig::Keystroke;
use super::line_marks::{BOX_OPEN, with_file, with_page};
use super::*;

pub(super) const D: Keystroke = ("d", "KeyD", 68, 0, "d");
pub(super) const P: Keystroke = ("p", "KeyP", 80, 0, "p");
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

/// The distance of `line`'s own row, or its block, from the top of pane 1's rows.
fn top_of(c: &Client, line: u64) -> f64 {
    c.eval(&format!(
        "document.querySelector('#p1 .rows [data-line=\"{line}\"]:not([data-change=removed])') \
           .getBoundingClientRect().top - document.querySelector('#p1 .rows').getBoundingClientRect().top"
    ))
    .unwrap()
    .as_f64()
    .unwrap()
}

/// The first line that starts in pane 1's view.
fn first_line(c: &Client) -> u64 {
    c.eval(
        "(v => +[...document.querySelectorAll('#p1 .rows [data-line]:not([data-change=removed])')] \
           .find(e => e.getBoundingClientRect().top >= v.top - 1).dataset.line) \
         (document.querySelector('#p1 .rows').getBoundingClientRect())",
    )
    .unwrap()
    .as_u64()
    .unwrap()
}

/// The diff view's `-` rows are in pane 1, and not the file view's red row.
const REMOVED: &str = "document.querySelector('#p1 .row[data-change=\"removed\"]:not(.gap)')";

/// `d` and `laura diff` keep the lines that the user sees in place, both ways: the outlined line,
/// else the highlight, else the first line in view.
#[test]
fn the_diff_view_keeps_the_lines_in_view() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    // The diff view shows 40 removed lines above L1, and 3 above L98.
    let gone: String = (1..=40).map(|n| format!("gone {n}\n")).collect();
    let old = lines("line").replace("line 98\n", "x\ny\nz\nline 98\n");
    let file = committed(dir.path(), "a.txt", &(gone + &old))?;
    std::fs::write(&file, lines("line"))?;
    r.drive(&["open", &file.to_string_lossy()]);
    c.until(&mut r, "the rows", &line_in_view(1));
    c.focus(&mut r, 1);

    // The top stays the top, so the lines removed above L1 show.
    let top = "document.querySelector('#p1 .rows').scrollTop === 0";
    c.press(D);
    c.until(&mut r, "the diff view", &format!("{REMOVED} && {top}"));
    c.press(D);
    c.until(&mut r, "the file", &format!("!{REMOVED} && {top}"));

    // `keeps` toggles the diff view twice, and checks the place of `line` each time.
    let keeps = |r: &mut Rig, line: u64, why: &str| {
        let at = top_of(&c, line);
        c.press(D);
        c.until(r, "the diff view", REMOVED);
        assert!((top_of(&c, line) - at).abs() < 2.0, "{why}, on");
        r.drive(&["diff", "--off", "--pane", "1"]);
        c.until(r, "the file", &format!("!{REMOVED}"));
        assert!((top_of(&c, line) - at).abs() < 2.0, "{why}, off");
    };
    scroll_to(&c, 1500);
    let first = first_line(&c);
    assert!(first > 20, "{first}");
    keeps(&mut r, first, "the first line");
    // The removed lines above L98 don't move the lines that the user looks at.
    r.drive(&["highlight", "100", "--pane", "1"]);
    c.until(&mut r, "the highlight", &line_in_view(100));
    assert!(first_line(&c) < 98);
    keeps(&mut r, 100, "the highlight");
    r.drive(&["highlight", "--off", "--pane", "1"]);
    r.drive(&["comment", "102", "a thread", "--pane", "1"]);
    c.press(N);
    c.until(
        &mut r,
        "the outline",
        "!acts.length && document.querySelector('#p1 .card.on') && !document.querySelector('#p1 .hl')",
    );
    keeps(&mut r, 102, "the outlined line");

    // A click moves Laura's position, not what the user looks at.
    scroll_to(&c, 1500);
    c.eval("act({ act: 'set_cursor', pane: 1, line: 1 })")
        .unwrap();
    c.until(&mut r, "the click", "!acts.length");
    keeps(&mut r, first_line(&c), "after a click");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A markdown file: a block and the rows of its source lines keep one place.
#[test]
fn the_diff_view_keeps_the_blocks_in_view() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    let text: String = (1..=80)
        .map(|n| format!("## Part {n}\n\nA paragraph\non two lines.\n\n- one\n- two\n\n"))
        .collect();
    let file = committed(dir.path(), "a.md", &format!("gone\n\ngone too\n\n{text}"))?;
    std::fs::write(&file, text)?;
    r.drive(&["open", &file.to_string_lossy()]);
    c.until(&mut r, "the blocks", &line_in_view(1));
    c.focus(&mut r, 1);
    scroll_to(&c, 3000);
    let line = first_line(&c);
    assert!(line > 50, "{line}");
    let at = top_of(&c, line);
    c.press(D);
    c.until(&mut r, "the diff view", REMOVED);
    let on = top_of(&c, line);
    assert!((on - at).abs() < 2.0, "on: {at} {on}");
    c.press(D);
    c.until(
        &mut r,
        "the block in the file view",
        &format!(
            "!{REMOVED} && {}",
            in_view(&format!("[data-line=\"{line}\"]"))
        ),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A link centers its line and flashes it, also when the line is on screen: the line has no outline.
/// `n` outlines its line, and flashes nothing.
#[test]
fn a_link_flashes_its_line() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, dir) = with_file(&path, "a.txt", &lines("line"))?;
    // The lines that flash; the class stays after the animation.
    let flashed = |l: &str| {
        format!(
            "!acts.length && [...document.querySelectorAll('#p1 .flash')].map(e => e.dataset.line).join() === '{l}'"
        )
    };
    let link = |file: &str, line: u32| {
        let file = json!(dir.path().join(file).to_string_lossy());
        c.eval(&format!(
            "act({{ act: 'open_path', path: {file}, line: {line} }})"
        ))
        .unwrap();
    };
    r.drive(&["comment", "150", "a thread", "--pane", "1"]);
    c.press(N);
    c.until(&mut r, "the thread", &line_in_view(150));
    c.until(&mut r, "no flash", &flashed(""));
    link("a.txt", 100);
    c.until(
        &mut r,
        "L100",
        &format!("{} && {}", flashed("100"), line_in_view(100)),
    );
    let top = top_of(&c, 100);
    link("a.txt", 101);
    c.until(&mut r, "L101", &flashed("100,101"));
    assert!(
        (top_of(&c, 100) - top).abs() < 2.0,
        "no scroll to a line on screen"
    );

    // A heading, in a new pane.
    let text = format!("# Top\n\n{}## Part\n\nText.\n", "Text.\n\n".repeat(90));
    std::fs::write(dir.path().join("b.md"), text)?;
    c.eval("act({ act: 'open_link', pane: 1, href: 'b.md#part' })")
        .unwrap();
    c.until(
        &mut r,
        "the heading",
        "document.querySelector('#p2 .rows .flash')?.textContent.includes('Part')",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The file of pane 1's HTML page changes on disk, and the frame gets the changed page's URL: until
/// then, `in_page` runs in the old page.
fn change_page(r: &mut Rig, c: &Client, dir: &std::path::Path, from: &str, to: &str) -> Result<()> {
    let src = c
        .eval("document.querySelector('#p1 iframe').src")
        .expect("the page's URL");
    let page = dir.join("page.html");
    std::fs::write(&page, std::fs::read_to_string(&page)?.replace(from, to))?;
    c.until(
        r,
        "the changed page",
        &format!("document.querySelector('#p1 iframe').src !== {src}"),
    );
    Ok(())
}

#[test]
fn a_link_flashes_its_element_on_a_page() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, dir) = with_page(
        &path,
        "<!doctype html>\n<p>Top</p>\n<div style='height: 5000px'></div>\n<p id='end'>End</p>\n",
    )?;
    let file = json!(dir.path().join("page.html").to_string_lossy());
    c.eval(&format!(
        "act({{ act: 'open_path', path: {file}, line: 4 }})"
    ))
    .unwrap();
    let flash = "document.getElementById('end').getAnimations().length";
    in_page(
        &mut r,
        &c,
        "the element",
        &format!("scrollY > 0 && {flash} === 1"),
    );
    // Once: a reload shows the element again, without a flash.
    change_page(&mut r, &c, dir.path(), "End", "The end")?;
    in_page(
        &mut r,
        &c,
        "the reloaded page",
        "document.getElementById('end').textContent === 'The end' && scrollY > 0",
    );
    assert_eq!(
        in_page(&mut r, &c, "no flash", &format!("'n' + {flash}")),
        "n0"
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
    const AWAY: &str = "(scrollTo(0, 0), scrollY === 0)";
    c.press(N);
    in_page(&mut r, &c, "the thread", shown);
    // Laura sends the same message again.
    in_page(&mut r, &c, "a scroll away", AWAY);
    c.press(N);
    in_page(&mut r, &c, "the only thread again", shown);
    // The next frame, without the jump, leaves the scroll alone.
    in_page(&mut r, &c, "a scroll away", AWAY);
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
    let (mut r, c) = with_url(&path, "/tall")?;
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
    // Also into the diff view, which keeps no lines of the last file.
    let old = committed(dir.path(), "c.txt", &lines("old"))?;
    std::fs::write(&old, lines("new"))?;
    scroll_to(&c, 2000);
    r.drive(&["open", "--panel", "1", "--diff", &old.to_string_lossy()]);
    c.until(
        &mut r,
        "L1 in the diff view",
        &format!(
            "{REMOVED} && {}",
            in_view("[data-line=\"1\"]:not([data-change=removed])")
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

/// `r` on a line at the bottom edge shows the card that it expands, and `n` shows a collapsed thread's row.
#[test]
fn r_shows_the_thread_it_expands() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    // A code file, then a markdown file, whose L101 is a paragraph, and one whose L103 is inside a quote.
    let blocks = lines("line").replace('\n', "\n\n");
    let quote = blocks.replace("line 51\n\nline 52\n", "> line 51\n>\n> line 52\n");
    for (name, text, line, top) in [
        ("a.txt", lines("line"), 100, 100),
        ("a.md", blocks, 101, 101),
        ("a.md", quote, 103, 101),
    ] {
        let (mut r, c, _dir) = with_file(&path, name, &text)?;
        r.drive(&["comment", &line.to_string(), "a thread", "--pane", "1"]);
        let card = &format!(".card[data-th=\"{line}\"]");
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
        // The bottom of the thread's row is 4px below the view.
        let below = format!(
            "(rows => rows.scrollBy({{ behavior: 'instant', top: document.querySelector('#p1 .rows {card}') \
               .getBoundingClientRect().bottom - rows.getBoundingClientRect().bottom - 4 }}))(document.querySelector('#p1 .rows'))"
        );
        c.eval(&below).unwrap();
        c.press(N);
        c.until(
            &mut r,
            "the collapsed thread's row",
            &format!("!acts.length && {folded} && {}", in_view(card)),
        );
        c.eval(&below).unwrap();
        c.press(R);
        c.until(
            &mut r,
            "the whole card",
            &format!(
                "!acts.length && !{folded} && {} && {}",
                in_view(card),
                line_in_view(top)
            ),
        );
        // Only the `r` that expands the thread scrolls.
        scroll_to(&c, 0);
        c.press(R);
        c.until(
            &mut r,
            "the collapsed thread",
            &format!("!acts.length && {folded}"),
        );
        assert_eq!(
            c.eval("document.querySelector('#p1 .rows').scrollTop"),
            Ok(json!(0))
        );
        c.press(R);
        c.until(
            &mut r,
            "the thread from the top",
            &format!(
                "!acts.length && !{folded} && {} && {}",
                in_view(card),
                line_in_view(top)
            ),
        );
        assert_eq!(c.errors(), json!([]));
    }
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

/// A page that loads has no scroll to keep either: a new view and a changed file show the cursor's
/// element, which has no outline.
#[test]
fn a_page_shows_the_cursors_element_when_it_loads() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, dir) = with_page(
        &path,
        "<!doctype html>\n<p>Top</p>\n<div style='height: 5000px'></div>\n<p id='end'>End</p>\n",
    )?;
    c.eval("act({ act: 'set_cursor', pane: 1, line: 4 })")
        .unwrap();
    c.until(
        &mut r,
        "the cursor",
        "!acts.length && document.getElementById('p1').line === 4",
    );
    drop(c);
    let c = Client::open(&mut r, &path);
    let shown = |text: &str| {
        format!(
            "(e => e?.textContent === '{text}' && (b => b.top >= -1 && b.bottom <= innerHeight + 1)(e.getBoundingClientRect()))\
             (document.getElementById('end')) && !document.querySelector('[data-laura-cur]')"
        )
    };
    in_page(&mut r, &c, "the element in the new view", &shown("End"));

    change_page(&mut r, &c, dir.path(), "End", "The end")?;
    in_page(&mut r, &c, "the element after a change", &shown("The end"));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: an element that is taller than the view shows when its top does, so the page keeps the space
/// above it.
#[test]
fn a_page_keeps_the_space_above_a_tall_element() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, dir) = with_page(
        &path,
        "<main style='height: 5000px; margin-top: 60px'>Tall</main>\n\
         <script>addEventListener('message', () => setTimeout(() => (document.body.dataset.got = 1)))</script>\n",
    )?;
    // The page's own listener runs its timer after Laura's script took the message and scrolled.
    let top = |text: &str| {
        format!(
            "(e => e?.textContent.trim() === '{text}' && document.body.dataset.got && [scrollY]) \
             (document.querySelector('main'))"
        )
    };
    assert_eq!(in_page(&mut r, &c, "the page", &top("Tall")), json!([0]));
    change_page(&mut r, &c, dir.path(), "Tall", "Taller")?;
    assert_eq!(
        in_page(&mut r, &c, "the changed page", &top("Taller")),
        json!([0])
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: a page's own box that scrolls cuts off an element too, so Laura shows the element in the box.
#[test]
fn a_page_shows_the_cursors_element_in_a_box() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    // The page's own listener runs its timer after Laura's script took the message and scrolled.
    let html = |name: &str, overflow: &str, space: u32, el: &str| {
        format!(
            "<!doctype html>\n<style>body, p {{ margin: 0 }} #box {{ height: 300px; overflow: {overflow} }}</style>\n\
             <script>addEventListener('message', () => setTimeout(() => (document.body.dataset.got = '{name}')))</script>\n\
             <div id='box'><div style='height: {space}px'></div>\n<p style='{el}'>{name}</p>\n\
             <p id='short' style='height: 40px'>Short</p>\n<div style='height: 2000px'></div></div>\n"
        )
    };
    let below = html("below", "auto", 350, "height: 5000px");
    let (mut r, c, dir) = with_page(&path, &below)?;
    c.eval("act({ act: 'set_cursor', pane: 1, line: 5 })")
        .unwrap();
    c.until(
        &mut r,
        "the cursor",
        "!acts.length && document.getElementById('p1').line === 5",
    );
    drop(c);
    let c = Client::open(&mut r, &path);
    let scroll = |name: &str| {
        format!(
            "document.body?.dataset.got === '{name}' && [document.getElementById('box').scrollTop, scrollX]"
        )
    };
    assert_eq!(
        in_page(&mut r, &c, "a tall element below", &scroll("below")),
        json!([350, 0])
    );
    let wide = html("wide", "visible", 0, "width: 9999px; margin-left: 60px");
    change_page(&mut r, &c, dir.path(), &below, &wide)?;
    assert_eq!(
        in_page(&mut r, &c, "a wide element", &scroll("wide")),
        json!([0, 0])
    );
    let tall = html("tall", "auto", 60, "height: 320px");
    change_page(&mut r, &c, dir.path(), &wide, &tall)?;
    assert_eq!(
        in_page(&mut r, &c, "the space above it", &scroll("tall")),
        json!([0, 0])
    );
    // `body` scrolls by itself, not the window.
    let body = html("body", "auto", 350, "height: 40px")
        .replace("<style>", "<style>html { overflow: hidden } ")
        .replace("<div id='box'>", "<body id='box'>")
        .replace("</div></div>", "</div>");
    change_page(&mut r, &c, dir.path(), &tall, &body)?;
    assert_eq!(
        in_page(&mut r, &c, "an element below `body`", &scroll("body")),
        json!([90, 0])
    );
    // `#short` is below the box's end, and inside the window.
    let n = |r: &mut Rig, c: &Client| {
        r.drive(&["comment", "6", "a thread", "--pane", "1"]);
        c.focus(r, 1);
        c.press(N);
        in_page(
            r,
            c,
            "the thread's element in the middle of the box",
            "(b => Math.abs((b.top + b.bottom) / 2 - 150) <= 1)(document.getElementById('short').getBoundingClientRect())",
        );
        assert_eq!(c.errors(), json!([]));
    };
    n(&mut r, &c);
    drop((r, c, dir));
    let (mut r, c, _dir) = with_page(&path, &tall)?;
    n(&mut r, &c);
    Ok(())
}

#[test]
fn a_browser_pane_shows_the_threads_element_in_a_box() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c) = with_url(&path, "/box")?;
    r.drive(&["highlight", "#box", "--pane", "1"]);
    r.drive(&["comment", "#short", "a thread", "--pane", "1"]);
    c.press(N);
    // Each box is `[top, left, bottom, right]`.
    c.until(
        &mut r,
        "the thread's element in the middle of the box",
        "(m => m?.cur && m.hl && Math.abs(m.cur[0][0] + m.cur[0][2] - m.hl[0] - m.hl[2]) <= 2)(document.getElementById('p1').marks)",
    );
    // `#tall` starts above the box's view now, and `c` on it keeps the scroll.
    let thread = "document.getElementById('p1').marks.th[0].slice(1)";
    let before = c.eval(thread).unwrap();
    let at = c
        .eval(
            "((b, m) => [b.x + b.width / 2, b.y + m.hl[0] + 40])\
             (document.querySelector('#p1 .view canvas').getBoundingClientRect(), document.getElementById('p1').marks)",
        )
        .unwrap();
    c.hover(at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    c.until(
        &mut r,
        "the pointer on the page",
        "document.getElementById('p1').at",
    );
    c.press(C);
    c.until(
        &mut r,
        "the tall element's outline",
        "layout.draft && (b => b[2] - b[0] > 300)(document.getElementById('p1').marks.cur[0])",
    );
    assert_eq!(c.eval(thread).unwrap(), before);
    assert_eq!(c.errors(), json!([]));
    drop((r, c));

    let (mut r, c) = with_url(&path, "/body")?;
    r.drive(&["comment", "#short", "a thread", "--pane", "1"]);
    c.press(N);
    c.until(
        &mut r,
        "the thread's element in the middle of `body`",
        "(m => m?.cur && Math.abs((m.cur[0][0] + m.cur[0][2]) / 2 - 150) <= 1)(document.getElementById('p1').marks)",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: a click moves no cursor while a comment box is open, so the page doesn't go back to the box's
/// element when the box closes.
#[test]
fn a_page_keeps_its_scroll_after_a_click_beside_an_open_box() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_page(
        &path,
        "<!doctype html>\n<p>two</p>\n<p style='height: 5000px'>Tall</p>\n",
    )?;
    point_at(&mut r, &c, "p", 2);
    c.press(C);
    const BOX: &str =
        "!acts.length && layout.draft?.line === 2 && document.activeElement?.matches('textarea')";
    c.until(&mut r, "the comment box", BOX);
    c.type_text("hi");
    in_page(
        &mut r,
        &c,
        "a scroll",
        "(scrollTo(0, 2000), scrollY === 2000)",
    );
    let o = c
        .eval("(b => [b.x + 30, b.bottom - 60])(document.querySelector('#p1 iframe').getBoundingClientRect())")
        .unwrap();
    let (x, y) = (o[0].as_f64().unwrap(), o[1].as_f64().unwrap());
    // The page reports the click a moment later, and the web app gives the keystrokes back to the box.
    c.eval("addEventListener('message', e => e.data?.laura === 'line' && (window.clicked = e.data.line))")
        .unwrap();
    c.hover(x, y);
    c.click(x, y);
    c.until(&mut r, "the click", "window.clicked === 3");
    c.hover(2.0, 2.0);
    c.until(
        &mut r,
        "the pointer off the page",
        "document.querySelector('#p1 iframe').at === null",
    );
    c.until(&mut r, "the comment box again", BOX);
    c.press(ENTER);
    in_page(
        &mut r,
        &c,
        "the thread's pin",
        "document.querySelector('[data-laura-pin] > [data-line]')",
    );
    assert_eq!(in_page(&mut r, &c, "the scroll", "scrollY"), 2000);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: `laura highlight` on the lines that have the highlight shows them again, as in a file pane.
#[test]
fn the_same_highlight_shows_again() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_page(
        &path,
        "<!doctype html>\n<p>Top</p>\n<div style='height: 5000px'></div>\n<p id='end'>End</p>\n",
    )?;
    let shown = "(b => b.top >= 0 && b.bottom <= innerHeight)(document.getElementById('end').getBoundingClientRect())";
    r.drive(&["highlight", "4", "--pane", "1"]);
    in_page(&mut r, &c, "the highlight", shown);
    in_page(
        &mut r,
        &c,
        "a scroll away",
        "(scrollTo(0, 0), scrollY === 0)",
    );
    r.drive(&["highlight", "4", "--pane", "1"]);
    in_page(&mut r, &c, "the highlight again", shown);
    assert_eq!(c.errors(), json!([]));
    drop((r, c));

    let (mut r, c) = with_url(&path, "/tall")?;
    let top = "(b => b && b[0] >= 0)(document.getElementById('p1').marks?.hl)";
    r.drive(&["highlight", "#top", "--pane", "1"]);
    c.until(&mut r, "the highlight", top);
    c.press(END);
    c.until(
        &mut r,
        "a scroll away",
        "document.getElementById('p1').marks.hl[2] < 0",
    );
    r.drive(&["highlight", "#top", "--pane", "1"]);
    c.until(&mut r, "the highlight again", top);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: a click beside an open comment box moves no cursor, and the page doesn't remember it: a later
/// click in the thread list scrolls to that element.
#[test]
fn a_page_shows_a_clicked_thread_again() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_page(
        &path,
        "<!doctype html>\n<p>two</p>\n<p id=a style='margin-top: 300px'>A</p>\n<div style='height: 5000px'></div>\n<p id=z>Z</p>\n",
    )?;
    r.drive(&["comment", "3", "a thread", "--pane", "1"]);
    in_page(
        &mut r,
        &c,
        "the pin",
        "document.querySelector('[data-laura-pin] > [data-line]')",
    );
    point_at(&mut r, &c, "p", 2);
    c.press(C);
    c.until(
        &mut r,
        "the box",
        "!acts.length && layout.draft?.line === 2 && document.activeElement?.matches('textarea')",
    );
    c.eval("addEventListener('message', e => e.data?.laura === 'line' && (window.clicked = e.data.line))").unwrap();
    let a = in_page(
        &mut r,
        &c,
        "A",
        "(b => [b.x + 5, b.y + b.height / 2])(document.getElementById('a').getBoundingClientRect())",
    );
    let f = c
        .eval("(b => [b.x, b.y])(document.querySelector('#p1 iframe').getBoundingClientRect())")
        .unwrap();
    let (x, y) = (
        a[0].as_f64().unwrap() + f[0].as_f64().unwrap(),
        a[1].as_f64().unwrap() + f[1].as_f64().unwrap(),
    );
    c.hover(x, y);
    c.click(x, y);
    c.until(&mut r, "the click", "window.clicked === 3");
    c.hover(2.0, 2.0);
    c.until(
        &mut r,
        "the pointer off the page",
        "document.querySelector('#p1 iframe').at === null",
    );
    c.until(
        &mut r,
        "the box again",
        "document.activeElement?.matches('textarea')",
    );
    c.press(ESCAPE);
    c.until(&mut r, "no box", "!acts.length && !layout.draft");
    in_page(
        &mut r,
        &c,
        "a scroll away",
        "(scrollTo(0, 3000), scrollY === 3000)",
    );
    c.eval("act({ act: 'set_cursor', pane: 1, line: 3 })")
        .unwrap();
    in_page(
        &mut r,
        &c,
        "A in view",
        "(b => b.bottom > 0 && b.top < innerHeight)(document.getElementById('a').getBoundingClientRect())",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: a click in the thread list scrolls back to the element that the user commented on first.
#[test]
fn a_browser_pane_shows_a_picked_thread_again() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c) = with_url(&path, "/rows")?;
    let at = c
        .eval("(b => [b.x + 12, b.y + 12])(document.querySelector('#p1 .view canvas').getBoundingClientRect())")
        .unwrap();
    c.hover(at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    c.until(
        &mut r,
        "the pointer on the page",
        "document.getElementById('p1').at",
    );
    c.press(C);
    c.until(
        &mut r,
        "the comment box",
        "!acts.length && layout.draft && document.activeElement?.matches('textarea')",
    );
    c.type_text("hi");
    c.press(ENTER);
    let on = |sel: &str| {
        format!("!acts.length && document.getElementById('p1').marks?.cur?.[1] === '{sel}'")
    };
    c.until(
        &mut r,
        "the thread",
        &format!(
            "!layout.draft && document.getElementById('p1').threads?.length === 1 && {}",
            on("#a")
        ),
    );
    let first = c
        .eval("document.getElementById('p1').threads[0].line")
        .unwrap();
    r.drive(&["comment", "#d", "a thread", "--pane", "1"]);
    c.until(
        &mut r,
        "the agent's thread",
        "document.getElementById('p1').threads?.length === 2",
    );
    c.press(N);
    c.until(&mut r, "the agent's element", &on("#d"));
    c.eval(&format!(
        "act({{ act: 'set_cursor', pane: 1, line: {first} }})"
    ))
    .unwrap();
    // An element out of view has no tag.
    c.until(&mut r, "the first element", &on("#a"));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: a page that loads while its pane is too small to show it shows the cursor's element once the
/// pane grows.
#[test]
fn a_page_that_loads_in_a_small_pane_shows_the_element_later() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, dir) = with_page(
        &path,
        "<!doctype html>\n<p>Top</p>\n<div style='height: 5000px'></div>\n<p id='end'>End</p>\n",
    )?;
    c.eval("act({ act: 'set_cursor', pane: 1, line: 4 })")
        .unwrap();
    c.until(
        &mut r,
        "the cursor",
        "!acts.length && document.getElementById('p1').line === 4",
    );
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "a\n")?;
    let small = "document.querySelector('#p1 .narrow').offsetHeight > 0";
    r.drive(&[
        "open",
        &file.to_string_lossy(),
        "--split",
        "1",
        "--dir",
        "v",
        "--ratio",
        "88",
    ]);
    c.until(&mut r, "a small pane", small);
    drop(c);
    let c = Client::open(&mut r, &path);
    c.until(
        &mut r,
        "a small pane",
        &format!("document.querySelector('#p1 iframe') && {small}"),
    );
    in_page(
        &mut r,
        &c,
        "the page",
        "document.querySelector('[data-laura-line]') && document.readyState === 'complete'",
    );
    r.drive(&["close", "2"]);
    c.until(&mut r, "a large pane", &format!("!({small})"));
    in_page(
        &mut r,
        &c,
        "the element",
        "(b => b.top >= -1 && b.bottom <= innerHeight + 1)(document.getElementById('end').getBoundingClientRect())",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A new comment scrolls the pane to its card. An empty comment has no card, and a later comment by
/// the agent on that line keeps the user's scroll.
#[test]
fn an_empty_comment_asks_for_no_scroll() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "a.txt", &lines("line"))?;
    hover_line(&mut r, &c, 5);
    c.press(C);
    c.until(&mut r, "the comment box", BOX_OPEN);
    c.press(ENTER);
    c.until(&mut r, "no box", "!acts.length && !layout.draft");
    scroll_to(&c, 2000);
    let top = "document.querySelector('#p1 .rows').scrollTop";
    r.drive(&["comment", "150", "a thread", "--pane", "1"]);
    r.drive(&["comment", "5", "a thread", "--pane", "1"]);
    c.until(
        &mut r,
        "the agent's threads",
        "document.getElementById('p1').threads?.length === 2",
    );
    assert!(c.eval(&format!("{top} > 1500")).unwrap() == json!(true));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A comment on an HTML page leaves no scroll for the diff view, which has the cards.
#[test]
fn a_comment_on_a_page_leaves_the_diff_views_scroll() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    let page: String = (2..=200)
        .map(|n| format!("<p id=l{n}>line {n}</p>\n"))
        .collect();
    let file = committed(dir.path(), "a.html", &format!("<!doctype html>\n{page}"))?;
    std::fs::write(
        &file,
        format!(
            "<!doctype html>\n{}",
            page.replace("line 3<", "line three<")
        ),
    )?;
    r.drive(&["open", &file.to_string_lossy()]);
    in_page(&mut r, &c, "the page", "document.getElementById('l200')");
    c.focus(&mut r, 1);
    in_page(
        &mut r,
        &c,
        "L180",
        "(document.getElementById('l180').scrollIntoView({ block: 'center' }), true)",
    );
    point_at(&mut r, &c, "#l180", 180);
    c.press(C);
    c.until(&mut r, "the comment box", BOX_OPEN);
    c.type_text("hi");
    c.press(ENTER);
    c.until(
        &mut r,
        "the thread",
        "!acts.length && !layout.draft && document.getElementById('p1').threads.length === 1",
    );
    in_page(&mut r, &c, "the top", "(scrollTo(0, 0), scrollY === 0)");
    let (x, y) = on_page(&mut r, &c, "#l8");
    c.click(x, y);
    c.until(
        &mut r,
        "Laura's position",
        "!acts.length && document.getElementById('p1').line === 8",
    );
    c.press(D);
    c.until(&mut r, "L8 in the diff view", &line_in_view(8));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The user opens pane 1's thread list and clicks the row of the thread on `line`.
fn click_in_the_list(line: u32) -> String {
    format!(
        "document.querySelector('#p1 .head .threads').click(); \
         document.querySelector('#p1 .trow[data-th=\"{line}\"]').click();"
    )
}

/// #418: a click in the thread list shows the thread's element whole, also when Laura's position is on
/// the thread already.
#[test]
fn a_click_in_the_thread_list_shows_the_thread_on_a_page() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_page(
        &path,
        "<!doctype html>\n<p>Top</p>\n<div style='height: 5000px'></div>\n<p id='end' style='height: 60px'>End</p>\n",
    )?;
    let shown = "(b => b.top >= 0 && b.bottom <= innerHeight)(document.getElementById('end').getBoundingClientRect())";
    r.drive(&["comment", "4", "a thread", "--pane", "1"]);
    c.press(N);
    in_page(&mut r, &c, "the thread's element", shown);
    // Out of view, and then partly in view.
    for top in [
        "0",
        "scrollY + document.getElementById('end').getBoundingClientRect().top - innerHeight + 20",
    ] {
        in_page(
            &mut r,
            &c,
            "a scroll away",
            &format!("(scrollTo(0, {top}), !{shown})"),
        );
        c.eval(&click_in_the_list(4)).unwrap();
        in_page(&mut r, &c, "the element again", shown);
    }
    assert_eq!(c.errors(), json!([]));
    drop((r, c));

    let (mut r, c) = with_url(&path, "/tall")?;
    r.drive(&["comment", "#end", "a thread", "--pane", "1"]);
    c.press(N);
    // The element's box, `[top, left, bottom, right]`, in the page's height.
    let shown = "(b => b && b[0] >= 0 && b[2] <= document.querySelector('#p1 .view').clientHeight)\
                 (document.getElementById('p1').marks?.cur?.[0])";
    c.until(&mut r, "the thread's element", shown);
    c.press(HOME);
    c.until(&mut r, "a scroll away", &format!("!({shown})"));
    let line = c
        .eval("document.getElementById('p1').threads[0].line")
        .unwrap()
        .as_u64()
        .expect("a line") as u32;
    c.eval(&click_in_the_list(line)).unwrap();
    c.until(&mut r, "the element again", shown);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: a click on a collapsed thread expands it, also when a second click comes before Laura's frame.
#[test]
fn a_second_click_keeps_a_thread_expanded() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "a.txt", &lines("line"))?;
    r.drive(&["comment", "100", "a thread", "--pane", "1"]);
    let state = |shut: bool| {
        format!("!acts.length && document.getElementById('p1').threads?.[0]?.collapsed === {shut}")
    };
    c.press(N);
    c.until(&mut r, "the thread", &state(false));
    c.press(R);
    c.until(&mut r, "the collapsed thread", &state(true));
    c.eval(&click_in_the_list(100).repeat(2)).unwrap();
    c.until(&mut r, "the replies", "!acts.length");
    assert!(!r.tab.panels[&1].threads[0].collapsed, "the thread list");
    assert_eq!(c.errors(), json!([]));
    drop((r, c));

    let (mut r, c) = with_url(&path, "/rows")?;
    r.drive(&["comment", "#b", "a thread", "--pane", "1"]);
    c.press(N);
    c.until(&mut r, "the thread", &state(false));
    c.press(R);
    const PIN: &str = "document.querySelector('#p1 .mk-pin')";
    c.until(
        &mut r,
        "the collapsed thread",
        &format!("{} && {PIN}", state(true)),
    );
    c.eval(&format!("{PIN}.click(); {PIN}.click()")).unwrap();
    c.until(&mut r, "the replies", "!acts.length");
    assert!(!r.tab.panels[&1].threads[0].collapsed, "the pin");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: the agent's first comment in a browser pane, on an element out of view, keeps the page's scroll.
#[test]
fn the_agents_first_comment_keeps_a_browser_panes_scroll() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c) = with_url(&path, "/tall")?;
    let url = c.eval("document.querySelector('#p1 .url').value").unwrap();
    r.drive(&["comment", "#end", "a thread", "--pane", "1"]);
    // Laura's script scrolls before it sends the thread's place.
    c.until(
        &mut r,
        "the thread's place",
        "document.getElementById('p1').marks?.th?.length === 1",
    );
    let mut tools = browser_rig::Tools::attach(&mut r, url.as_str().expect("a URL"));
    let top = tools.call(
        &mut r,
        "Runtime.evaluate",
        json!({"expression": "scrollY", "returnByValue": true}),
    );
    assert_eq!(top["result"]["value"], 0, "{top}");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: `d` in a pane that is too small to show its file shows the cursor's line once the pane grows.
#[test]
fn a_diff_in_a_small_pane_shows_the_cursors_line_later() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    // The diff view shows 200 removed lines above the cursor's line.
    let file = committed(dir.path(), "a.txt", &(lines("old") + &lines("line")))?;
    std::fs::write(&file, lines("line"))?;
    r.drive(&["open", &file.to_string_lossy()]);
    cursor(&mut r, &c, 100);
    let other = dir.path().join("b.txt");
    std::fs::write(&other, "b\n")?;
    r.drive(&[
        "open",
        &other.to_string_lossy(),
        "--split",
        "1",
        "--dir",
        "v",
        "--ratio",
        "88",
    ]);
    let small = "document.querySelector('#p1 .narrow').offsetHeight > 0";
    c.until(&mut r, "a small pane", small);
    r.drive(&["diff", "--pane", "1"]);
    c.until(&mut r, "the diff view", REMOVED);
    r.drive(&["close", "2"]);
    let large = format!("!({small}) && {}", line_in_view(100));
    c.until(&mut r, "L100 in the large pane", &large);
    // The same in one task of the page, so the browser paints no small pane.
    r.drive(&["diff", "--off", "--pane", "1"]);
    c.until(&mut r, "no diff view", &format!("!{REMOVED} && {large}"));
    c.eval("window.take = ws.onmessage; window.held = []; ws.onmessage = e => { held.push(e) }")
        .unwrap();
    let split = ["--split", "1", "--dir", "v", "--ratio", "88"];
    r.drive(&[&["open", &*other.to_string_lossy()], &split[..]].concat());
    r.drive(&["diff", "--pane", "1"]);
    r.drive(&["close", "3"]);
    c.until(
        &mut r,
        "the frames",
        // The diff view's rows, then the layout without pane 3.
        "(at => at >= 0 && held.slice(at).some(e => /\"t\":\"layout\"/.test(e.data) && !/\"id\":3/.test(e.data)))\
         (held.findIndex(e => /data-change/.test(e.data)))",
    );
    c.eval("(ws.onmessage = take, held.forEach(take))").unwrap();
    c.until(
        &mut r,
        "L100 in the diff view",
        &format!("{REMOVED} && {large}"),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}
