//! What a file pane shows when its view changes: `d` keeps the lines in view, and a link flashes its
//! line (#406).

use super::browser_rig::Keystroke;
use super::*;

const D: Keystroke = ("d", "KeyD", 68, 0, "d");

fn lines(name: &str) -> String {
    (1..=200).map(|n| format!("{name} {n}\n")).collect()
}

/// A client on the file `name` with `text` in pane 1, focused, after `laura ready`.
fn with_file(
    chrome: &std::path::Path,
    name: &str,
    text: &str,
) -> Result<(Rig, Client, tempfile::TempDir)> {
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, chrome);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(name);
    std::fs::write(&path, text)?;
    assert_eq!(r.drive(&["open", &path.to_string_lossy()]), "1");
    c.until(
        &mut r,
        "the file's rows",
        "document.querySelector('#p1 .rows > [data-row]')",
    );
    c.focus(&mut r, 1);
    Ok((r, c, dir))
}

/// `el`, an element in pane 1's rows, is in view.
fn in_view(el: &str) -> String {
    format!(
        "((e, v) => !!e && e.top >= v.top - 1 && e.bottom <= v.bottom + 1) \
         (document.querySelector('#p1 .rows {el}')?.getBoundingClientRect(), \
          document.querySelector('#p1 .rows').getBoundingClientRect())"
    )
}

fn line_in_view(line: u32) -> String {
    in_view(&format!("> [data-line=\"{line}\"]"))
}

/// The user scrolls pane 1's rows to `top`.
fn scroll_to(c: &Client, top: u32) {
    c.eval(&format!(
        "document.querySelector('#p1 .rows').scrollTo({{ top: {top}, behavior: 'instant' }})"
    ))
    .unwrap();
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
        "the thread",
        "!acts.length && document.querySelector('#p1 .card.on') && !document.querySelector('#p1 .hl')",
    );
    keeps(&mut r, 102, "the outlined line");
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

/// `open --panel --diff --highlight` in a pane that shows the file flips the diff view on, and shows
/// the highlight: Laura's request comes before the lines in view.
#[test]
fn open_diff_highlight_shows_the_highlight() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    let file = committed(dir.path(), "a.txt", &lines("old"))?;
    std::fs::write(&file, lines("line"))?;
    let file = file.to_string_lossy();
    r.drive(&["open", &file]);
    c.until(&mut r, "the rows", &line_in_view(1));
    r.drive(&[
        "open",
        &file,
        "--panel",
        "1",
        "--diff",
        "--highlight",
        "180",
    ]);
    c.until(
        &mut r,
        "the highlight",
        &format!("{REMOVED} && {}", in_view(".hl")),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A link centers its line and flashes it, also when the line is on screen. `n` flashes nothing.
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
    // The cursor's move draws the row of L100 again, without its class.
    c.until(
        &mut r,
        "L101",
        "!acts.length && document.querySelector('#p1 .rows > [data-line=\"101\"]').matches('.flash')",
    );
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
