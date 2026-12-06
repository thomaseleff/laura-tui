//! Laura's browser starts when Laura can't write Chrome's log in Laura's log folder (#313): Laura
//! keeps Chrome's log in the profile instead. Its own test binary, because the test changes
//! `LAURA_LOG_DIR` for the whole process.

mod common;
#[path = "common/web.rs"]
#[allow(dead_code)] // each test crate uses part of the rig
mod rig;

use std::path::Path;

use anyhow::Result;
use serde_json::Value;

use rig::*;

#[test]
fn laura_s_browser_starts_when_laura_cant_write_chrome_s_log() -> Result<()> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("browser_log");
    std::fs::create_dir_all(&dir)?;
    let (name, fail) = if cfg!(windows) {
        ("chrome.cmd", "@echo %* 1>&2\r\n@exit /b 1\r\n")
    } else {
        ("chrome", "#!/bin/sh\necho \"$@\" >&2\nexit 1\n")
    };
    let chrome = dir.join(name);
    common::write_script(&chrome, fail);
    let not_a_folder = dir.join("not-a-folder");
    std::fs::write(&not_a_folder, "")?;

    let mut r = Rig::new()?;
    // SAFETY: after `Rig::new`'s `common::trace`, the last write to the environment; this binary's
    // only test, so no other thread reads it.
    unsafe { std::env::set_var("LAURA_LOG_DIR", &not_a_folder) };
    r.tab.browser_path = Ok(chrome);
    let ready: Value = serde_json::from_str(&r.drive(&["ready"]))?;
    let out = r.run(&["open", "http://127.0.0.1:1/"]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("exited as it started"), "{err}");
    assert!(!err.contains("couldn't create"), "{err}");

    let journal = std::fs::read_to_string(ready["journal"].as_str().unwrap_or(""))?;
    let event: Value = journal
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|e| e["type"] == "browser")
        .expect("a browser event");
    let output = event["output"].as_str().unwrap_or_default();
    assert!(
        output.contains("--disable-background-networking"),
        "{output}"
    );
    Ok(())
}
