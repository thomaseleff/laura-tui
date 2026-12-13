//! The pane selector's files in a folder outside git (#353): Laura walks the folder and leaves out
//! the hidden names. Its own test binary, because it changes the process's folder.

mod common;
#[path = "common/web.rs"]
#[allow(dead_code)] // each test crate uses part of the rig
mod rig;

use common::Result;
use serde_json::json;

use rig::*;

#[test]
fn the_pane_selector_lists_a_folder_outside_git() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for f in ["a.txt", "sub/b.md", ".hidden/c.txt", ".env"] {
        let p = dir.path().join(f);
        std::fs::create_dir_all(p.parent().unwrap())?;
        std::fs::write(p, "x")?;
    }
    // Laura's folder is the folder it starts in. The binary's one test.
    std::env::set_current_dir(dir.path())?;
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    rig.act(&mut ws, json!({"act": "overlay", "overlay": "selector"}));
    let f = rig
        .until(&mut ws, "the files frame", |f| f.is("files"))
        .json();
    assert_eq!(f["files"], json!(["a.txt", "sub/b.md"]));
    Ok(())
}
