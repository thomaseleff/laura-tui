//! The layout from `laura --web` end to end, with its own `HOME`: Laura's folder holds
//! `settings.json`, its lock on `settings.lock` (flock on Unix, `LockFileEx` on Windows) and the
//! journal that picks the start canvas.

use super::*;

/// A `settings.json` from an earlier Laura still holds the drawer's height: the workspace starts
/// with the shell at the left, and the file keeps the key (#455).
#[test]
fn a_settings_file_with_a_drawer_height_starts_a_workspace() -> Result<()> {
    let home = tempfile::tempdir()?;
    let dir = home.path().join(".laura");
    std::fs::create_dir_all(&dir)?;
    let old = r#"{"drawer":60,"editor_theme":"laura"}"#;
    std::fs::write(dir.join("settings.json"), old)?;
    let (_child, mut ws) = laura_web_in(home.path())?;
    let first = raw_layout_when(&mut ws, "a layout", |_| true);
    assert_eq!(first["canvas"], "start", "{first}");
    assert_eq!(pane_of(&first, 0)["collapsed"], false, "{first}");
    assert_eq!(std::fs::read_to_string(dir.join("settings.json"))?, old);
    Ok(())
}

/// An earlier Laura's `~/.laura/editor-theme` moves into `settings.json` at start, so the user
/// doesn't get the wizard again.
#[test]
fn an_earlier_editor_theme_moves_into_the_settings() -> Result<()> {
    let home = tempfile::tempdir()?;
    let dir = home.path().join(".laura");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("editor-theme"), "laura\n")?;
    let (_child, _url) = laura_start(home.path(), &["--", PROGRAM], Some(home.path()))?;
    let start = Instant::now();
    loop {
        let saved = std::fs::read_to_string(dir.join("settings.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok());
        if saved.is_some_and(|v| v["editor_theme"] == "laura") && !dir.join("editor-theme").exists()
        {
            return Ok(());
        }
        assert!(start.elapsed() < common::DEADLINE, "the theme never moved");
        thread::sleep(Duration::from_millis(50));
    }
}

/// A `settings.json` that Laura can't parse, for example after a typo in a hand edit: the move of
/// an earlier Laura's theme fails, and the file keeps the user's keys.
#[test]
fn an_invalid_settings_file_stays_as_the_user_left_it() -> Result<()> {
    let home = tempfile::tempdir()?;
    let dir = home.path().join(".laura");
    std::fs::create_dir_all(&dir)?;
    let typo = r#"{"include_ignored":true,"editor_theme":"laura",}"#;
    std::fs::write(dir.join("settings.json"), typo)?;
    std::fs::write(dir.join("editor-theme"), "neovim\n")?;
    let (_child, mut ws) = laura_web_in(home.path())?;
    raw_layout_when(&mut ws, "a layout", |_| true);
    assert_eq!(std::fs::read_to_string(dir.join("settings.json"))?, typo);
    assert!(dir.join("editor-theme").exists());
    Ok(())
}

/// Two Lauras that save a setting at the same moment keep each other's keys: a save, here the move
/// of an earlier Laura's theme, waits for another Laura's save, here the test's lock on
/// `settings.lock`.
#[test]
fn a_save_waits_for_another_lauras_save() -> Result<()> {
    let home = tempfile::tempdir()?;
    let dir = home.path().join(".laura");
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("settings.json");
    std::fs::write(&file, r#"{"include_ignored":true}"#)?;
    std::fs::write(dir.join("editor-theme"), "neovim\n")?;
    let lock = std::fs::File::create(dir.join("settings.lock"))?;
    lock.lock()?;
    let path = home.path().to_path_buf();
    let laura = thread::spawn(move || laura_start(&path, &["--", PROGRAM], Some(&path)));
    let saved = || -> Value {
        std::fs::read_to_string(&file)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(Value::Null)
    };
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(300) {
        assert_eq!(saved(), json!({"include_ignored": true}));
        thread::sleep(Duration::from_millis(20));
    }
    drop(lock);
    let start = Instant::now();
    while saved() != json!({"include_ignored": true, "editor_theme": "neovim"}) {
        assert!(
            start.elapsed() < common::DEADLINE,
            "never saved: {}",
            saved()
        );
        thread::sleep(Duration::from_millis(20));
    }
    let _child = laura.join().expect("laura_start doesn't panic")?;
    Ok(())
}

/// #213: a new web workspace shows the shell at the left of *Get started* until the user's first
/// submitted inline review; a failed submit doesn't count. The first pane takes the canvas's place,
/// and the last close brings the canvas back.
#[test]
fn a_new_workspace_starts_with_the_shell_beside_the_start_canvas() -> Result<()> {
    let home = tempfile::tempdir()?;
    journal_review(home.path(), true)?;
    let (_child, mut ws) = laura_web_in(home.path())?;
    let first = raw_layout_when(&mut ws, "a layout", |_| true);
    assert_eq!(pane_of(&first, 0)["collapsed"], false, "{first}");
    assert_eq!(first["canvas"], "start", "{first}");
    assert_eq!(
        pairs(&first["hints"]["pane"]),
        "Ctrl+` collapse the shell · Ctrl+P find a pane · Ctrl+H keystrokes",
        "{first}"
    );
    // The user clicks a path in the shell.
    std::fs::write(home.path().join("a.rs"), five_lines())?;
    send(&mut ws, json!({"act": "open_path", "path": "a.rs"}));
    let open = raw_layout_when(&mut ws, "pane 1", |v| !pane_of(v, 1).is_null());
    assert_eq!(open["canvas"], Value::Null, "{open}");
    send(&mut ws, json!({"act": "close", "pane": 1}));
    let back = raw_layout_when(&mut ws, "the canvas", |v| pane_of(v, 1).is_null());
    assert_eq!(back["canvas"], "start", "{back}");
    Ok(())
}

/// After the user's first submitted inline review, in any folder, a new workspace shows the calm
/// canvas.
#[test]
fn a_workspace_after_a_review_starts_over_the_calm_canvas() -> Result<()> {
    let home = tempfile::tempdir()?;
    journal_review(home.path(), false)?;
    let (_child, mut ws) = laura_web_in(home.path())?;
    // The first layout can show the glance while Laura reads the folder.
    raw_layout_when(&mut ws, "the calm canvas", |l| l["canvas"] == "calm");
    Ok(())
}
