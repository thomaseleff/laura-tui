//! An editor pane's unsaved marker, which `editor.rs` keeps in the temp folder.

use super::*;

#[test]
fn an_editor_panes_layout_marks_unsaved_edits() -> Result<()> {
    let mut rig = Rig::new()?;
    rig.tab.editor = Ok(fake_nvim());
    let mut ws = rig.connect();
    let (_dir, path) = file("a.rs", &five_lines())?;
    rig.drive(&["open", "--edit", &path]);
    let unsaved = |want: bool| move |f: &Frame| matches!(f, Frame::Json(v) if v["t"] == "layout" && v["panes"][1]["unsaved"] == want);
    rig.until(&mut ws, "saved", unsaved(false));
    // Neovim's marker for unsaved edits (src/editor.rs `modified`).
    let dirty = std::env::temp_dir().join(format!("{}-1.dirty", rig.tab.socket));
    std::fs::write(&dirty, "")?;
    rig.until(&mut ws, "unsaved", unsaved(true));
    std::fs::remove_file(&dirty)?;
    Ok(())
}
