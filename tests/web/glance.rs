//! The project at a glance (#214): after the user's first submitted inline review, the start
//! canvas shows the folder's README, its git changes or latest commit, and the recent sessions in
//! the folder. With nothing to show, the canvas is the calm canvas.

use super::*;

/// A README link on the canvas opens its file, from Laura's folder, at its heading.
#[test]
fn a_readme_link_opens_its_file_at_the_heading() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let r = rig.act(
        &mut ws,
        json!({"act": "open_link", "pane": 0, "href": "docs/navigation.md#the-drawer"}),
    );
    assert_eq!(r["ok"], true, "{r}");
    let nav = std::fs::read_to_string("docs/navigation.md")?;
    let line = nav
        .lines()
        .position(|l| l == "## The drawer")
        .expect("the heading")
        + 1;
    assert_eq!(rig.tab.panels[&1].cursor_line() as usize, line);
    let r = rig.act(
        &mut ws,
        json!({"act": "open_link", "pane": 0, "href": "#x"}),
    );
    assert_eq!(r["text"], "⚠ The link target #x does not exist.", "{r}");
    Ok(())
}
