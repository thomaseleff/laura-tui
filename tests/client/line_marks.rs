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
fn comment_mode(r: &mut Rig, c: &Client) {
    c.eval("document.querySelector('#p1 .head [data-act=cm]').click()")
        .expect("the button");
    c.until(r, "comment mode", &format!("!acts.length && {ON}"));
}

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

/// #406: the cursor is an outline around its line's text, with an `L<n>` tag, while the pane has the
/// focus: a wrapped line whole, a code line, a table row and a nested item.
#[test]
fn the_cursor_is_an_outline_on_its_line() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let long = "word ".repeat(80);
    let (mut r, c, dir) = with_file(&path, "a.txt", &format!("first\n    {long}\n\nlast\n"))?;
    let cursor = |r: &mut Rig, line: u32, sel: &str| {
        let acted = format!("act({{ act: 'set_cursor', pane: 1, line: {line} }})");
        c.eval(&acted).expect("the cursor");
        c.until(
            r,
            &format!("the outline on line {line}"),
            &format!(
                "!acts.length && {} && {TAGS}.join() === 'L{line}'",
                same(&mark("cur"), &text_box(sel))
            ),
        );
    };
    cursor(&mut r, 2, "> [data-line=\"2\"]");
    assert!(
        c.eval("document.querySelectorAll('#p1 .rows > [data-line=\"2\"]').length > 1")
            == Ok(json!(true)),
        "line 2 wraps"
    );
    cursor(&mut r, 1, "> [data-line=\"1\"]");
    // A blank line shows no outline.
    c.eval("act({ act: 'set_cursor', pane: 1, line: 3 })")
        .unwrap();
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
    r.drive(&["open", "--panel", "1", &md.to_string_lossy()]);
    c.until(
        &mut r,
        "the markdown",
        "document.querySelector('#p1 .rows > .blk')",
    );
    cursor(&mut r, 3, "> [data-line=\"3\"]");
    cursor(&mut r, 7, "pre [data-line=\"7\"]");
    cursor(&mut r, 11, "li [data-line=\"11\"]");
    // The outer item's outline leaves out its nested item.
    let bottom = c.eval(&format!("{}[3]", mark("cur"))).unwrap();
    c.eval("act({ act: 'set_cursor', pane: 1, line: 10 })")
        .unwrap();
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

/// #406: `↑` and `↓` scroll a file pane, and leave its cursor in place, also when a thread opens
/// above the cursor.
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

#[test]
fn a_thread_above_the_cursor_does_not_scroll_the_pane() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let text: String = (1..=200).map(|n| format!("line {n}\n\n")).collect();
    let (mut r, c, _dir) = with_file(&path, "a.md", &text)?;
    c.eval("act({ act: 'set_cursor', pane: 1, line: 9 })")
        .unwrap();
    c.until(
        &mut r,
        "the cursor",
        &format!("!acts.length && {TAGS}.join() === 'L9'"),
    );
    c.eval("document.querySelector('#p1 .rows').scrollTo({ top: 2000, behavior: 'instant' })")
        .unwrap();
    // Off screen, the outline is out of its layer, which clips it.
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

/// #406: a reload and a new thread leave comment mode on; `Esc` and **Done** turn it off.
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
