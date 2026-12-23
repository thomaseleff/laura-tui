use super::cursor_view::D;
use super::*;

/// Pane 1's outline `cls` (`cur` or `hov`) as `[left, top, right, bottom]`, or `null`.
fn mark(cls: &str) -> String {
    format!(
        "(m => m && (b => [b.left, b.top, b.right, b.bottom])(m.getBoundingClientRect())) \
         (document.querySelector('#p1 > .marks .mk.{cls}'))"
    )
}

/// The box around the text that `sel` finds in pane 1's rows, without the gutter, as [`mark`].
fn text_box(sel: &str) -> String {
    format!(
        "(() => {{ const rs = []; \
           for (const e of document.querySelectorAll('#p1 .rows {sel}')) {{ \
             const w = document.createTreeWalker(e, NodeFilter.SHOW_TEXT); \
             while (w.nextNode()) {{ \
               if (w.currentNode.parentElement.closest('.g') || !w.currentNode.data.trim()) continue; \
               const g = document.createRange(), t = w.currentNode.data; \
               g.setStart(w.currentNode, t.search(/\\S/)); g.setEnd(w.currentNode, t.trimEnd().length); \
               rs.push(...g.getClientRects()); \
             }} \
           }} \
           return [Math.min(...rs.map(r => r.left)), Math.min(...rs.map(r => r.top)), \
                   Math.max(...rs.map(r => r.right)), Math.max(...rs.map(r => r.bottom))]; }})()"
    )
}

/// `a` and `b` are boxes within a pixel of each other.
fn same(a: &str, b: &str) -> String {
    format!("((a, b) => !!a && a.every((n, i) => Math.abs(n - b[i]) <= 1))({a}, {b})")
}

/// The tags over pane 1's rows.
const TAGS: &str = "[...document.querySelectorAll('#p1 > .marks .mk-tag')].map(t => t.textContent)";

const ON: &str = "document.getElementById('p1').classList.contains('comment-mode')";

/// Comment mode on in pane 1, with its **Comment mode** button.
#[track_caller]
pub(super) fn comment_mode(r: &mut Rig, c: &Client) {
    c.eval(CM).expect("the button");
    c.until(r, "comment mode", &format!("!acts.length && {ON}"));
}

const CM: &str = "document.querySelector('#p1 .head [data-act=cm]').click()";

/// A client on pane 1, focused, with `text` in `name`, after `laura ready`.
pub(super) fn with_file(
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

/// A client on the HTML page `html` in pane 1, focused, after `laura ready`.
pub(super) fn with_page(
    chrome: &std::path::Path,
    html: &str,
) -> Result<(Rig, Client, tempfile::TempDir)> {
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, chrome);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("page.html");
    std::fs::write(&path, html)?;
    assert_eq!(r.drive(&["open", &path.to_string_lossy()]), "1");
    c.until(
        &mut r,
        "the page loaded, at the page's size",
        &format!("'rect' in (document.querySelector('#p1 iframe') ?? {{}}) && {AT_COLS}"),
    );
    c.focus(&mut r, 1);
    Ok((r, c, dir))
}

/// Pane 1's cursor goes to the agent's new thread on `line`, so Laura outlines the line.
#[track_caller]
fn thread_on(r: &mut Rig, c: &Client, line: u32) {
    r.drive(&["comment", &line.to_string(), "a thread", "--pane", "1"]);
    c.eval(&format!(
        "act({{ act: 'set_cursor', pane: 1, line: {line} }})"
    ))
    .expect("the cursor");
}

/// Pane 1 drops its threads, so that it can take another file.
#[track_caller]
fn no_threads(r: &mut Rig, c: &Client) {
    c.eval("act({ act: 'refresh', pane: 1 })").unwrap();
    c.until(
        r,
        "no threads",
        "!acts.length && !document.querySelector('#p1 .card')",
    );
}

/// The middle of the element that `sel` finds.
fn middle(c: &Client, sel: &str) -> (f64, f64) {
    let at = c
        .eval(&format!(
            "(b => [b.x + b.width / 2, b.y + b.height / 2])(document.querySelector('{sel}').getBoundingClientRect())"
        ))
        .unwrap();
    (at[0].as_f64().unwrap(), at[1].as_f64().unwrap())
}

/// The kind of the open draft, which Laura has taken.
fn drafting(kind: &str) -> String {
    format!(
        "!acts.length && layout.draft?.kind === '{kind}' && document.activeElement?.matches('textarea')"
    )
}

const NO_DRAFT: &str = "!acts.length && !layout.draft";

/// #406: Laura outlines a line only while the user comments on it or when it has the thread that the
/// user went to: not in a new pane, after a click, after a cancelled comment, or under a review body.
#[test]
fn a_file_pane_outlines_only_a_comment_and_a_thread() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "a.txt", "one\ntwo\nthree\n")?;
    let cur = mark("cur");
    let none = |r: &mut Rig, what: &str, state: &str| {
        c.until(r, what, &format!("{state} && !{cur}"));
    };
    let on_three = format!("{} && !{ON}", same(&cur, &text_box("> [data-line=\"3\"]")));
    none(&mut r, "a new pane", NO_DRAFT);
    let (x, y) = middle(&c, "#p1 .rows > [data-line=\"3\"]");
    c.click(x, y);
    none(&mut r, "a click", "!acts.length");
    assert_eq!(r.tab.panels[&1].cursor, 2, "the click reached Laura");
    comment_on(&mut r, &c, 3);
    c.until(
        &mut r,
        "the outline of the comment",
        &format!("{} && {on_three}", drafting("comment")),
    );
    c.press(ESCAPE);
    none(&mut r, "a cancelled comment", NO_DRAFT);
    // Laura takes an inline review only with a thread, here on another line.
    r.drive(&["comment", "2", "a thread", "--pane", "1"]);
    c.press(SHIFT_S);
    c.until(&mut r, "the review body", &drafting("review"));
    none(&mut r, "a review body", "!acts.length");
    c.press(ESCAPE);
    c.until(&mut r, "no draft", NO_DRAFT);
    r.drive(&["comment", "3", "a thread", "--pane", "1"]);
    // `n` wraps to L2's thread, then goes to L3's.
    c.press(N);
    c.press(N);
    c.until(
        &mut r,
        "the outline of the thread",
        &format!("!acts.length && {on_three}"),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The same rule on an HTML page.
#[test]
fn a_page_outlines_only_a_comment_and_a_thread() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_page(&path, "<!doctype html>\n<p>two</p>\n<p>three</p>\n")?;
    const CUR: &str = "document.querySelector('[data-laura-cur]')";
    let on_three = format!("{CUR}?.textContent === 'three'");
    assert_eq!(
        in_page(&mut r, &c, "no outline", &format!("'' + {CUR}")),
        "null"
    );
    let (x, y) = on_page(&mut r, &c, "p + p");
    c.click(x, y);
    c.until(
        &mut r,
        "the click",
        "!acts.length && document.getElementById('p1').line === 3",
    );
    assert_eq!(
        in_page(&mut r, &c, "no outline", &format!("'' + {CUR}")),
        "null"
    );
    c.eval("act({ act: 'begin_comment', pane: 1 })").unwrap();
    in_page(&mut r, &c, "the outline of the comment", &on_three);
    c.until(&mut r, "the comment box", &drafting("comment"));
    c.press(ESCAPE);
    in_page(&mut r, &c, "a cancelled comment", &format!("!{CUR}"));
    r.drive(&["comment", "3", "a thread", "--pane", "1"]);
    in_page(&mut r, &c, "the outline of the thread", &on_three);
    c.focus(&mut r, 0);
    in_page(
        &mut r,
        &c,
        "no outline without the focus",
        &format!("!{CUR}"),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The same rule in a browser pane: a review body after a cancelled comment outlines no element.
#[test]
fn a_review_body_outlines_nothing_in_a_browser_pane() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c) = with_url(&path, "/tall")?;
    let (x, y) = middle(&c, "#p1 .view canvas");
    c.hover(x, y);
    c.until(
        &mut r,
        "the pointer on the page",
        "document.getElementById('p1').at",
    );
    c.press(C);
    let cur = "document.querySelector('#p1 .view .mk.cur')";
    c.until(
        &mut r,
        "the outline of the comment",
        &format!("{} && {cur}", drafting("comment")),
    );
    c.press(ESCAPE);
    c.until(
        &mut r,
        "a cancelled comment",
        &format!("{NO_DRAFT} && !{cur}"),
    );
    r.drive(&["comment", "#top", "a thread", "--pane", "1"]);
    let threads = |n: u32| format!("document.querySelectorAll('#p1 .view .mk.th').length === {n}");
    c.until(&mut r, "the thread's mark", &threads(1));
    c.eval(&format!(
        "window.outlined = 0; new MutationObserver(() => {cur} && outlined++) \
           .observe(document.querySelector('#p1 .view'), {{ subtree: true, childList: true }})"
    ))
    .unwrap();
    c.press(SHIFT_S);
    c.until(&mut r, "the review body", &drafting("review"));
    c.press(ESCAPE);
    c.until(&mut r, "no draft", NO_DRAFT);
    // The page draws in order, so a mark that comes now is after any outline of the review body.
    r.drive(&["comment", "#end", "another", "--pane", "1"]);
    c.until(&mut r, "the other thread's mark", &threads(2));
    assert_eq!(c.eval("outlined"), Ok(json!(0)));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #218: the diff view of a markdown file numbers source lines, not the rendered rows that the cursor
/// counts, so the outline goes by the line's number.
#[test]
fn the_diff_view_outlines_the_threads_line() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    let text = "# Title\n\none\nparagraph\nof lines\n\n```\ncode\n```\n\nold\n";
    let file = committed(dir.path(), "a.md", text)?;
    std::fs::write(&file, text.replace("old", "new"))?;
    r.drive(&["open", &file.to_string_lossy()]);
    c.until(
        &mut r,
        "the markdown",
        "document.querySelector('#p1 .rows > .blk')",
    );
    c.focus(&mut r, 1);
    r.drive(&["comment", "11", "a thread", "--pane", "1"]);
    c.press(N);
    c.until(
        &mut r,
        "the thread",
        &format!("!acts.length && {TAGS}.join() === 'L11'"),
    );
    c.press(D);
    c.until(
        &mut r,
        "the outline on the new line, not the removed one",
        &format!(
            "!acts.length && {} && {TAGS}.join() === 'L11'",
            same(
                &mark("cur"),
                &text_box("> [data-line=\"11\"][data-change=\"added\"]")
            )
        ),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: the outline goes around its line's text, with an `L<n>` tag, while the pane has the focus: a
/// wrapped line whole, a code line, a table row and a nested item.
#[test]
fn an_outline_goes_around_its_lines_text() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let long = "word ".repeat(80);
    let (mut r, c, dir) = with_file(&path, "a.txt", &format!("first\n    {long}\n\nlast\n"))?;
    let cursor = |r: &mut Rig, line: u32, sel: &str, tag: &str| {
        thread_on(r, &c, line);
        c.until(
            r,
            &format!("the outline on line {line}"),
            &format!(
                "!acts.length && {} && {TAGS}.join() === '{tag}'",
                same(&mark("cur"), &text_box(sel))
            ),
        );
    };
    // The line fills the width, near the top: no room for its tag.
    cursor(&mut r, 2, "> [data-line=\"2\"]", "");
    assert!(
        c.eval("document.querySelectorAll('#p1 .rows > [data-line=\"2\"]').length > 1")
            == Ok(json!(true)),
        "line 2 wraps"
    );
    cursor(&mut r, 1, "> [data-line=\"1\"]", "L1");
    // A blank line shows no outline.
    thread_on(&mut r, &c, 3);
    c.until(
        &mut r,
        "no outline",
        &format!("!acts.length && !{}", mark("cur")),
    );

    let md = dir.path().join("a.md");
    std::fs::write(
        &md,
        "# Title\n\nA paragraph.\n\n```\nfn a() {}\n  fn b() {}\n```\n\n- one\n  - nested\n\n| a | b |\n|---|---|\n| 1 | 2 |\n",
    )?;
    no_threads(&mut r, &c);
    r.drive(&["open", "--panel", "1", &md.to_string_lossy()]);
    c.until(
        &mut r,
        "the markdown",
        "document.querySelector('#p1 .rows > .blk')",
    );
    cursor(&mut r, 3, "> [data-line=\"3\"]", "L3");
    cursor(&mut r, 7, "pre [data-line=\"7\"]", "L7");
    cursor(&mut r, 11, "li [data-line=\"11\"]", "L11");
    // The outer item's outline leaves out its nested item.
    let bottom = c.eval(&format!("{}[3]", mark("cur"))).unwrap();
    thread_on(&mut r, &c, 10);
    c.until(
        &mut r,
        "the outline on line 10",
        &format!("!acts.length && {TAGS}.join() === 'L10'"),
    );
    assert!(c.eval(&format!("{}[3]", mark("cur"))).unwrap().as_f64() < bottom.as_f64());

    // Without the focus, the pane shows no cursor.
    c.focus(&mut r, 0);
    c.until(
        &mut r,
        "no outline",
        &format!("!acts.length && !{}", mark("cur")),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: `↑` and `↓` scroll a file pane, and leave its cursor in place.
#[test]
fn arrow_keys_scroll_a_file_pane() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let text: String = (1..=200).map(|n| format!("line {n}\n")).collect();
    let (mut r, c, _dir) = with_file(&path, "a.txt", &text)?;
    let top = |r: &mut Rig, y: u32| {
        c.until(
            r,
            "the scroll",
            &format!("document.querySelector('#p1 .rows').scrollTop === {y}"),
        );
    };
    c.press(ARROW_DOWN);
    top(&mut r, 48);
    c.press(ARROW_DOWN);
    top(&mut r, 96);
    c.press(ARROW_UP);
    top(&mut r, 48);
    assert_eq!(r.tab.panels[&1].cursor, 0);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The final review of PR 413: a scroll moves the outline's element and its tag's. New elements make
/// Chrome compute the styles of every row again, which is slow in a long file.
#[test]
fn a_scroll_keeps_the_outlines_elements() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let text: String = (1..=200).map(|n| format!("line {n}\n")).collect();
    let (mut r, c, _dir) = with_file(&path, "a.txt", &text)?;
    thread_on(&mut r, &c, 60);
    cursor_view::cursor(&mut r, &c, 60);
    let on_line = format!(
        "{} && {TAGS}.join() === 'L60'",
        same(&mark("cur"), &text_box("> [data-line=\"60\"]"))
    );
    c.until(&mut r, "the outline", &on_line);
    let marks = "[...document.querySelectorAll('#p1 > .marks > *')]";
    c.eval(&format!(
        "window.before = {{ marks: {marks}, at: {} }}; \
         document.querySelector('#p1 .rows').scrollBy({{ top: 48, behavior: 'instant' }})",
        mark("cur")
    ))
    .unwrap();
    c.until(
        &mut r,
        "the outline in its new place",
        &format!("before.at[1] - {}[1] > 40 && {on_line}", mark("cur")),
    );
    assert_eq!(
        c.eval(&format!(
            "before.marks.length === 2 && {marks}.every((m, i) => m === before.marks[i])"
        )),
        Ok(json!(true))
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

#[test]
fn a_thread_above_the_cursor_does_not_scroll_the_pane() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let text: String = (1..=200).map(|n| format!("line {n}\n\n")).collect();
    let (mut r, c, _dir) = with_file(&path, "a.md", &text)?;
    c.eval("act({ act: 'set_cursor', pane: 1, line: 9 })")
        .unwrap();
    c.until(&mut r, "the cursor", "!acts.length");
    assert_eq!(r.tab.panels[&1].cursor_line(), 9);
    c.eval("document.querySelector('#p1 .rows').scrollTo({ top: 2000, behavior: 'instant' })")
        .unwrap();
    r.drive(&["comment", "3", "a thread above", "--pane", "1"]);
    c.until(
        &mut r,
        "the thread",
        "document.querySelector('#p1 .card[data-th=\"3\"]')",
    );
    let top = c
        .eval("document.querySelector('#p1 .rows').scrollTop")
        .unwrap();
    // Chrome's scroll anchoring adds the card's height.
    assert!(top.as_f64().is_some_and(|t| t >= 2000.0), "{top}");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: in comment mode, the line under the pointer has an outline and an `L<n>` tag, which follow a
/// scroll under a still pointer.
#[test]
fn comment_mode_outlines_the_line_under_the_pointer() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let text: String = (1..=200)
        .map(|n| {
            if n == 12 {
                "\n".into()
            } else {
                format!("line {n}\n")
            }
        })
        .collect();
    let (mut r, c, _dir) = with_file(&path, "a.txt", &text)?;
    hover_line(&mut r, &c, 3);
    assert_eq!(c.eval(&mark("hov")), Ok(Value::Null), "comment mode is off");
    comment_mode(&mut r, &c);
    c.until(
        &mut r,
        "the outline",
        &format!(
            "{} && {TAGS}.join() === 'L3' && {HINT}.includes('Click a line to comment')",
            same(&mark("hov"), &text_box("> [data-line=\"3\"]"))
        ),
    );
    assert_eq!(
        c.eval("document.querySelector('#p1 .cmhint').innerText.startsWith('Comment mode · click a line to comment')"),
        Ok(json!(true))
    );
    // The layer is above the rows, and takes no click.
    assert_eq!(
        c.eval("(l => [getComputedStyle(l).zIndex, getComputedStyle(l).pointerEvents, getComputedStyle(l).outlineStyle])(document.querySelector('#p1 > .marks'))"),
        Ok(json!(["2", "none", "solid"]))
    );
    c.eval("document.querySelector('#p1 .rows').scrollBy({ top: 48, behavior: 'instant' })")
        .unwrap();
    c.until(
        &mut r,
        "the outline on the line now under the pointer",
        &format!(
            "(t => t && t !== 'L3' && {TAGS}.length === 1 && t === 'L' + [...document.querySelectorAll('#p1 .rows [data-line]:hover')].at(-1).dataset.line)({TAGS}[0])"
        ),
    );
    // A blank line has no outline.
    c.eval("document.querySelector('#p1 .rows').scrollTo({ top: 0, behavior: 'instant' })")
        .unwrap();
    let at = c
        .eval("(b => [b.x + b.width / 2, b.y + b.height / 2])(document.querySelector('#p1 .rows > [data-line=\"12\"]').getBoundingClientRect())")
        .unwrap();
    c.hover(at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    c.until(&mut r, "no outline", &format!("!{}", mark("hov")));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: a click on a line in comment mode opens the comment box on it, on a nested line and on a
/// link too, and starts no selection.
#[test]
fn a_click_in_comment_mode_opens_the_comment_box_on_its_line() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, dir) = with_file(
        &path,
        "a.md",
        "# Title\n\n[other](b.md)\n\n```\none\ntwo\n```\n",
    )?;
    std::fs::write(dir.path().join("b.md"), "# B\n")?;
    comment_mode(&mut r, &c);
    for line in [7, 3] {
        hover_line(&mut r, &c, line);
        let at = c
            .eval(&format!(
                "(b => [(b[0] + b[2]) / 2, (b[1] + b[3]) / 2])({})",
                mark("hov")
            ))
            .unwrap();
        c.click(at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
        c.until(
            &mut r,
            "the comment box",
            &format!("!acts.length && layout.draft?.line === {line} && document.activeElement?.matches('.draft textarea')"),
        );
        c.press(ESCAPE);
        c.until(
            &mut r,
            "no box",
            &format!("!acts.length && !layout.draft && {ON}"),
        );
    }
    assert_eq!(r.tab.panels.len(), 1, "the link's file stays closed");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: `c` comments on the line under the pointer, and with no line there turns comment mode on.
#[test]
fn c_comments_under_the_pointer_or_turns_comment_mode_on() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "a.txt", "one\n\nthree\n")?;
    comment_on(&mut r, &c, 3);
    c.until(
        &mut r,
        "the comment box on line 3",
        &format!("!acts.length && layout.draft?.line === 3 && document.querySelector('.draft textarea') && !{ON}"),
    );
    c.press(ESCAPE);
    c.until(&mut r, "no box", "!acts.length && !layout.draft");
    let blank = c
        .eval("(b => [b.x + b.width / 2, b.y + b.height / 2])(document.querySelector('#p1 .rows > [data-line=\"2\"]').getBoundingClientRect())")
        .unwrap();
    for at in [
        (blank[0].as_f64().unwrap(), blank[1].as_f64().unwrap()),
        (2.0, 2.0),
    ] {
        c.hover(at.0, at.1);
        c.press(C);
        c.until(&mut r, "comment mode", &format!("{ON} && !layout.draft"));
        c.press(ESCAPE);
        c.until(&mut r, "comment mode off", &format!("!{ON}"));
    }
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: a reload and a new thread leave comment mode on.
#[test]
fn comment_mode_stays_on_through_a_reload() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, dir) = with_file(&path, "a.txt", "one\ntwo\n")?;
    comment_mode(&mut r, &c);
    std::fs::write(dir.path().join("a.txt"), "one\ntwo\nthree\n")?;
    c.until(
        &mut r,
        "the reload",
        "document.querySelector('#p1 .rows > [data-line=\"3\"]')",
    );
    assert_eq!(c.eval(ON), Ok(json!(true)));
    r.drive(&["comment", "1", "a thread", "--pane", "1"]);
    c.until(
        &mut r,
        "the thread",
        "document.querySelector('#p1 .card[data-th=\"1\"]')",
    );
    assert_eq!(c.eval(ON), Ok(json!(true)));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: the hint line follows the pane from a file to an HTML page and back.
#[test]
fn comment_modes_hint_names_what_a_click_picks() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, dir) = with_file(&path, "a.txt", "one\ntwo\n")?;
    let page = dir.path().join("page.html");
    std::fs::write(&page, "<!doctype html>\n<p>two</p>\n")?;
    comment_mode(&mut r, &c);
    let hint = |what: &str| {
        format!(
            "{ON} && document.getElementById('hint').textContent.startsWith('Click {what} to comment')"
        )
    };
    c.until(&mut r, "the file's hint", &hint("a line"));
    r.drive(&["open", "--panel", "1", &page.to_string_lossy()]);
    c.until(&mut r, "the page's hint", &hint("an element"));
    r.drive(&[
        "open",
        "--panel",
        "1",
        &dir.path().join("a.txt").to_string_lossy(),
    ]);
    c.until(&mut r, "the file's hint again", &hint("a line"));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

#[test]
fn esc_and_done_turn_comment_mode_off() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "a.txt", "one\ntwo\n")?;
    comment_mode(&mut r, &c);
    c.press(ESCAPE);
    c.until(&mut r, "comment mode off", &format!("!{ON}"));
    assert_eq!(c.eval("layout.focus"), Ok(json!(1)), "Esc keeps the focus");
    comment_mode(&mut r, &c);
    c.eval("document.querySelector('#p1 .cmhint button').click()")
        .unwrap();
    c.until(&mut r, "comment mode off", &format!("!{ON}"));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: comment mode ends when the pane shows the diff view, which has no comment-mode button, and
/// `c` there shows Laura's notice.
#[test]
fn the_diff_view_turns_comment_mode_off() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, &path);
    let _dir = changed_open(&mut r)?;
    c.until(
        &mut r,
        "the rows",
        "document.querySelector('#p1 .rows > [data-row]')",
    );
    c.focus(&mut r, 1);
    comment_mode(&mut r, &c);
    r.drive(&["diff", "--pane", "1"]);
    c.until(
        &mut r,
        "the diff view",
        &format!(
            "document.querySelector('#p1 .row[data-change=\"removed\"]') && !{ON} \
                  && document.querySelector('#p1 .head [data-act=cm]').hidden"
        ),
    );
    comment_on(&mut r, &c, 2);
    c.until(
        &mut r,
        "the notice",
        "!acts.length && document.getElementById('notice').textContent.includes('Press d to close the diff view') \
         && !layout.draft",
    );
    assert_eq!(c.eval(ON), Ok(json!(false)));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

#[test]
fn an_editor_view_turns_comment_mode_off() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, dir) = with_file(&path, "a.txt", "one\ntwo\n")?;
    r.tab.editor = Ok(fake_nvim());
    comment_mode(&mut r, &c);
    // Laura attaches Neovim to a focused pane in its file view.
    c.focus(&mut r, 0);
    let file = dir.path().join("a.txt");
    r.drive(&["open", "--panel", "1", "--edit", &file.to_string_lossy()]);
    c.until(
        &mut r,
        "the editor view",
        &format!("layout.panes.find(p => p.id === 1)?.kind === 'editor' && !{ON}"),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: comment mode drops the text the user selected, which would keep a click from its line.
#[test]
fn comment_mode_drops_a_selection() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "a.txt", "one line\ntwo lines\n")?;
    c.eval(
        "getSelection().selectAllChildren(document.querySelector('#p1 .rows > [data-line=\"1\"]'))",
    )
    .unwrap();
    comment_mode(&mut r, &c);
    assert_eq!(c.eval("getSelection().isCollapsed"), Ok(json!(true)));
    // A drag over a line selects nothing.
    hover_line(&mut r, &c, 2);
    let b = c.eval(&text_box("> [data-line=\"2\"]")).unwrap();
    let y = (b[1].as_f64().unwrap() + b[3].as_f64().unwrap()) / 2.0;
    c.drag(
        (b[0].as_f64().unwrap() + 2.0, y),
        (b[2].as_f64().unwrap() - 2.0, y),
    );
    assert_eq!(c.eval("getSelection().isCollapsed"), Ok(json!(true)));
    c.until(
        &mut r,
        "the comment box",
        "!acts.length && layout.draft?.line === 2",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: a line with a thread, and the cursor's line, keep the pane's background.
#[test]
fn a_thread_keeps_its_line_plain() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "a.txt", "one\ntwo\n")?;
    r.drive(&["comment", "1", "a thread", "--pane", "1"]);
    c.until(
        &mut r,
        "the thread",
        "document.querySelector('#p1 .row.has-th + .inl .card')",
    );
    assert_eq!(
        c.eval("getComputedStyle(document.querySelector('#p1 .row.has-th')).backgroundColor"),
        Ok(json!("rgba(0, 0, 0, 0)"))
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The tag in pane 1's layer `layer` as `[text, left, top, right, bottom]`, or `null`.
fn tag(layer: &str) -> String {
    format!(
        "(t => t && (b => [t.textContent, b.left, b.top, b.right, b.bottom])(t.getBoundingClientRect())) \
         (document.querySelector('#p1 {layer} .mk-tag'))"
    )
}

/// The first review of PR 413: with no room above a line, its tag goes after the line's text, and with
/// no room there, the line has no tag.
#[test]
fn a_tag_at_the_top_covers_no_text() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let text: String = (1..=200).map(|n| format!("line {n}\n")).collect();
    let (mut r, c, dir) = with_file(&path, "a.txt", &text)?;
    let after = |line: u32| {
        format!(
            "((t, b) => t?.[0] === 'L{line}' && t[1] >= b[2] && t[2] < b[3] && t[4] > b[1])({}, {})",
            tag("> .marks"),
            text_box(&format!("> [data-line=\"{line}\"]"))
        )
    };
    thread_on(&mut r, &c, 1);
    c.until(&mut r, "L1 after its line's text", &after(1));
    comment_mode(&mut r, &c);
    hover_line(&mut r, &c, 1);
    c.until(
        &mut r,
        "the hovered L1 after its line's text",
        &format!("{} && {}", mark("hov"), after(1)),
    );
    c.press(ESCAPE);

    let wide = dir.path().join("wide.txt");
    std::fs::write(&wide, "x".repeat(1000))?;
    no_threads(&mut r, &c);
    r.drive(&["open", "--panel", "1", &wide.to_string_lossy()]);
    thread_on(&mut r, &c, 1);
    c.until(
        &mut r,
        "an outline with no tag",
        &format!(
            "!acts.length && document.querySelector('#p1 .rows').textContent.includes('xxx') && {} && !{TAGS}.length",
            mark("cur")
        ),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// An outline out of view has no tag, above the pane and just below its bottom edge.
#[test]
fn a_line_out_of_view_has_no_tag() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let text: String = (1..=200).map(|n| format!("line {n}\n")).collect();
    let (mut r, c, _dir) = with_file(&path, "a.txt", &text)?;
    thread_on(&mut r, &c, 60);
    cursor_view::cursor(&mut r, &c, 60);
    let shown = format!("!acts.length && {TAGS}.join() === 'L60'");
    c.until(&mut r, "L60", &shown);
    // `edge`: how far the line's top is below the top of the pane's rows, in px.
    for edge in ["-60", "rows.clientHeight + 5"] {
        c.eval(&format!(
            "(rows => rows.scrollBy({{ behavior: 'instant', top: document.querySelector('#p1 .rows > [data-line=\"60\"]') \
               .getBoundingClientRect().top - rows.getBoundingClientRect().top - ({edge}) }}))(document.querySelector('#p1 .rows'))"
        ))
        .unwrap();
        c.until(
            &mut r,
            "no tag",
            &format!("{} && !{TAGS}.length", mark("cur")),
        );
    }
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// An HTML page's tag follows the same rule, and an element that fills the width shows its tag in the
/// view's top right corner.
#[test]
fn a_page_s_tag_covers_no_text_at_the_top() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_page(
        &path,
        "<!doctype html><style>body { margin: 0 }</style>\n<b>Top</b>\n<div style='height: 5000px'>\n</div>\n<main style='height: 3000px'></main>\n",
    )?;
    const TAG: &str = "[...document.documentElement.children].filter(e => e.localName === 'div' && e.style.zIndex === '2147483647' \
         && e.style.display === 'block').map(e => [e.textContent, e.getBoundingClientRect()])[0]";
    thread_on(&mut r, &c, 2);
    in_page(
        &mut r,
        &c,
        "L2 after its element",
        &format!(
            "(t => t && t[0].startsWith('L2 ') && t[1].left >= document.querySelector('b').getBoundingClientRect().right)({TAG})"
        ),
    );
    in_page(
        &mut r,
        &c,
        "no tag after a scroll",
        &format!("(scrollTo(0, 1000), scrollY > 0 && !{TAG})"),
    );
    thread_on(&mut r, &c, 5);
    in_page(
        &mut r,
        &c,
        "L5 in the top right corner",
        &format!(
            "(t => (scrollTo(0, 5500), t && t[0].startsWith('L5 ') && t[1].top === 0 && Math.abs(t[1].right - document.documentElement.clientWidth) < 1))({TAG})"
        ),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

#[test]
fn a_browser_pane_s_tag_covers_no_text_at_the_top() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c) = with_url(&path, "/tall")?;
    let cur = "document.querySelector('#p1 .view .mk.cur')?.getBoundingClientRect()";
    let tag = tag(".view .marks");
    r.drive(&["comment", "#top", "a thread", "--pane", "1"]);
    c.press(N);
    c.until(
        &mut r,
        "the tag after its element",
        &format!("((t, b) => t && b && t[0].includes('top') && t[1] >= b.right)({tag}, {cur})"),
    );
    c.press(END);
    c.until(
        &mut r,
        "no tag after a scroll",
        &format!("(b => b && b.bottom < document.querySelector('#p1 .view').getBoundingClientRect().top)({cur}) && !{tag}"),
    );
    r.drive(&["comment", "main", "another", "--pane", "1"]);
    c.press(N);
    c.until(
        &mut r,
        "the tag in the top right corner",
        &format!(
            "((t, v) => t && t[0].includes('main') && Math.abs(t[3] - v.right) < 1 && Math.abs(t[2] - v.top) < 1) \
             ({tag}, document.querySelector('#p1 .view .marks').getBoundingClientRect())"
        ),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: an element that is scrolled out of its own box is in the window and has no tag, which would
/// cover other content.
#[test]
fn a_tag_goes_with_its_element_in_a_box() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    // Each `#short` is on line 4, below its box's end and in the window.
    const TO_TOP: &str = "(document.getElementById('box').scrollTop = 0) === 0";
    const TAG: &str = "[...document.documentElement.children].some(e => e.localName === 'div' && e.style.zIndex === '2147483647' \
         && e.style.display === 'block' && e.textContent.startsWith('L4 '))";
    const MAIN: &str = "<main id=box style='height:300px; overflow:auto";
    const SPACE: &str = "<div style=height:380px></div>";
    const SHORT: &str = "<p id=short style='height:40px; margin:0";
    const END: &str = "\n<div style=height:2000px></div>";
    let pages = [
        browser_rig::route("/box").2.to_string(),
        browser_rig::route("/body").2.to_string(),
        // A `transform` makes a static box the one that holds an `absolute` element.
        format!(
            "{MAIN}; transform:translateX(0)'>\n\n{SHORT}; position:absolute; top:380px'>Short</p>{END}"
        ),
        // CSS cuts nothing off at a parent with no box of its own, or at an inline one.
        format!(
            "{MAIN}'>{SPACE}\n<div style='display:contents; overflow:hidden'>\n{SHORT}'>Short</p></div>{END}"
        ),
        format!(
            "{MAIN}'>{SPACE}\n<span style='position:relative; overflow:hidden'>x\n{SHORT}; position:absolute; top:40px'>Short</p></span>{END}"
        ),
    ];
    for html in pages {
        let (mut r, c, _dir) = with_page(&path, &format!("<!doctype html>\n{html}\n"))?;
        r.drive(&["comment", "4", "a thread", "--pane", "1"]);
        c.press(N);
        in_page(&mut r, &c, &format!("the tag: {html}"), TAG);
        in_page(&mut r, &c, "a scroll", TO_TOP);
        in_page(
            &mut r,
            &c,
            &format!("no tag: {html}"),
            &format!("document.querySelector('#short[data-laura-cur]') && !{TAG}"),
        );
        assert_eq!(c.errors(), json!([]));
    }

    let (mut r, c) = with_url(&path, "/box")?;
    let tag = tag(".view .marks");
    r.drive(&["comment", "#short", "a thread", "--pane", "1"]);
    c.press(N);
    c.until(&mut r, "the tag", &format!("{tag}?.[0] === '#short'"));
    let url = c.eval("document.querySelector('#p1 .url').value").unwrap();
    let mut tools = browser_rig::Tools::attach(&mut r, url.as_str().expect("a URL"));
    tools.call(&mut r, "Runtime.evaluate", json!({"expression": TO_TOP}));
    c.until(
        &mut r,
        "no tag",
        &format!("document.querySelector('#p1 .view .mk.cur') && !{tag}"),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

pub(super) const BOX_OPEN: &str =
    "!acts.length && layout.draft && document.activeElement?.matches('textarea')";

/// #406: in comment mode, a click in a browser pane comments on the element. The outline under the
/// pointer goes when the pointer leaves the page, also while the comment box is open.
#[test]
fn a_click_in_comment_mode_comments_in_a_browser_pane() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c) = with_url(&path, "/rows")?;
    comment_mode(&mut r, &c);
    let at = c
        .eval("(b => [b.right - 60, b.y + 100])(document.querySelector('#p1 .view canvas').getBoundingClientRect())")
        .unwrap();
    let (x, y) = (at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    c.hover(x, y);
    let hov = "document.getElementById('p1').marks?.hov";
    c.until(&mut r, "the outline under the pointer", hov);
    c.click(x, y);
    c.until(&mut r, "the comment box", BOX_OPEN);
    c.type_text("hi");
    c.hover(2.0, 2.0);
    c.press(ENTER);
    c.until(
        &mut r,
        "the thread, and no outline under the pointer",
        &format!("!acts.length && !layout.draft && document.getElementById('p1').threads.length === 1 && !{hov}"),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: a pointer that is already on the page when comment mode turns on gets its outline with no more
/// moves: the page can get the last move before it gets comment mode.
#[test]
fn comment_mode_outlines_the_element_already_under_the_pointer() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c) = with_url(&path, "/rows")?;
    let at = c
        .eval("(b => [b.right - 60, b.y + 100])(document.querySelector('#p1 .view canvas').getBoundingClientRect())")
        .unwrap();
    c.hover(at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    c.until(
        &mut r,
        "the pointer on the page",
        "!acts.length && (p => p.at && !p.raf)(document.getElementById('p1'))",
    );
    comment_mode(&mut r, &c);
    let hov = "document.getElementById('p1').marks?.hov";
    c.until(&mut r, "the outline in a browser pane", hov);
    c.eval(CM).unwrap();
    c.until(&mut r, "no outline in a browser pane", &format!("!{hov}"));

    let (mut r, c, _dir) = with_page(&path, "<!doctype html>\n<p>two</p>\n")?;
    point_at(&mut r, &c, "p", 2);
    comment_mode(&mut r, &c);
    let hov = "document.querySelector('p').matches('[data-laura-hov]')";
    in_page(&mut r, &c, "the outline on an HTML page", hov);
    c.eval(CM).unwrap();
    in_page(&mut r, &c, "no outline on an HTML page", &format!("!{hov}"));
    Ok(())
}

/// #406: the page's dialog takes the release of the press that opened it. The next click in comment mode
/// comments.
#[test]
fn a_dialog_during_a_press_ends_the_press() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c) = with_url(&path, "/dialog")?;
    let at = c.eval("(b => [b.x + 40, b.y + 210])(document.querySelector('#p1 .view canvas').getBoundingClientRect())").unwrap();
    let (x, y) = (at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    c.hover(x, y);
    c.call("Input.dispatchMouseEvent", json!({"type": "mousePressed", "x": x, "y": y, "button": "left", "buttons": 1, "clickCount": 1}));
    c.until(&mut r, "the dialog", "document.getElementById('p1').dialog");
    c.call("Input.dispatchMouseEvent", json!({"type": "mouseReleased", "x": x, "y": y, "button": "left", "buttons": 0, "clickCount": 1}));
    c.press(ENTER);
    c.until(
        &mut r,
        "no dialog",
        "!acts.length && !document.getElementById('p1').dialog",
    );
    comment_mode(&mut r, &c);
    c.click(x, y);
    c.until(&mut r, "the comment box", "!acts.length && layout.draft");
    Ok(())
}

/// #406: comment mode ends when a file takes the page's place, also for the pane's next page.
#[test]
fn a_file_in_a_pages_place_ends_comment_mode() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c) = with_url(&path, "/two")?;
    comment_mode(&mut r, &c);
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "one\n")?;
    r.drive(&["open", file.to_str().unwrap(), "--panel", "1"]);
    c.until(
        &mut r,
        "the file, with comment mode off",
        "!!document.querySelector('#p1 [data-line=\"1\"]') && !document.querySelector('.comment-mode')",
    );
    let url = format!("{}/hover", browser_rig::serve());
    r.drive(&["open", &url, "--panel", "1"]);
    c.until(
        &mut r,
        "the new page",
        "layout.panes.find(p => p.id === 1)?.kind === 'browser' && !!document.querySelector('#p1 .view canvas')",
    );
    // The page's title names the hover: the page has the move that would outline its element.
    let at = c.eval("(b => [b.x + 50, b.y + 25])(document.querySelector('#p1 .view canvas').getBoundingClientRect())")?;
    let start = std::time::Instant::now();
    let mut after = 0;
    for i in 0.. {
        c.hover(
            at[0].as_f64().unwrap() + f64::from(i % 2),
            at[1].as_f64().unwrap(),
        );
        r.pump();
        let page = r.tab.browsers.get(&1);
        after += u8::from(page.is_some_and(|p| p.title() == "in"));
        assert!(page.is_none_or(|p| p.marks()["hov"].is_null()));
        if after == 30 {
            break;
        }
        assert!(start.elapsed() < common::DEADLINE, "the page gets no hover");
    }
    assert_eq!(c.errors(), json!([]));
    Ok(())
}
