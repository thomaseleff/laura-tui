use super::*;

/// A client on pane 1, focused, with `text` in `doc.md`, after `laura ready`.
fn with_file(chrome: &std::path::Path, text: &str) -> Result<(Rig, Client, tempfile::TempDir)> {
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, chrome);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("doc.md");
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
    c.eval("navigator.clipboard.writeText = t => { window.copied = t; return Promise.resolve(); }")
        .expect("the stub");
    for (line, text) in [(1, "alpha one"), (5, "gamma three")] {
        let at = c
            .eval(&format!(
                "(b => {{ const range = document.createRange(); range.selectNodeContents(b); \
                   const r = range.getClientRects()[0]; return [r.left + 5, r.top + r.height / 2]; }}) \
                 (document.querySelector('#p1 .blk[data-line=\"{line}\"] .md :is(p, li)'))"
            ))
            .expect("the block's text");
        c.triple_click(at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
        // The double-click inside the triple-click copies the first word before.
        c.until(
            &mut r,
            "the copy",
            &format!("window.copied?.startsWith({text:?})"),
        );
        assert_eq!(c.eval("window.copied"), Ok(json!(text)));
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
