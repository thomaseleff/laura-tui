//! The layout from `laura --web` end to end, with its own `HOME`: Laura's folder holds
//! `settings.json`, its lock on `settings.lock` (flock on Unix, `LockFileEx` on Windows) and the
//! journal that picks the start canvas.

use super::*;

/// A drag of the drawer's grip saves the height in `~/.laura/settings.json`, and a workspace that
/// starts later shows the drawer at that height; Laura keeps it within 20–85%, and a reset removes
/// it.
#[test]
fn the_drawer_height_is_saved_for_every_workspace() -> Result<()> {
    let home = tempfile::tempdir()?;
    let (_a, mut ws) = laura_web_in(home.path())?;
    let file = home.path().join(".laura/settings.json");
    let saved = || -> Value {
        std::fs::read_to_string(&file)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .map_or(Value::Null, |v| v["drawer"].clone())
    };
    // `percent` null: a double-click on the grip, which resets the height.
    let mut set = |percent: Value, shown: u64| {
        send(&mut ws, json!({"act": "drawer_height", "percent": percent}));
        raw_layout_when(&mut ws, "the height", |v| v["drawer_height"] == shown);
    };

    set(json!(40), 40);
    assert_eq!(saved(), 40);
    let (_b, mut wb) = laura_web_in(home.path())?;
    let first = raw_layout_when(&mut wb, "a height", |v| !v["drawer_height"].is_null());
    assert_eq!(first["drawer_height"], 40, "{first}");

    set(json!(95), 85);
    assert_eq!(saved(), 85);
    set(json!(5), 20);
    assert_eq!(saved(), 20);

    // Over the canvas, the drawer goes back to the start height.
    set(Value::Null, 36);
    assert_eq!(saved(), Value::Null);

    // A step and a reset in one loop end at the height that Laura showed: Laura sends the layout
    // again, so the web app drops the step that it showed.
    send(&mut ws, json!({"act": "drawer_height", "percent": 59}));
    send(&mut ws, json!({"act": "drawer_height", "percent": null}));
    thread::sleep(Duration::from_millis(100));
    raw_layout_when(&mut ws, "the start height", |v| v["drawer_height"] == 36);
    assert_eq!(saved(), Value::Null);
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

/// A `settings.json` that Laura can't parse, for example after a typo in a hand edit: Laura shows
/// the start height, a drag applies to this workspace only, and the file keeps the user's keys.
#[test]
fn an_invalid_settings_file_stays_as_the_user_left_it() -> Result<()> {
    let home = tempfile::tempdir()?;
    let dir = home.path().join(".laura");
    std::fs::create_dir_all(&dir)?;
    let typo = r#"{"drawer":60,"editor_theme":"laura",}"#;
    std::fs::write(dir.join("settings.json"), typo)?;
    let (_child, mut ws) = laura_web_in(home.path())?;
    let first = raw_layout_when(&mut ws, "a height", |v| !v["drawer_height"].is_null());
    assert_eq!(first["drawer_height"], 36, "{first}");
    send(&mut ws, json!({"act": "drawer_height", "percent": 40}));
    raw_layout_when(&mut ws, "the height 40", |v| v["drawer_height"] == 40);
    assert_eq!(std::fs::read_to_string(dir.join("settings.json"))?, typo);
    Ok(())
}

/// Two Lauras that save a setting at the same moment keep each other's keys: a save waits for
/// another Laura's save, here the test's lock on `settings.lock`.
#[test]
fn a_save_waits_for_another_lauras_save() -> Result<()> {
    let home = tempfile::tempdir()?;
    let dir = home.path().join(".laura");
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("settings.json");
    std::fs::write(&file, r#"{"editor_theme":"neovim"}"#)?;
    let lock = std::fs::File::create(dir.join("settings.lock"))?;
    lock.lock()?;
    let (_child, mut ws) = laura_web_in(home.path())?;
    raw_layout_when(&mut ws, "a height", |v| !v["drawer_height"].is_null());
    send(&mut ws, json!({"act": "drawer_height", "percent": 40}));
    let saved = || -> Value {
        std::fs::read_to_string(&file)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(Value::Null)
    };
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(300) {
        let _ = read(&mut ws);
        assert_eq!(saved(), json!({"editor_theme": "neovim"}));
    }
    drop(lock);
    let start = Instant::now();
    while saved() != json!({"editor_theme": "neovim", "drawer": 40}) {
        let _ = read(&mut ws);
        assert!(
            start.elapsed() < common::DEADLINE,
            "never saved: {}",
            saved()
        );
    }
    Ok(())
}

/// The start height: 36% or 18 rows of the shell, at most 54%, which the web app measures.
fn start_fit() -> Value {
    json!({"rows": 18, "max": 54})
}

/// #213: a new web workspace shows the shell in the drawer over *Get started*, at the start height,
/// until the user's first submitted inline review; a failed submit doesn't count. The first pane
/// takes the canvas's place at the usual height, and the last close brings the canvas back.
#[test]
fn a_new_workspace_starts_in_the_drawer_over_the_start_canvas() -> Result<()> {
    let home = tempfile::tempdir()?;
    journal_review(home.path(), true)?;
    let (_child, mut ws) = laura_web_in(home.path())?;
    let first = raw_layout_when(&mut ws, "a layout", |_| true);
    assert_eq!(pane_of(&first, 0)["drawer"], true, "{first}");
    assert_eq!(first["canvas"], "start", "{first}");
    assert_eq!(first["drawer_height"], 36, "{first}");
    assert_eq!(first["drawer_fit"], start_fit(), "{first}");
    assert_eq!(first["drawer_open"], true, "{first}");
    assert_eq!(
        pairs(&first["hints"]["pane"]),
        "Ctrl+` hide the drawer · Ctrl+. the history · Ctrl+Shift+↑ ↓ drawer height · \
         Ctrl+P find a pane · Ctrl+H keystrokes",
        "{first}"
    );
    // The user clicks a path in the shell.
    std::fs::write(home.path().join("a.rs"), five_lines())?;
    send(&mut ws, json!({"act": "open_path", "path": "a.rs"}));
    let open = raw_layout_when(&mut ws, "pane 1", |v| !pane_of(v, 1).is_null());
    assert_eq!(open["canvas"], Value::Null, "{open}");
    assert_eq!(open["drawer_fit"], Value::Null, "{open}");
    assert_eq!(open["drawer_height"], 54, "{open}");
    send(&mut ws, json!({"act": "close", "pane": 1}));
    let back = raw_layout_when(&mut ws, "the canvas", |v| pane_of(v, 1).is_null());
    assert_eq!(back["canvas"], "start", "{back}");
    assert_eq!(back["drawer_fit"], start_fit(), "{back}");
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
    let calm = raw_layout_when(&mut ws, "the calm canvas", |l| l["canvas"] == "calm");
    assert_eq!(calm["drawer_fit"], start_fit(), "{calm}");
    Ok(())
}

/// A height the user set applies over the canvas too: no start height.
#[test]
fn a_saved_drawer_height_replaces_the_start_height() -> Result<()> {
    let home = tempfile::tempdir()?;
    let dir = home.path().join(".laura");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("settings.json"), r#"{"drawer":60}"#)?;
    let (_child, mut ws) = laura_web_in(home.path())?;
    let first = raw_layout_when(&mut ws, "a layout", |_| true);
    assert_eq!(first["canvas"], "start", "{first}");
    assert_eq!(first["drawer_height"], 60, "{first}");
    assert_eq!(first["drawer_fit"], Value::Null, "{first}");
    Ok(())
}
