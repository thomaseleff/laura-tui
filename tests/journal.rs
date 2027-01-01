//! `ready --session` names a journal; a later `open` tees an event into that session's NDJSON,
//! and each command on the pane names the pane's file. Only the user can read the journal.
//! Drives the real seam (binary → socket → `Tab::drain`) with `HOME` pointed at a tempdir.

mod common;

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use assert_cmd::Command;
use laura::{Rect, Tab};

fn drive_tab(tab: &mut Tab, args: &[&str]) {
    let name = tab.socket.clone();
    let a: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let (tx, rx) = mpsc::channel();
    let h = thread::spawn(move || {
        let out = Command::cargo_bin("laura")
            .unwrap()
            .args(&a)
            .env("LAURA_TAB", &name)
            .output()
            .unwrap();
        tx.send((
            out.status.success(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ))
        .unwrap();
    });
    let start = Instant::now();
    let (ok, err) = loop {
        tab.drain(Rect::new(0, 0, 120, 40));
        if let Ok(res) = rx.try_recv() {
            break res;
        }
        assert!(start.elapsed() < common::DEADLINE, "client timed out");
        thread::sleep(Duration::from_millis(5));
    };
    h.join().unwrap();
    assert!(ok, "laura {args:?} exited non-zero: {err}");
}

#[test]
fn ready_names_a_session_and_open_is_journaled() -> Result<()> {
    let dir = tempfile::tempdir()?;
    // SAFETY: single test in this binary; nothing else reads the env concurrently.
    unsafe {
        std::env::set_var("HOME", dir.path());
        std::env::set_var("USERPROFILE", dir.path());
    }

    // Laura's folder: the cwd Laura starts in, which `ready` logs as `root`.
    let folder = tempfile::tempdir()?;
    std::env::set_current_dir(folder.path())?;

    // Changed since its commit to a git repo, which `diff` needs.
    let file = folder.path().join("f.txt");
    std::fs::write(&file, "one\ntwo\n")?;
    for args in [
        &["init", "-q"][..],
        &["add", "f.txt"],
        &[
            "-c",
            "user.email=t@t",
            "-c",
            "user.name=t",
            "-c",
            "commit.gpgsign=false",
        ],
    ] {
        let mut git = std::process::Command::new("git");
        git.args(args).current_dir(folder.path());
        if args[0] == "-c" {
            git.args(["commit", "-q", "-m", "init"]);
        }
        assert!(git.status()?.success(), "git {args:?}");
    }
    std::fs::write(&file, "one\nthree\n")?;
    let path = file.to_str().unwrap();

    let cmd = portable_pty::CommandBuilder::new(if cfg!(windows) { "cmd.exe" } else { "/bin/sh" });
    let mut tab = Tab::spawn(cmd, 24, 80)?;

    let ndjson = dir
        .path()
        .join(".laura")
        .join("sessions")
        .join("audit-test.ndjson");
    // A folder and a journal that an older Laura created, readable by others.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(ndjson.parent().unwrap())?;
        std::fs::set_permissions(
            ndjson.parent().unwrap(),
            std::fs::Permissions::from_mode(0o755),
        )?;
        std::fs::write(&ndjson, "")?;
        std::fs::set_permissions(&ndjson, std::fs::Permissions::from_mode(0o644))?;
    }

    drive_tab(&mut tab, &["ready", "--session", "audit-test"]);
    drive_tab(&mut tab, &["open", path]);
    drive_tab(&mut tab, &["highlight", "1", "--pane", "1"]);
    drive_tab(&mut tab, &["diff", "--pane", "1"]);
    drive_tab(&mut tab, &["focus", "1"]);
    drive_tab(&mut tab, &["close", "1"]);
    // After the close: the agent's comment starts a thread, which holds the pane open.
    drive_tab(&mut tab, &["open", path]);
    drive_tab(&mut tab, &["comment", "2", "why?", "--pane", "2"]);

    let body = std::fs::read_to_string(&ndjson)?;
    // The journal holds the chat's text: only the user can read it.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&ndjson)?.permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "the journal's mode is {mode:o}");
        let mode = std::fs::metadata(ndjson.parent().unwrap())?
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700, "the journal folder's mode is {mode:o}");
    }
    assert!(
        body.contains(r#""type":"ready""#),
        "ready event missing: {body}"
    );
    let ready: serde_json::Value = serde_json::from_str(body.lines().next().unwrap())?;
    assert_eq!(
        ready["root"].as_str().map(std::path::PathBuf::from),
        Some(laura_root(folder.path())),
        "ready names Laura's folder: {body}"
    );
    assert!(
        body.contains(r#""type":"open""#),
        "open event missing: {body}"
    );
    assert!(
        body.contains(r#""session":"audit-test""#),
        "session id not stamped: {body}"
    );
    // Each command on a pane names the pane's file, as `open` does.
    let events: Vec<serde_json::Value> = body
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    for kind in ["open", "highlight", "comment", "diff", "focus", "close"] {
        let e = events.iter().find(|e| e["type"] == kind);
        assert_eq!(
            e.and_then(|e| e["path"].as_str()),
            Some(path),
            "{kind} names the file: {body}"
        );
    }
    // Every event carries a build version; commit hash may be appended (X.Y.Z+abc1234)
    // off a checkout, so assert the CARGO_PKG_VERSION prefix rather than the full string.
    assert!(
        body.contains(&format!(r#""version":"{}"#, env!("CARGO_PKG_VERSION"))),
        "version not stamped: {body}"
    );
    Ok(())
}

/// `path` as `ready` logs it: canonical, without Windows' `\\?\` prefix.
fn laura_root(path: &std::path::Path) -> std::path::PathBuf {
    let p = path.canonicalize().unwrap();
    let s = p.to_string_lossy();
    std::path::PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s))
}
