use super::*;

/// A client on pane 1, focused, with `text` in `doc.md`, after `laura ready`.
fn with_file(chrome: &std::path::Path, text: &str) -> Result<(Rig, Client, tempfile::TempDir)> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("doc.md");
    std::fs::write(&path, text)?;
    let (r, c) = opened(chrome, &path)?;
    Ok((r, c, dir))
}

/// A client on pane 1, focused, showing the file at `path`, after `laura ready`.
fn opened(chrome: &std::path::Path, path: &std::path::Path) -> Result<(Rig, Client)> {
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, chrome);
    assert_eq!(r.drive(&["open", &path.to_string_lossy()]), "1");
    c.until(
        &mut r,
        "the file's rows",
        "document.querySelector('#p1 .rows > [data-row]')",
    );
    c.focus(&mut r, 1);
    Ok((r, c))
}

/// Asserts that a triple-click on the text of the block at `line` copies `text`.
fn triple_click_copies(r: &mut Rig, c: &Client, line: u32, text: &str) {
    let at = c
        .eval(&format!(
            "navigator.clipboard.writeText = t => {{ window.copied = t; return Promise.resolve(); }}; \
             (b => {{ const range = document.createRange(); range.selectNodeContents(b); \
               const r = range.getClientRects()[0]; return [r.left + 5, r.top + r.height / 2]; }}) \
             (document.querySelector('#p1 .blk[data-line=\"{line}\"] .md :is(p, li)'))"
        ))
        .expect("the block's text");
    c.triple_click(at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    // The double-click inside the triple-click copies the first word before.
    c.until(
        r,
        "the copy",
        &format!("window.copied?.startsWith({text:?})"),
    );
    assert_eq!(c.eval("window.copied"), Ok(json!(text)), "line {line}");
}

/// #407: the space between two blocks' text boxes is a docs site's.
#[test]
fn markdown_blocks_sit_as_on_a_docs_site() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let text = "alpha\n\nbeta\n\n\n## Head\n\ngamma\n\n- a\n- b\n\n* c\n\n* d\n\n# Top\n";
    let (_r, c, _dir) = with_file(&path, text)?;
    // The space from the block above `line`'s to `line`'s own.
    let above = |line: u32| {
        c.eval(&format!(
            "(b => {{ const box = e => e.querySelector('.md > *').getBoundingClientRect(); \
               return Math.round(box(b).top - box(b.previousElementSibling).bottom); }}) \
             (document.querySelector('#p1 .rows > .blk[data-line=\"{line}\"]'))"
        ))
        .expect("two blocks")
    };
    for (what, line, px) in [
        ("two paragraphs", 3, 16),
        ("above a heading", 6, 40),
        ("a heading and its text", 8, 16),
        ("a tight list's items", 11, 4),
        ("a loose list's items", 15, 16),
        ("above a title", 17, 32),
    ] {
        assert_eq!(above(line), json!(px), "{what}");
    }
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #407: a copy across blocks keeps a blank line between paragraphs, and none in a tight list.
#[test]
fn a_copy_keeps_paragraphs_apart() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "alpha\n\nbeta\n\n- a\n- b\n")?;
    c.eval(
        "navigator.clipboard.writeText = t => { window.copied = t; return Promise.resolve(); }; \
         getSelection().selectAllChildren(document.querySelector('#p1 .rows')); \
         document.querySelector('#p1 .rows').dispatchEvent(new MouseEvent('mouseup', { bubbles: true }))",
    )
    .expect("a selection");
    c.until(&mut r, "the copy", "window.copied");
    assert_eq!(c.eval("window.copied"), Ok(json!("alpha\n\nbeta\n\na\nb")));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #407: a copy leaves out a block at either end of the selection that has no selected text: a
/// triple-click selects up to the start of the next block.
#[test]
fn a_copy_leaves_out_a_block_without_selected_text() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "alpha one\n\nbeta two\n\n- gamma three\n- delta\n")?;
    for (line, text) in [(1, "alpha one"), (5, "gamma three")] {
        triple_click_copies(&mut r, &c, line, text);
    }
    // A selection from the end of the first paragraph, over the second.
    c.eval(
        "window.copied = null; \
         (([a, b]) => getSelection().setBaseAndExtent(a.firstChild, a.firstChild.length, b.firstChild, 8)) \
         (document.querySelectorAll('#p1 .md > p')); \
         document.querySelector('#p1 .rows').dispatchEvent(new MouseEvent('mouseup', { bubbles: true }))",
    )
    .expect("a selection");
    c.until(&mut r, "the copy", "window.copied");
    assert_eq!(c.eval("window.copied"), Ok(json!("beta two")));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #407: a triple-click copies only its paragraph when the next row belongs to no block.
#[test]
fn a_triple_click_leaves_out_a_row_between_blocks() -> Result<()> {
    let Some((chrome, _one)) = chrome() else {
        return Ok(());
    };
    let dir = tempfile::tempdir()?;
    let path = committed(
        dir.path(),
        "doc.md",
        "alpha one\n\ngone\n\nbeta two\n\n[r]: /old\n\ngamma three\n\ndelta four\n\ngone\n",
    )?;
    std::fs::write(
        &path,
        "alpha one\n\nbeta two\n\n[r]: /new\n\ngamma three\n\ndelta four\n",
    )?;
    let (mut r, c) = opened(&chrome, &path)?;
    r.drive(&["comment", "8", "a thread", "--pane", "1"]);
    c.until(
        &mut r,
        "the thread",
        "document.querySelector('#p1 .rows > .row[data-line=\"8\"]')",
    );
    // The row below each paragraph, and what a triple-click on the paragraph copies.
    for (line, text, next) in [
        (1, "alpha one", ".gap"),
        (3, "beta two", "[data-change=modified]"),
        (7, "gamma three", "[data-line=\"8\"]"),
        (9, "delta four", ".gap"),
    ] {
        let below = format!(
            "document.querySelector('#p1 .blk[data-line=\"{line}\"]').nextElementSibling.matches('.row{next}')"
        );
        assert_eq!(c.eval(&below), Ok(json!(true)), "below line {line}");
        triple_click_copies(&mut r, &c, line, text);
    }
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A client on a file with a code block and a quote that are both taller than the pane, then a short
/// paragraph, with the agent's thread on each of `lines`.
fn with_threads(
    chrome: &std::path::Path,
    lines: &[u32],
) -> Result<(Rig, Client, tempfile::TempDir)> {
    let code: String = (4..204).map(|n| format!("line {n}\n")).collect();
    let quote: String = (0..100).map(|n| format!("> quote {n}\n>\n")).collect();
    let text = format!("# Top\n\n```\n{code}```\n\n{quote}\nshort\n");
    assert_eq!(text.lines().position(|l| l == "short"), Some(406));
    let (mut r, c, dir) = with_file(chrome, &text)?;
    for line in lines {
        r.drive(&["comment", &line.to_string(), "a thread", "--pane", "1"]);
    }
    let n = lines.len();
    c.until(
        &mut r,
        "the threads",
        &format!("document.querySelectorAll('#p1 .rows .card').length === {n}"),
    );
    Ok((r, c, dir))
}

/// Whether the element `sel` of pane 1 is in view, in full.
fn in_view(sel: &str) -> String {
    format!(
        "((b, v) => b.top >= v.top - 1 && b.bottom <= v.bottom + 1) \
         (document.querySelector('#p1 {sel}').getBoundingClientRect(), document.querySelector('#p1 .rows').getBoundingClientRect())"
    )
}

/// `act` shows the card of the thread on `line`, which is out of view at the file's top.
#[track_caller]
fn shows_the_card(r: &mut Rig, c: &Client, what: &str, line: u32, act: impl Fn(&Client)) {
    let card = in_view(&format!(".card[data-th=\"{line}\"]"));
    c.eval("document.querySelector('#p1 .rows').scrollTop = 0")
        .expect("a scroll");
    assert_eq!(c.eval(&card), Ok(json!(false)), "{what}, line {line}");
    act(c);
    c.until(r, what, &format!("!acts.length && {card}"));
}

/// #418: the thread list and `n` show the thread's card, also below a block that is taller than the
/// pane, and `r` shows the card that it expands.
#[test]
fn a_jump_to_a_thread_shows_its_card() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    // The code block's first line, a code line, and a short paragraph.
    let lines = [4, 150, 407];
    let (mut r, c, _dir) = with_threads(&path, &lines)?;
    for (i, line) in lines.into_iter().enumerate() {
        shows_the_card(&mut r, &c, "the thread list", line, |c| {
            c.eval(&format!(
                "document.querySelector('#p1 .head .threads').click(); \
                 document.querySelectorAll('#p1 .trow')[{i}].click()"
            ))
            .expect("a click");
        });
    }
    // From the last thread, `n` goes to the first.
    for line in lines {
        shows_the_card(&mut r, &c, "`n`", line, |c| c.press(N));
        if line == 407 {
            // The pane has room for a short block and its card.
            let block = in_view(".blk[data-line=\"407\"]");
            assert_eq!(c.eval(&block), Ok(json!(true)), "the block above the card");
            continue;
        }
        c.press(R);
        c.until(
            &mut r,
            "`r` collapses the thread",
            &format!(
                "!acts.length && !!document.querySelector('#p1 .card.shut[data-th=\"{line}\"]')"
            ),
        );
        shows_the_card(&mut r, &c, "`r`", line, |c| c.press(R));
    }
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #418: `n` shows the card of a collapsed thread on a later paragraph of a tall quote.
#[test]
fn a_jump_to_a_collapsed_thread_shows_its_card() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_threads(&path, &[306])?;
    c.press(N);
    c.press(R);
    c.until(
        &mut r,
        "the collapsed thread",
        "!acts.length && !!document.querySelector('#p1 .card.shut')",
    );
    shows_the_card(&mut r, &c, "`n`", 306, |c| c.press(N));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// A link to a line shows the line, not the card of the line's thread far below it.
#[test]
fn a_link_to_a_line_with_a_thread_shows_the_line() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, dir) = with_threads(&path, &[4])?;
    c.eval("document.querySelector('#p1 .rows').scrollTop = 1e6")
        .expect("a scroll");
    let file = dir.path().join("doc.md");
    let link = json!({"act": "open_path", "path": file, "line": 4});
    c.eval(&format!("act({link})")).expect("a link");
    c.until(
        &mut r,
        "the block's first line",
        "!acts.length && ((b, v) => b.top >= v.top - 1 && b.top < v.bottom) \
         (document.querySelector('#p1 .blk[data-line=\"4\"]').getBoundingClientRect(), document.querySelector('#p1 .rows').getBoundingClientRect())",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}
