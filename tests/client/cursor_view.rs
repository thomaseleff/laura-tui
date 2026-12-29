//! What a file pane shows when its view changes: `d` keeps the lines in view, a link flashes its line,
//! the arrows scroll, an outline stays on its line's text, and the pointer picks the line beside it
//! (#406).

use super::browser_rig::Keystroke;
use super::*;

const D: Keystroke = ("d", "KeyD", 68, 0, "d");
const ARROW_DOWN: Keystroke = ("ArrowDown", "ArrowDown", 40, 0, "");
const ARROW_UP: Keystroke = ("ArrowUp", "ArrowUp", 38, 0, "");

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
/// The banner shows, and the rows sit below it: `--bn` holds the banner's height.
const ROWS_BELOW_BANNER: &str = "(b => b.offsetHeight && document.querySelector('#p1 .rows').offsetTop >= b.offsetTop + b.offsetHeight)(document.querySelector('#p1 .banner'))";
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

/// The box of `line`'s text in pane 1, beside the box of the outline `mk`, in the window's px, as
/// `[dx, dy, dright, dbottom]`. A script reads both at once, before a `scroll` event.
fn outline_vs_text(line: u32, mk: &str) -> String {
    format!(
        "(rows => {{ const t = rows.querySelector(':scope > [data-line=\"{line}\"]'), rs = []; \
           const w = document.createTreeWalker(t, NodeFilter.SHOW_TEXT); \
           for (let n; (n = w.nextNode());) if (!n.parentElement.closest('.g') && n.data.trim()) \
             {{ const r = document.createRange(); r.selectNodeContents(n); rs.push(...r.getClientRects()); }} \
           const o = rows.querySelector(':scope > .marks .mk.{mk}')?.getBoundingClientRect(); \
           if (!o || !rs.length) return null; \
           const b = [Math.min(...rs.map(r => r.left)), Math.min(...rs.map(r => r.top)), \
             Math.max(...rs.map(r => r.right)), Math.max(...rs.map(r => r.bottom))]; \
           return [o.left, o.top, o.right, o.bottom].map((v, i) => Math.round(v - b[i])); }})\
         (document.querySelector('#p1 .rows'))"
    )
}

/// The outline of the thread's line goes around the line's text, and stays there through a scroll, a
/// resize and a frame that draws the rows again.
#[test]
fn an_outline_goes_around_its_lines_text() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, dir) = with_file(&path, "a.txt", &lines("line"))?;
    r.drive(&["comment", "120", "a thread", "--pane", "1"]);
    c.press(N);
    let fits = format!(
        "!acts.length && {}?.join() === '0,0,0,0'",
        outline_vs_text(120, "cur")
    );
    c.until(&mut r, "the outline on L120", &fits);
    for top in [1000, 1900, 2300] {
        let js = format!(
            "document.querySelector('#p1 .rows').scrollTop = {top}; {}",
            outline_vs_text(120, "cur")
        );
        assert_eq!(c.eval(&js), Ok(json!([0, 0, 0, 0])), "at {top}");
    }
    c.resize(900, 700);
    c.until(&mut r, "the outline after a resize", &fits);
    // The agent's edit freezes the pane, and Laura's frame draws the rows again.
    std::fs::write(
        dir.path().join("a.txt"),
        lines("line").replace("line 1\n", "line one\n"),
    )?;
    c.until(
        &mut r,
        "the frozen pane",
        "layout.panes.find(p => p.id === 1)?.frozen",
    );
    // The banner shows and the rows move below it: a freeze logs no ResizeObserver loop (#431).
    c.until(&mut r, "the rows below the banner", ROWS_BELOW_BANNER);
    c.until(&mut r, "the outline after the frame", &fits);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A scroll moves the outline under the pointer, and the cursor's outline keeps its element.
#[test]
fn a_scroll_keeps_the_outlines_elements() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "a.txt", &lines("line"))?;
    r.drive(&["comment", "20", "a thread", "--pane", "1"]);
    c.press(N);
    c.until(
        &mut r,
        "the outline on L20",
        "!acts.length && document.querySelector('#p1 .rows > .marks .mk.cur')",
    );
    c.eval("document.querySelector('#p1 [data-act=cm]').click()")
        .unwrap();
    let at = c.until(
        &mut r,
        "comment mode",
        "document.getElementById('p1').classList.contains('comment-mode') \
         && (b => [b.x + 20, b.y + b.height / 2])(document.querySelector('#p1 .rows > [data-line=\"10\"]').getBoundingClientRect())",
    );
    let (x, y) = (at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    c.hover(x, y);
    c.until(
        &mut r,
        "the outline under the pointer",
        &format!("{}?.join() === '0,0,0,0'", outline_vs_text(10, "hov")),
    );
    // A property, not an attribute, which would make the element unequal to the next paint's.
    c.eval("document.querySelector('#p1 .rows > .marks .mk.cur').kept = 1")
        .unwrap();
    scroll_to(&c, 100);
    let under =
        format!("document.elementFromPoint({x}, {y})?.closest('[data-line]')?.dataset.line");
    let line = c
        .until(
            &mut r,
            "another line under the pointer",
            &format!("(l => l !== '10' && l)({under})"),
        )
        .as_str()
        .unwrap()
        .parse::<u32>()?;
    c.until(
        &mut r,
        "the outline on the new line",
        &format!("{}?.join() === '0,0,0,0'", outline_vs_text(line, "hov")),
    );
    assert_eq!(
        c.eval("document.querySelector('#p1 .rows > .marks .mk.cur')?.kept"),
        Ok(json!(1)),
        "the cursor's outline keeps its element"
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// `↑` and `↓` scroll a file pane and leave its cursor where it is.
#[test]
fn arrow_keys_scroll_a_file_pane() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "a.txt", &lines("line"))?;
    let cursor = c
        .eval("document.querySelector('#p1 .rows').dataset.cursor")
        .unwrap();
    let top = "document.querySelector('#p1 .rows').scrollTop";
    c.press(ARROW_DOWN);
    c.press(ARROW_DOWN);
    c.until(&mut r, "the scroll down", &format!("{top} >= 90"));
    c.press(ARROW_UP);
    c.press(ARROW_UP);
    c.until(&mut r, "the scroll up", &format!("{top} === 0"));
    assert_eq!(
        c.eval("[document.querySelector('#p1 .rows').dataset.cursor, acts.length, layout.focus]"),
        Ok(json!([cursor, 0, 1]))
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The diff view takes no comment, so `d` turns comment mode off and hides its button.
#[test]
fn the_diff_view_turns_comment_mode_off() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    let file = committed(dir.path(), "a.txt", "one\ntwo\n")?;
    std::fs::write(&file, "one\nTWO\n")?;
    r.drive(&["open", &file.to_string_lossy()]);
    c.until(&mut r, "the rows", &line_in_view(1));
    c.focus(&mut r, 1);
    c.eval("document.querySelector('#p1 [data-act=cm]').click()")
        .unwrap();
    let on = "document.getElementById('p1').classList.contains('comment-mode')";
    c.until(&mut r, "comment mode", on);
    c.press(D);
    c.until(
        &mut r,
        "the diff view, with no comment mode",
        &format!(
            "!acts.length && {REMOVED} && !{on} \
             && !document.querySelector('#p1 [data-act=cm]').checkVisibility()"
        ),
    );
    c.press(D);
    c.until(
        &mut r,
        "the file, with no comment mode",
        &format!(
            "!acts.length && !{REMOVED} && !{on} \
             && document.querySelector('#p1 [data-act=cm]').checkVisibility()"
        ),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A thread's line and the cursor's line show as the other lines do: only the outline marks them.
#[test]
fn a_thread_keeps_its_line_plain() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    for name in ["a.txt", "a.md"] {
        let (mut r, c, _dir) = with_file(&path, name, "one\n\ntwo\n\nthree\n")?;
        r.drive(&["comment", "3", "a thread", "--pane", "1"]);
        c.press(N);
        c.until(
            &mut r,
            "the thread on the cursor's line",
            "!acts.length && document.querySelector('#p1 .rows > .cur[data-line=\"3\"]') \
             && document.querySelector('#p1 .rows > .marks .mk.cur')",
        );
        let looks = |line: u32| {
            c.eval(&format!(
                "(e => [e, e.querySelector('.g')].map(e => getComputedStyle(e).backgroundColor)) \
                 (document.querySelector('#p1 .rows > [data-line=\"{line}\"]'))"
            ))
        };
        assert_eq!(looks(3), looks(5), "{name}");
        assert_eq!(c.errors(), json!([]));
    }
    Ok(())
}

/// Pane 1's outline `.mk.{mk}` is as high as `line`'s row.
fn outline_on_row(line: u32, mk: &str) -> String {
    format!(
        "(o => !!o && (r => Math.round(o.top) === Math.round(r.top) && Math.round(o.bottom) === Math.round(r.bottom)) \
           (document.querySelector('#p1 .rows > [data-line=\"{line}\"]').getBoundingClientRect())) \
         (document.querySelector('#p1 .rows > .marks .mk.{mk}')?.getBoundingClientRect())"
    )
}

/// A blank line and a line of only spaces each take a comment, from `c` and from a click in comment
/// mode, and show their outline (#406, #428).
#[test]
fn a_blank_line_takes_a_comment_and_an_outline() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "a.txt", "one\n\n  \nfour\n")?;
    let draft_on = |line: u32| {
        format!(
            "!acts.length && layout.draft?.line === {line} && document.activeElement?.matches('.draft textarea')"
        )
    };
    let no_draft = "!acts.length && !layout.draft";
    for line in [2, 3] {
        point_at_line(&mut r, &c, line as usize);
        c.press(C);
        c.until(&mut r, "the comment's box from c", &draft_on(line));
        c.press(ESCAPE);
        c.until(&mut r, "no box", no_draft);
    }
    c.eval("document.querySelector('#p1 [data-act=cm]').click()")
        .unwrap();
    // Left of the comment mode's hint, which floats over the middle of the top lines.
    let at = c.until(
        &mut r,
        "comment mode",
        "document.getElementById('p1').classList.contains('comment-mode') \
         && (b => [b.x + 20, b.y + b.height / 2])(document.querySelector('#p1 .rows > [data-line=\"2\"]').getBoundingClientRect())",
    );
    let (x, y) = (at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    c.hover(x, y);
    c.until(
        &mut r,
        "the outline under the pointer",
        &outline_on_row(2, "hov"),
    );
    c.click(x, y);
    c.until(&mut r, "the comment's box from a click", &draft_on(2));
    c.press(ESCAPE);
    c.until(&mut r, "no box", no_draft);

    r.drive(&["comment", "2", "a thread", "--pane", "1"]);
    c.press(N);
    c.until(
        &mut r,
        "the outline on the blank line",
        &outline_on_row(2, "cur"),
    );

    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A code block's line that the user scrolled out of view, or that is indented past it, and a list
/// item with a table wider than the pane, each take a comment and keep their outline in the block's
/// view (#406, #428).
#[test]
fn a_code_line_out_of_view_keeps_its_outline_in_view() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    // Line 3 is the code block's blank line, line 4 is wider than the pane, line 5's text starts
    // right of the block's view, and line 8 is a list item with a table wider than the pane.
    let cells = |s: &str| (0..30).map(|i| format!("| {s}{i} ")).collect::<String>() + "|";
    let (mut r, c, _dir) = with_file(
        &path,
        "a.md",
        &format!(
            "```\nx\n\n{}\n{}z\n```\n\n- a\n\n  {}\n  {}\n  {}\n",
            "y".repeat(400),
            " ".repeat(200),
            cells("head"),
            "|---".repeat(30) + "|",
            cells("cell"),
        ),
    )?;
    let draft_on = |line: u32| {
        format!(
            "!acts.length && layout.draft?.line === {line} && document.activeElement?.matches('.draft textarea')"
        )
    };
    let no_draft = "!acts.length && !layout.draft";
    c.eval("document.querySelector('#p1 [data-act=cm]').click()")
        .unwrap();
    // The user scrolls the code block sideways, past the start of its lines, and points at its left.
    let scrolled_at = |line: u32| {
        format!(
            "document.getElementById('p1').classList.contains('comment-mode') \
             && (pre => (pre.scrollLeft = 300, pre.scrollLeft === 300) \
               && (p => (b => b.height && [p.x + 20, b.y + b.height / 2])(pre.querySelector('[data-line=\"{line}\"]').getBoundingClientRect())) \
               (pre.getBoundingClientRect()))(document.querySelector('#p1 pre'))"
        )
    };
    for line in [3, 2] {
        let at = c.until(
            &mut r,
            "comment mode on the code block, scrolled",
            &scrolled_at(line),
        );
        c.click(at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
        c.until(
            &mut r,
            "the comment's box on the scrolled code line",
            &draft_on(line),
        );
        c.press(ESCAPE);
        c.until(&mut r, "no box", no_draft);
    }

    r.drive(&["comment", "2", "a thread", "--pane", "1"]);
    c.press(N);
    // The outline is as high as the line's text, and sits at the block's left edge.
    c.until(
        &mut r,
        "the outline on the scrolled code line, at the block's left",
        "(pre => (pre.scrollLeft = 300, pre.scrollLeft === 300) \
           && (o => !!o && (r => Math.round(o.top) === Math.round(r.top) && Math.round(o.bottom) === Math.round(r.bottom) \
                 && Math.abs(o.left - pre.getBoundingClientRect().left) <= 1) \
               ((g => (g.selectNodeContents(pre.querySelector('[data-line=\"2\"]')), g.getBoundingClientRect()))(document.createRange()))) \
             (document.querySelector('#p1 .rows > .marks .mk.cur')?.getBoundingClientRect()))(document.querySelector('#p1 pre'))",
    );

    // The block shows its left part, and the user points at line 5: its outline stays in the block.
    let at = c.until(
        &mut r,
        "line 5 of the code block, at its left",
        "(pre => (pre.scrollLeft = 0, pre.scrollLeft === 0) \
           && (p => (b => b.height && [p.x + 20, b.y + b.height / 2])(pre.querySelector('[data-line=\"5\"]').getBoundingClientRect())) \
           (pre.getBoundingClientRect()))(document.querySelector('#p1 pre'))",
    );
    c.hover(at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    // One cell at the block's right edge, nearest the line's text.
    let at_right = |mk: &str| {
        format!(
            "(pre => (pre.scrollLeft = 0, pre.scrollLeft === 0) \
               && (p => (o => !!o && o.left >= p.left - 1 && Math.abs(o.right - p.right) <= 1) \
                 (document.querySelector('#p1 .rows > .marks .mk.{mk}')?.getBoundingClientRect())) \
               (pre.getBoundingClientRect()))(document.querySelector('#p1 pre'))"
        )
    };
    c.until(
        &mut r,
        "the outline of line 5, in the block",
        &at_right("hov"),
    );
    r.drive(&["comment", "5", "a thread", "--pane", "1"]);
    c.press(N);
    c.until(
        &mut r,
        "the outline of line 5 after n, in the block",
        &at_right("cur"),
    );

    // The user scrolls the table sideways and points at the list item: its outline stays in the item.
    let at = c.until(
        &mut r,
        "the list item, its table scrolled",
        "(t => (t.scrollLeft = 300, t.scrollLeft === 300) \
           && (b => [b.left + 3, b.top + 8])(document.querySelector('#p1 li').getBoundingClientRect())) \
         (document.querySelector('#p1 li table'))",
    );
    let (x, y) = (at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    c.hover(x, y);
    c.until(
        &mut r,
        "the outline of the list item, in the item",
        "(t => (t.scrollLeft = 300, t.scrollLeft === 300) \
           && (o => !!o && o.left >= document.querySelector('#p1 li').getBoundingClientRect().left - 1 \
                 && o.right <= t.getBoundingClientRect().right + 1) \
             (document.querySelector('#p1 .rows > .marks .mk.hov')?.getBoundingClientRect())) \
         (document.querySelector('#p1 li table'))",
    );
    c.click(x, y);
    c.until(&mut r, "the comment's box on the list item", &draft_on(8));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A markdown file with each kind of block: front matter, lists nested and loose, an item whose text
/// goes on below its list, code, tables and quotes inside items and on their own, quotes with a
/// list, code, a table, raw HTML, a rule or a quote before their last paragraph, footnotes,
/// definitions, hard breaks, long wrapped lines, and a code block and tables wider than the pane.
fn every_block() -> String {
    let cols = |s: &str| (0..30).map(|i| format!("| {s}{i} ")).collect::<String>() + "|";
    let table = [cols("head"), "|---".repeat(30) + "|", cols("cell")];
    let indent = |by: &str| {
        table
            .iter()
            .map(|l| format!("{by}{l}\n"))
            .collect::<String>()
    };
    let long = format!("{}{}", " ".repeat(120), "c".repeat(200));
    let words = "words that wrap ".repeat(20);
    format!(
        "---\ntitle: front matter\ntags: [a, b]\n---\n\n# Heading\n\n\
         A paragraph that is long enough to wrap across more than one row of the pane, with `code` and a [link](b.md).\n\n\
         ![an image](missing.png)\n\n---\n\n\
         - one item\n- two\n  - nested one\n  - nested two\n    - nested three\n\
         - a parent\n  - a child\n\n  more of the parent\n- [ ] a task\n\n\
         1. first\n2. second\n\n\
         - a loose item\n\n  with a second paragraph\n\n\
         - an item with code\n\n  ```\n  {long}\n  ```\n\n\
         - an item with a table\n\n{}\n\
         - an item with a quote\n\n  > quoted in an item\n\n\
         > A quote.\n\n> - a list in a quote\n> - two\n\n> ```\n> code in a quote\n> ```\n\n> > A nested quote.\n\n\
         ```js\nconst a = 1;\n\n        const indented = 2;\n{long}\n```\n\n    indented code\n    second line\n\n\
         | narrow | table |\n|---|---|\n| 1 | 2 |\n\n{}\n\
         <div>\nraw html\n</div>\n\nTerm\n: Definition.\n\n> A quote with a list.\n>\n> - one\n> - two\n>\n> more of the quote\n\n\
         > A quote with code.\n>\n> ```\n> quoted code\n> ```\n>\n> more after the code\n\n\
         > A quote with a table.\n>\n> | a | b |\n> |---|---|\n> | 1 | 2 |\n>\n> more after the table\n\n\
         > A quote with a wide table.\n>\n{}>\n> more after the wide table\n\n\
         > A quote with wide code.\n>\n> ```\n> {long}\n> ```\n>\n> more after the wide code\n\n\
         > A quote with html.\n>\n> <div>\n> raw in a quote\n> </div>\n>\n> more after the html\n\n\
         > A quote with a rule.\n>\n> ---\n>\n> more after the rule\n\n\
         > # A heading in a quote\n> text\n\n\
         > A quote with a nested quote.\n>\n> > nested\n> > - a list in it\n>\n> more after the nested quote\n\n\
         > - a list first in a quote\n>   - nested\n>\n>   more of the item\n> - two\n>\n> a paragraph after the list\n\n\
         > - a list before a table\n> - two\n>\n> | a | b |\n> |---|---|\n> | 1 | 2 |\n>\n> after the table\n\n\
         > ```\n> code first in a quote\n> ```\n>\n> then a paragraph\n\n\
         > [!NOTE]\n> An alert.\n\n> A long quote with {words}\n\n\
         - an item with a quote and more\n\n  > quoted\n  > more quoted\n\n  after the quote\n\n\
         - an item with code and more\n\n  ```\n  item code\n  ```\n\n  after the code\n\n\
         - an item with a table and more\n\n  | a | b |\n  |---|---|\n  | 1 | 2 |\n\n  after the table\n\n\
         - - a list with no text before it\n  - two\n\n-\n  - an empty parent's child\n  - two\n\n\
         - para one\n\n  para two\n\n  para three\n\n- loose a\n\n- loose b\n\n\
         - [x] a done task\n  - [ ] a nested task\n\n3. three\n4. four\n   1. nested ordered\n\n\
         - outer\n  1. ordered in unordered\n     - deeper {words}\n\n  after the nested lists {words}\n\n\
         - # a heading in an item\n\n- ```\n  code first in an item\n  ```\n\n- ![an image only](missing.png)\n\n\
         -\n- after an empty item\n\n- a hard  \n  break in an item\n\n\
         ## Heading two\n\n### Heading three\n\nSetext one\n==========\n\nSetext two\n----------\n\n# A long heading with {words}\n\n***\n\n\
         Text with ![inline](missing.png) image and more text.\n\n\
         Text with a note[^1].\n\n[^1]: The note,\n    continued.\n\nNote[^2].\n\n[^2]: - a list in a footnote\n    - two\n\n\
         Term one\n: First definition.\n: Second definition.\n\nTerm two\n: - a list in a definition\n  - two\n\n\
         line one  \nline two\\\nline three\n\n<table>\n<tr><td>raw table</td></tr>\n</table>\n\n\
         <details>\n<summary>sum</summary>\n\ntext inside\n\n</details>\n\n$$\nx = y\n$$\n\n\
         | narrow | with a long cell |\n|---|---|\n| 1 | {words} |\n|   | an empty cell |\n\n\
         ```\nblank inside\n\n\nafter blanks\n   \n```\n\n~~~\ntilde fence\n~~~\n\n1000. a big start\n\nThe end.\n",
        indent("  "),
        indent(""),
        indent("> "),
    )
}

/// A client on [`every_block`] in pane 1, in a tall window, in comment mode.
fn every_block_in_comment_mode(
    chrome: &std::path::Path,
) -> Result<(Rig, Client, tempfile::TempDir)> {
    let (mut r, c, dir) = with_file(chrome, "a.md", &every_block())?;
    c.resize(1000, 4000);
    c.eval("document.querySelector('#p1 [data-act=cm]').click()")
        .unwrap();
    c.until(
        &mut r,
        "comment mode, with the pane at the window's height",
        "document.getElementById('p1').classList.contains('comment-mode') \
         && document.querySelector('#p1 .rows').clientHeight > 3000",
    );
    Ok((r, c, dir))
}

/// For each point of a grid over pane 1's rows scrolled to `top`, from `from` to `to` px below the
/// view's top, with each wide block scrolled sideways by `side` of its width: the line that the web
/// app picks (`lineAt`), and each break of the rule, by kind. The rule, measured from the DOM apart
/// from the web app's code: of the lines of the block under the pointer, the pointer picks the
/// innermost one whose own text is at its height, else the nearest one by height; a block's first
/// line with no element of its own has the rows above the block's second line; a block's text
/// outside its lines belongs to its first line. The line's box (`lineBox`) holds its text in view and
/// no more, and stays in its block's view.
const SWEEP: &str = r#"(async (side, top, from, to) => {
  const { lineAt, lineBox } = await import('/pages.js');
  const el = document.getElementById('p1'), rows = el.querySelector('.rows'), R = rows.getBoundingClientRect();
  rows.scrollTop = top;
  const wide = [...rows.querySelectorAll('pre, table')].filter(e => e.scrollWidth > e.clientWidth + 1);
  for (const w of wide) w.scrollLeft = (w.scrollWidth - w.clientWidth) * side;
  const breaks = new Map(), add = (k, v) => breaks.has(k) ? breaks.get(k).n++ : breaks.set(k, { n: 1, ...v });
  // The window's part that shows `e`: the rows, cut by each wide block around `e`.
  const view = e => wide.filter(w => w !== e && w.contains(e)).map(w => w.getBoundingClientRect())
    .reduce((v, b) => ({ l: Math.max(v.l, b.left), r: Math.min(v.r, b.right) }), { l: R.left, r: R.right });
  // The line that holds element `e`: the nearest line around it. A block's text outside its lines
  // has no source line of its own, so its block's first line holds it.
  const holder = e => (l => l.matches('.rows > *') ? linesOf(l)[0] : l)(e.closest('[data-line]'));
  // Line `t`'s own text, past the gutter, and its images, also on the other rows of a wrapped line;
  // `seen`: only what the view shows.
  const text = (t, seen) => {
    const out = [], u = t.closest('.rows > [data-line]');
    const us = u.matches('.row') ? [...rows.querySelectorAll(':scope > .row:not(.gap)')].filter(r => r.dataset.line === t.dataset.line) : [u];
    const mine = e => u.matches('.row') || holder(e) === t;
    for (const r0 of us) for (let w = document.createTreeWalker(r0, NodeFilter.SHOW_TEXT), n = w.nextNode(); n; n = w.nextNode()) {
      const p = n.parentElement, from = n.data.search(/\S/);
      if (from < 0 || p.closest('.g') || !mine(p)) continue;
      const g = document.createRange(), v = seen ? view(p) : { l: -Infinity, r: Infinity };
      g.setStart(n, from);
      g.setEnd(n, n.data.trimEnd().length);
      for (const r of g.getClientRects()) if (r.width && r.right > v.l + 1 && r.left < v.r - 1)
        out.push({ left: Math.max(r.left, v.l), right: Math.min(r.right, v.r), top: r.top, bottom: r.bottom });
    }
    for (const e of u.querySelectorAll('img, input, hr')) if (mine(e)) out.push(e.getBoundingClientRect());
    return out;
  };
  const lines = new Map(), bands = new Map();
  // The lines of block `u`. A block's first line is its own only when no element inside it carries it.
  const linesOf = u => lines.get(u) ?? lines.set(u, (ls => ls[0]?.dataset.line === u.dataset.line ? ls : [u, ...ls])([...u.querySelectorAll('[data-line]')])).get(u);
  // Where line `t` of block `u` is, by height: its own text, else its element. A table's row is as
  // high as its cells. A block's first line with no element of its own also has the rows above the
  // block's second line.
  const bandsOf = (t, u) => bands.get(t) ?? bands.set(t, (() => {
    const ls = linesOf(u), b = t.getBoundingClientRect();
    const rs = t.matches('tr') ? [] : text(t, false).map(r => [r.top, r.bottom]);
    if (t === u && ls[0] === u && ls.length > 1) rs.push([-Infinity, ls[1].getBoundingClientRect().top]);
    return rs.length ? rs : [[b.top, b.bottom]];
  })()).get(t);
  const far = (t, u, y) => Math.min(...bandsOf(t, u).map(([a, b]) => Math.max(0, a - y, y - b)));
  const boxed = new Set();
  for (let y = R.top + Math.max(1, from); y < Math.min(R.bottom - 1, R.top + to); y += 3)
    for (let x = R.left + 1; x < R.right - 1; x += 30) {
      const u = document.elementFromPoint(x, y)?.closest('.rows > [data-line]');
      if (!u || u.matches('.gap')) continue;
      const t = lineAt(el, { clientX: x, clientY: y }), at = { x: x | 0, y: (y - R.top + rows.scrollTop) | 0 };
      if (!t) { add(`L${u.dataset.line}'s block picks no line`, at); continue; }
      const ls = linesOf(u);
      if (!ls.includes(t)) { add(`L${u.dataset.line}'s block is picked, not a line in it`, at); continue; }
      const best = ls.reduce((a, l) => far(l, u, y) < far(a, u, y) ? l : a);
      const inner = ls.find(l => l !== t && t.contains(l) && bandsOf(l, u).some(([a, b]) => a + 1 < y && y < b - 1));
      if (inner || far(t, u, y) > far(best, u, y) + 2)
        add(`L${t.dataset.line} is not beside the pointer (L${(inner ?? best).dataset.line} is)`, at);
      if (boxed.has(t)) continue;
      boxed.add(t);
      const b = lineBox(t), v = view(t), seen = text(t, true), own = seen.filter(r => r.bottom > R.top && r.top < R.bottom);
      if (b.left < v.l - 1 || b.right > v.r + 1) add(`L${t.dataset.line}'s box is outside its view`, at);
      if (own.length && !own.some(r => r.left < b.right + 1 && r.right > b.left - 1 && r.top < b.bottom + 1 && r.bottom > b.top - 1))
        add(`L${t.dataset.line}'s box misses its text`, at);
      if (own.some(r => r.left < b.left - 2 || r.right > b.right + 2 || r.top < b.top - 2 || r.bottom > b.bottom + 2))
        add(`L${t.dataset.line}'s box cuts its text`, at);
      // A code block, a table or a table's row with no line inside it counts whole.
      const all = [...seen, ...[...u.querySelectorAll('pre, table, tr')].filter(e => holder(e) === t && !e.querySelector('[data-line]')).map(e => e.getBoundingClientRect())];
      if (seen.length && (b.top < Math.min(...all.map(r => r.top)) - 2 || b.bottom > Math.max(...all.map(r => r.bottom)) + 2))
        add(`L${t.dataset.line}'s box holds more than its text`, at);
    }
  return [...breaks].map(([k, v]) => `${k}: ${v.n} points, first at x ${v.x}, y ${v.y}`);
})"#;

/// [`SWEEP`] over pane 1's rows, a view and a slice of it at a time, so that each call ends within
/// `eval`'s deadline.
fn sweep(c: &Client, side: f64) -> Vec<Value> {
    let size = c
        .eval("(r => [r.scrollHeight, r.clientHeight])(document.querySelector('#p1 .rows'))")
        .unwrap();
    let (height, view) = (size[0].as_u64().unwrap(), size[1].as_u64().unwrap());
    let mut breaks = vec![];
    for top in (0..height).step_by(view as usize) {
        for from in (0..view).step_by(1500) {
            let js = format!("({SWEEP})({side}, {top}, {from}, {})", from + 1500);
            breaks.extend(c.eval(&js).unwrap().as_array().unwrap().clone());
        }
    }
    breaks
}

/// In comment mode, each point of a markdown pane picks the line beside it, for the outline, a click
/// and `c`: a block's padding, a code block's gutter and a nested item's bullet go to the line at
/// their height, and the outline goes around that line's text, in its block's view (#406).
#[test]
fn each_point_of_a_markdown_pane_picks_the_line_beside_it() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (_r, c, _dir) = every_block_in_comment_mode(&path)?;
    for side in [0.0, 0.5, 1.0] {
        assert_eq!(
            sweep(&c, side),
            Vec::<Value>::new(),
            "with the wide blocks scrolled {side} of the way"
        );
    }
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The middle of the first text in the element `el`, past its gutter, as `[x, y]` in the window's px.
fn text_middle(el: &str) -> String {
    format!(
        "(w => {{ for (let s; (s = w.nextNode());) {{ const from = s.data.search(/\\S/), g = document.createRange(); \
           if (from < 0 || s.parentElement.closest('.g')) continue; \
           g.setStart(s, from); g.setEnd(s, s.data.trimEnd().length); \
           const b = g.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; }} }}) \
         (document.createTreeWalker({el}, NodeFilter.SHOW_TEXT))"
    )
}

/// The user points beside a line, in a block's padding, a code block's or a table's gutter or a
/// nested item's bullet: the line shows its outline, and `c` and a click comment on it (#406).
#[test]
fn a_point_beside_a_line_outlines_the_line_and_a_click_comments_on_it() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = every_block_in_comment_mode(&path)?;
    // Each point, as JS that gives `[x, y]`, and the line beside it.
    let line = |n: u32| format!("document.querySelector('#p1 .rows [data-line=\"{n}\"]')");
    let gutter = "document.querySelector('#p1 .rows .g').getBoundingClientRect().left + 4";
    let mid = |n: u32| {
        format!(
            "(b => b.top + b.height / 2)({}.getBoundingClientRect())",
            line(n)
        )
    };
    let points = [
        // The list block's top padding, above its item's text.
        (
            format!(
                "(b => [b.left + 8, b.top + 2])({}.closest('.blk').getBoundingClientRect())",
                line(14)
            ),
            14,
        ),
        // The code block's gutter beside its third line.
        (format!("[{gutter}, {}]", mid(62)), 62),
        // The gap left of a nested item's bullet, inside its parent item.
        (
            format!(
                "[{}.getBoundingClientRect().left + 2, {}]",
                line(15),
                mid(16)
            ),
            16,
        ),
        // The table's gutter beside its body row.
        (format!("[{gutter}, {}]", mid(71)), 71),
    ];
    for (at, n) in points {
        let at = c.eval(&at).unwrap();
        let (x, y) = (at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
        c.hover(x, y);
        // The tag names the line, and the outline holds the middle of the line's first text.
        c.until(
            &mut r,
            &format!("the outline of L{n}"),
            &format!(
                "document.querySelector('#p1 .rows > .marks .mk-tag')?.textContent === 'L{n}' \
                 && ((o, [x, y]) => !!o && o.left <= x && x <= o.right && o.top <= y && y <= o.bottom) \
                   (document.querySelector('#p1 .rows > .marks .mk.hov')?.getBoundingClientRect(), {})",
                text_middle(&line(n))
            ),
        );
        c.press(C);
        c.until(
            &mut r,
            &format!("the comment's box on L{n} from c"),
            &format!("!acts.length && layout.draft?.line === {n}"),
        );
        c.press(ESCAPE);
        c.until(&mut r, "no box", "!acts.length && !layout.draft");
        c.click(x, y);
        c.until(
            &mut r,
            &format!("the comment's box on L{n}"),
            &format!("!acts.length && layout.draft?.line === {n}"),
        );
        c.press(ESCAPE);
        c.until(&mut r, "no box", "!acts.length && !layout.draft");
    }
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The outline of a thread on an image that fails to load goes around the image's alt text, not a
/// dot where the image was before it failed (#406).
#[test]
fn a_thread_on_a_broken_image_outlines_the_image() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "a.md", "# Title\n\n![an image](missing.png)\n")?;
    r.drive(&["comment", "3", "a thread", "--pane", "1"]);
    c.press(N);
    c.until(
        &mut r,
        "the outline around the broken image",
        "!acts.length && ((o, i) => !!o && i?.complete && (b => b.width > 0 \
           && o.left <= b.left + 1 && b.right <= o.right + 1 && o.top <= b.top + 1 && b.bottom <= o.bottom + 1) \
           (i.getBoundingClientRect())) \
           (document.querySelector('#p1 .rows > .marks .mk.cur')?.getBoundingClientRect(), \
            document.querySelector('#p1 .rows img'))",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A freeze with no other resize in its frame logs no ResizeObserver loop (#431).
#[test]
fn a_freeze_logs_no_resize_loop() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, dir) = with_file(&path, "a.txt", &lines("line"))?;
    r.drive(&["comment", "120", "a thread", "--pane", "1"]);
    c.until(
        &mut r,
        "the thread",
        "document.querySelector('#p1 .rows .inl') !== null",
    );
    std::fs::write(
        dir.path().join("a.txt"),
        lines("line").replace("line 1\n", "line one\n"),
    )?;
    c.until(&mut r, "the rows below the banner", ROWS_BELOW_BANNER);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}
