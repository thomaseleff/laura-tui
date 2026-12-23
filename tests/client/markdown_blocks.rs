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
