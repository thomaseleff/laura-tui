use super::line_marks::with_file;
use super::*;

/// #407: the space between two blocks' text boxes is a docs site's.
#[test]
fn markdown_blocks_sit_as_on_a_docs_site() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let text = "alpha\n\nbeta\n\n\n## Head\n\ngamma\n\n- a\n- b\n\n* c\n\n* d\n\n# Top\n";
    let (_r, c, _dir) = with_file(&path, "doc.md", text)?;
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
    let (mut r, c, _dir) = with_file(&path, "doc.md", "alpha\n\nbeta\n\n- a\n- b\n")?;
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
