//! The pane selector's files (#353): outside git, Laura walks the folder and leaves out the hidden
//! names and a link to a folder; in git, Laura leaves out a tracked file deleted from disk; in a
//! folder that git ignores, Laura walks the folder, and keeps the first 50,000 files by name. Its
//! own test binary, because it changes the process's folder.

mod common;
#[path = "common/web.rs"]
#[allow(dead_code)] // each test crate uses part of the rig
mod rig;

use std::process::Command;

use common::Result;
use serde_json::{Value, json};

use rig::*;

/// Opens the pane selector, waits for its `files` frame, and closes the pane selector.
fn files(rig: &mut Rig, ws: &mut Ws) -> Value {
    rig.act(ws, json!({"act": "overlay", "overlay": "selector"}));
    let f = rig.until(ws, "the files frame", |f| f.is("files")).json();
    rig.act(ws, json!({"act": "overlay", "overlay": null}));
    f["files"].clone()
}

fn git(dir: &std::path::Path, args: &[&str]) -> Result<()> {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.email=t@t", "-c", "user.name=t"])
        .args(args)
        .status()?
        .success();
    assert!(ok, "git {args:?}");
    Ok(())
}

#[test]
fn the_pane_selector_lists_only_files_on_disk() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for f in ["a.txt", "sub/b.md", ".hidden/c.txt", ".env"] {
        let p = dir.path().join(f);
        std::fs::create_dir_all(p.parent().unwrap())?;
        std::fs::write(p, "x")?;
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.path().join("sub"), dir.path().join("link"))?;
    // Laura's folder is the folder it starts in. The binary's one test.
    std::env::set_current_dir(dir.path())?;
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    assert_eq!(files(&mut rig, &mut ws), json!(["a.txt", "sub/b.md"]));

    git(dir.path(), &["init", "-q"])?;
    std::fs::write(dir.path().join("gone.md"), "x")?;
    git(dir.path(), &["add", "gone.md"])?;
    git(dir.path(), &["commit", "-qm", "gone"])?;
    std::fs::remove_file(dir.path().join("gone.md"))?;
    let listed = files(&mut rig, &mut ws);
    let listed = listed.as_array().expect("a list of files");
    assert!(listed.contains(&json!("a.txt")), "{listed:?}");
    assert!(!listed.contains(&json!("gone.md")), "{listed:?}");

    // git lists no file, so Laura walks the folder.
    std::fs::write(dir.path().join(".gitignore"), "*")?;
    git(dir.path(), &["rm", "-q", "--cached", "gone.md"])?;
    assert_eq!(files(&mut rig, &mut ws), json!(["a.txt", "sub/b.md"]));

    // A folder past 50,000 files keeps the first ones by name: `big/` before `sub/`.
    std::fs::create_dir(dir.path().join("big"))?;
    for i in 0..50_000 {
        std::fs::write(dir.path().join(format!("big/{i:05}.txt")), "")?;
    }
    let listed = files(&mut rig, &mut ws);
    let listed = listed.as_array().expect("a list of files");
    assert_eq!(listed.len(), 50_000);
    assert!(listed.contains(&json!("a.txt")));
    assert!(!listed.contains(&json!("sub/b.md")));
    Ok(())
}
