//! The layout frame: the panes' rects, the drawer and dock, the start canvas, the drawer's saved
//! and start heights, the fit of a split, the splits the user drags, the icons, the hint line and
//! the help.

use super::*;

#[test]
fn the_layout_describes_each_pane() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (_dir, path) = changed_file(
        "a.rs",
        &five_lines(),
        &five_lines().replace("line 2", "line 2 CHANGED"),
    )?;
    rig.drive(&["open", &path]);
    rig.drive(&["ready"]);
    rig.drive(&["highlight", "--pane", "1", "2", "3"]);
    let acted = rig.act(&mut ws, json!({"act": "toggle_diff", "pane": 1}));
    assert_eq!(acted["ok"], true, "{acted}");
    let layout = rig
        .until(
            &mut ws,
            "diff view",
            |f| matches!(f, Frame::Json(v) if v["t"] == "layout" && v["panes"][1]["diff"] == true),
        )
        .json();
    let p = &layout["panes"][1];
    assert_eq!(p["name"], "a.rs", "{p}");
    assert!(
        p["path"].as_str().is_some_and(|s| s.ends_with("a.rs")),
        "{p}"
    );
    assert_eq!(p["added"], 1, "{p}");
    assert_eq!(p["removed"], 1, "{p}");
    assert_eq!(p["highlight"], json!([2, 3]), "{p}");
    assert_eq!(layout["panes"][0]["name"], "shell");
    Ok(())
}

/// #277: a tail pane goes by its `--title` in its pane header, not by its spool's file name.
#[test]
fn a_tail_pane_is_named_by_its_title() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    assert!(rig.run(&["tail", "--title", "build"]).status.success());
    let layout = rig
        .until(&mut ws, "the tail pane", |f| match f {
            Frame::Json(v) if v["t"] == "layout" => v["panes"]
                .as_array()
                .is_some_and(|ps| ps.iter().any(|p| p["id"] == 1 && p["name"] == "build")),
            _ => false,
        })
        .json();
    let p = &layout["panes"][1];
    assert_eq!(p["name"], "build", "{p}");
    assert!(
        p["path"].as_str().is_some_and(|s| s.ends_with(".txt")),
        "the pane still holds the spool: {p}"
    );
    assert_eq!(layout["panes"][0]["name"], "shell", "{layout}");
    Ok(())
}

/// The shell takes the `--agent` name of the latest `laura ready`, and is `shell` before it.
#[test]
fn the_shell_takes_the_agents_name() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let layout = rig.until(&mut ws, "layout", |f| f.is("layout")).json();
    assert_eq!(layout["panes"][0]["name"], "shell", "{layout}");
    rig.drive(&["ready", "--agent", "claude"]);
    rig.until(
        &mut ws,
        "the agent's name",
        |f| matches!(f, Frame::Json(v) if v["t"] == "layout" && v["panes"][0]["name"] == "claude"),
    );
    Ok(())
}

/// Pane `id`'s cells in a `layout` frame: x, y, w, h.
fn cells(layout: &Value, id: u64) -> [u64; 4] {
    let p = pane_of(layout, id);
    ["x", "y", "w", "h"].map(|k| p[k].as_u64().unwrap_or(u64::MAX))
}

/// #187: the panes fill the workspace and the shell floats in the drawer, from the start (#213).
/// The drawer follows the focus in the web app.
#[test]
fn a_pane_fills_the_workspace_and_the_shell_floats_in_the_drawer() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let first = layout_when(&mut rig, &mut ws, "layout", |_| true);
    assert_eq!(pane_of(&first, 0)["drawer"], true, "{first}");
    let (_dir, path) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &path]);
    let layout = layout_when(&mut rig, &mut ws, "pane 1", |v| v["focus"] == 1);
    let (cols, rows) = (layout["cols"].as_u64(), layout["rows"].as_u64());
    let whole = [0, 0, cols.unwrap_or(0), rows.unwrap_or(0)];
    assert_eq!(cells(&layout, 1), whole, "{layout}");
    assert_eq!(cells(&layout, 0), whole, "{layout}");
    assert_eq!(pane_of(&layout, 0)["drawer"], true, "{layout}");
    let report: Value = serde_json::from_str(&rig.drive(&["layout"]))?;
    for id in [0, 1] {
        let r = &report["panes"][id]["rect"];
        assert_eq!((&r["x"], &r["y"]), (&json!(0), &json!(0)), "{report}");
        assert_eq!(
            (&r["width"], &r["height"]),
            (&json!(cols), &json!(rows)),
            "{report}"
        );
    }
    assert_eq!(report["panes"][0]["drawer"], true, "{report}");
    assert!(report["panes"][1].get("drawer").is_none(), "{report}");
    rig.act(&mut ws, json!({"act": "focus", "pane": 0}));
    let open = layout_when(&mut rig, &mut ws, "the shell", |v| v["focus"] == 0);
    assert_eq!(
        open["hints"]["pane"][0],
        json!(["Ctrl+`", "hide the drawer"]),
        "{open}"
    );
    assert_eq!(
        open["hints"]["pane"][1],
        json!(["Ctrl+.", "the history"]),
        "{open}"
    );
    assert_eq!(
        open["hints"]["pane"][2],
        json!(["Ctrl+Shift+↑ ↓", "drawer height"]),
        "{open}"
    );
    rig.act(&mut ws, json!({"act": "focus", "pane": 1}));
    layout_when(&mut rig, &mut ws, "the file pane", |v| v["focus"] == 1);
    Ok(())
}

/// **Show the shell as a pane** shows the shell as the left-most pane, at the full height, with
/// 40% of the width; **Show the shell in a drawer** puts the shell back. Laura keeps the choice
/// for the workspace.
#[test]
fn dock_shows_the_shell_as_a_pane_and_drawer_puts_it_back() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (_dir, path) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &path]);
    let layout = layout_when(&mut rig, &mut ws, "pane 1", |v| v["focus"] == 1);
    let (cols, rows) = (
        layout["cols"].as_u64().unwrap_or(0),
        layout["rows"].as_u64().unwrap_or(0),
    );
    let acted = rig.act(&mut ws, json!({"act": "dock"}));
    assert_eq!(acted["ok"], true, "{acted}");
    let docked = layout_when(&mut rig, &mut ws, "docked", |v| {
        v["panes"][0]["drawer"] == false
    });
    let w = cols * 40 / 100;
    assert_eq!(cells(&docked, 0), [0, 0, w, rows], "{docked}");
    assert_eq!(cells(&docked, 1), [w, 0, cols - w, rows], "{docked}");
    let report: Value = serde_json::from_str(&rig.drive(&["layout"]))?;
    assert!(report["panes"][0].get("drawer").is_none(), "{report}");
    // The choice outlasts the last pane, and the next pane takes the canvas's place.
    rig.drive(&["close", "1"]);
    rig.drive(&["open", &path]);
    let again = layout_when(&mut rig, &mut ws, "pane 2", |v| v["focus"] == 2);
    assert_eq!(pane_of(&again, 0)["drawer"], false, "{again}");
    assert_eq!(cells(&again, 0)[2], w, "{again}");
    rig.act(&mut ws, json!({"act": "drawer"}));
    let back = layout_when(&mut rig, &mut ws, "drawer", |v| {
        v["panes"][0]["drawer"] == true
    });
    assert_eq!(cells(&back, 2), [0, 0, cols, rows], "{back}");
    Ok(())
}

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

/// **Show the shell as a pane** works over the canvas: the shell takes the left 40%. The agent's
/// next `open` without split flags puts the pane in the canvas's place, and `--dry-run` says so.
#[test]
fn dock_over_the_canvas_gives_the_next_pane_its_place() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let first = layout_when(&mut rig, &mut ws, "layout", |_| true);
    let (cols, rows) = (
        first["cols"].as_u64().unwrap_or(0),
        first["rows"].as_u64().unwrap_or(0),
    );
    let acted = rig.act(&mut ws, json!({"act": "dock"}));
    assert_eq!(acted["ok"], true, "{acted}");
    let docked = layout_when(&mut rig, &mut ws, "docked", |v| {
        v["panes"][0]["drawer"] == false
    });
    let w = cols * 40 / 100;
    assert_eq!(cells(&docked, 0), [0, 0, w, rows], "{docked}");
    assert!(!docked["canvas"].is_null(), "{docked}");
    let (_dir, path) = file("a.rs", &five_lines())?;
    let dry: Value = serde_json::from_str(&rig.drive(&["open", &path, "--dry-run"]))?;
    rig.drive(&["open", &path]);
    let report: Value = serde_json::from_str(&rig.drive(&["layout"]))?;
    let rect = |r: &Value, id: usize| r["panes"][id]["rect"].clone();
    assert_eq!(
        rect(&report, 1),
        json!({"x": w, "y": 0, "width": cols - w, "height": rows}),
        "{report}"
    );
    assert_eq!(rect(&dry, 1), rect(&report, 1), "{dry}");
    assert_eq!(rect(&dry, 0), rect(&report, 0), "{dry}");
    Ok(())
}

/// The shell docks only when every pane still fits beside the shell.
#[test]
fn dock_needs_room_for_every_pane() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    send(&mut ws, json!({"view": {"cols": 40, "rows": 20}}));
    rig.until(
        &mut ws,
        "resized layout",
        |f| matches!(f, Frame::Json(v) if v["t"] == "layout" && v["cols"] == 40),
    );
    let (_a, a) = file("a.rs", &five_lines())?;
    let (_b, b) = file("b.rs", &five_lines())?;
    rig.drive(&["open", &a]);
    // Pane 2 gets 4 of the 40 columns, and would get 2 beside the shell.
    rig.drive(&["open", &b, "--split", "1", "--dir", "h", "--ratio", "8"]);
    layout_when(&mut rig, &mut ws, "pane 2", |v| v["focus"] == 2);
    let acted = rig.act(&mut ws, json!({"act": "dock"}));
    assert_eq!(acted["ok"], false, "{acted}");
    assert_eq!(acted["text"], NO_ROOM_TO_DOCK, "{acted}");
    let report: Value = serde_json::from_str(&rig.drive(&["layout"]))?;
    assert_eq!(report["panes"][0]["drawer"], true, "{report}");
    Ok(())
}

/// A close doesn't open the drawer: Laura focuses the first other pane, and with none left the
/// shell takes the focus, in the drawer over the canvas.
#[test]
fn a_close_in_drawer_mode_focuses_another_pane() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (_a, a) = file("a.rs", &five_lines())?;
    let (_b, b) = file("b.rs", &five_lines())?;
    rig.drive(&["open", &a]);
    rig.drive(&["open", &b]);
    layout_when(&mut rig, &mut ws, "pane 2", |v| v["focus"] == 2);
    rig.act(&mut ws, json!({"act": "close", "pane": 2}));
    let one = layout_when(&mut rig, &mut ws, "one pane", |v| {
        v["panes"].as_array().is_some_and(|p| p.len() == 2)
    });
    assert_eq!(one["focus"], 1, "{one}");
    rig.act(&mut ws, json!({"act": "close", "pane": 1}));
    let alone = layout_when(&mut rig, &mut ws, "the shell alone", |v| {
        v["panes"].as_array().is_some_and(|p| p.len() == 1)
    });
    assert_eq!(alone["focus"], 0, "{alone}");
    assert_eq!(pane_of(&alone, 0)["drawer"], true, "{alone}");
    let whole = [
        0,
        0,
        alone["cols"].as_u64().unwrap_or(0),
        alone["rows"].as_u64().unwrap_or(0),
    ];
    assert_eq!(cells(&alone, 0), whole, "{alone}");
    Ok(())
}

/// In drawer mode, Laura tiles as if the shell weren't there: a second open dwindles across the
/// whole area, and a split of the shell splits the first other pane.
#[test]
fn drawer_mode_tiles_without_the_shell() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (_a, a) = file("a.rs", &five_lines())?;
    let (_b, b) = file("b.rs", &five_lines())?;
    rig.drive(&["open", &a]);
    rig.drive(&["open", &b]);
    let two = layout_when(&mut rig, &mut ws, "pane 2", |v| v["focus"] == 2);
    let (cols, rows) = (
        two["cols"].as_u64().unwrap_or(0),
        two["rows"].as_u64().unwrap_or(0),
    );
    assert_eq!(cells(&two, 1), [0, 0, cols / 2, rows], "{two}");
    assert_eq!(
        cells(&two, 2),
        [cols / 2, 0, cols - cols / 2, rows],
        "{two}"
    );
    // The focus on the shell is the open drawer; `--split 0` names the shell too.
    rig.drive(&["focus", "0"]);
    rig.drive(&["open", &a, "--dir", "h"]);
    let three = layout_when(&mut rig, &mut ws, "pane 3", |v| v["focus"] == 3);
    assert_eq!(
        cells(&three, 1)[2] + cells(&three, 3)[2],
        cols / 2,
        "{three}"
    );
    assert_eq!(cells(&three, 2), cells(&two, 2), "{three}");
    rig.drive(&["open", &b, "--split", "0", "--dir", "v"]);
    let four = layout_when(&mut rig, &mut ws, "pane 4", |v| v["focus"] == 4);
    assert_eq!(cells(&four, 1)[3] + cells(&four, 4)[3], rows, "{four}");
    Ok(())
}

/// `Shift+S` focuses the shell, which opens the drawer, so the user sees the agent answer.
#[test]
fn a_submit_opens_the_drawer() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (_dir, path) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &path]);
    rig.drive(&["ready"]);
    rig.act(
        &mut ws,
        json!({"act": "comment", "pane": 1, "line": 2, "text": "why"}),
    );
    let acted = rig.act(&mut ws, json!({"act": "submit", "pane": 1, "body": ""}));
    assert_eq!(acted["ok"], true, "{acted}");
    // `act` keeps the layouts from before the submit, when the shell had the focus too.
    layout_when(&mut rig, &mut ws, "the shell in the drawer", |v| {
        v["focus"] == 0 && pane_of(v, 0)["drawer"] == true
    });
    Ok(())
}

/// #112: a bare open fits a stacked pane to its file's rows plus the web app's three-row border.
/// The browser draws markdown blocks taller than their rows, so a markdown file gets half. The
/// shell is in the drawer, so the second pane splits the first side by side, and the third stacks.
#[test]
fn a_stacked_split_fits_a_plain_file_but_not_markdown_in_the_web_app() -> Result<()> {
    for (name, body, want) in [
        ("c.txt", five_lines(), 8),
        ("c.txt", String::new(), 4),
        ("c.md", "# Title\n\npara\n".to_string(), 20),
    ] {
        let mut rig = Rig::new()?;
        let (_a, a) = file("a.txt", "x\n")?;
        let (_b, b) = file("b.txt", "x\n")?;
        let (_c, path) = file(name, &body)?;
        rig.drive(&["open", &a]);
        rig.drive(&["open", &b]);
        rig.drive(&["open", &path]);
        let report: Value = serde_json::from_str(&rig.drive(&["layout"]))?;
        assert_eq!(report["panes"][3]["rect"]["height"], want, "{report}");
    }
    Ok(())
}

/// The web app wraps a file pane's line inside the border, less the gutter's blank cell, and
/// `laura layout` counts its rows at that width.
#[test]
fn web_layout_counts_the_gutter_column() -> Result<()> {
    let mut rig = Rig::new()?;
    // Plain text wraps; code clips.
    let (_dir, path) = file("a.txt", "x\n")?;
    rig.drive(&["open", &path]);
    let report: Value = serde_json::from_str(&rig.drive(&["layout"]))?;
    let w = report["panes"][1]["rect"]["width"].as_u64().expect("width") as usize;
    // Fills the TUI's text width exactly: the border's two columns, then a line number of at least
    // two digits and the space after it (`Panel::gutter_width`).
    std::fs::write(&path, format!("{}\n", "y".repeat(w - 2 - 3)))?;
    let start = Instant::now();
    while !rig.tab.panels[&1].content.contains('y') {
        assert!(
            start.elapsed() < common::DEADLINE,
            "the pane never reloaded"
        );
        rig.pump();
        thread::sleep(Duration::from_millis(10));
    }
    let report: Value = serde_json::from_str(&rig.drive(&["layout"]))?;
    assert_eq!(report["panes"][1]["content_rows"], 2, "{report}");
    Ok(())
}

#[test]
fn pane_html_escapes_the_file() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    // Not `.html`, which shows as a page.
    let (_dir, path) = file("a.xml", "<script>alert(1)</script>\n")?;
    rig.drive(&["open", &path]);
    let html = pane_frame(&mut rig, &mut ws, 1)["html"]
        .as_str()
        .unwrap_or("")
        .to_string();
    assert!(rows(&html)[0].1.contains("&lt;script&gt;"), "{html}");
    assert!(!html.contains("<script"), "{html}");
    Ok(())
}

#[test]
fn the_pane_selector_hint_names_its_keystrokes() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    rig.act(&mut ws, json!({"act": "overlay", "overlay": "selector"}));
    let layout = layout_with(&mut rig, &mut ws, "the pane selector", |v| {
        v["modes"] == json!(["selector"])
    });
    let hint = pairs(&layout["hints"]["mode"]);
    assert_eq!(
        hint, "↑ ↓ select · Enter focus · type an id to focus at once · Esc close",
        "{layout}"
    );
    Ok(())
}

#[test]
fn the_help_names_the_mockups_groups() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let strings = rig.until(&mut ws, "strings", |f| f.is("strings")).json();
    let groups: Vec<&str> = strings["help"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| g[0].as_str())
        .collect();
    for g in [
        "Workspace",
        "In a focused file pane",
        "In an editor pane",
        "Typing a comment or review body",
    ] {
        assert!(groups.contains(&g), "{groups:?}");
    }
    assert!(
        strings["help_note"]
            .as_str()
            .is_some_and(|n| n.contains("Hover a button to see its keystroke")),
        "{strings}"
    );
    Ok(())
}

#[test]
fn comment_mode_names_its_keystrokes() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let strings = rig.until(&mut ws, "strings", |f| f.is("strings")).json();
    let group = strings["help"]
        .as_array()
        .and_then(|gs| gs.iter().find(|g| g[0] == "Comment mode on an HTML page"))
        .expect("a comment mode group");
    assert!(
        group[1]
            .as_array()
            .is_some_and(|keys| keys.iter().any(|k| k[0] == "Esc"))
    );
    let layout = rig.until(&mut ws, "layout", |f| f.is("layout")).json();
    assert!(pairs(&layout["hints"]["comment_mode"]).contains("Esc leave comment mode"));
    Ok(())
}

#[test]
fn the_help_names_ctrl_enter_for_each_send() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let strings = rig.until(&mut ws, "strings", |f| f.is("strings")).json();
    let keys = |name: &str| -> Vec<(String, String)> {
        strings["help"]
            .as_array()
            .and_then(|gs| gs.iter().find(|g| g[0] == name))
            .and_then(|g| g[1].as_array())
            .unwrap_or_else(|| panic!("a help group {name:?}"))
            .iter()
            .map(|k| {
                (
                    k[0].as_str().unwrap_or("").into(),
                    k[1].as_str().unwrap_or("").into(),
                )
            })
            .collect()
    };
    let typing = keys("Typing a comment or review body");
    assert!(
        typing
            .iter()
            .any(|(k, d)| k == "Ctrl+Enter" && d.contains("review body"))
    );
    let reply = keys("In the Reply field under a say");
    let reply_keys: Vec<&str> = reply.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(reply_keys, ["Ctrl+Enter", "Enter", "Shift+Enter", "Esc"]);
    // The stay holds only with the hooks; without them Ctrl+Enter shows the shell.
    let stays: Vec<&String> = typing
        .iter()
        .chain(&reply)
        .filter(|(k, d)| k == "Ctrl+Enter" && d.contains("stay on the pane"))
        .map(|(_, d)| d)
        .collect();
    assert_eq!(stays.len(), 2, "{stays:?}");
    assert!(stays.iter().all(|d| d.contains("hooks")), "{stays:?}");
    Ok(())
}

#[test]
fn markdown_html_is_sanitized() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (_dir, path) = file(
        "doc.md",
        "# T {#overlay .row data-line=1}\n\n<script>alert(1)</script>\n\n\
         <b>x</b> [x](javascript:alert(1)) [y](https://example.com) [y](#top) [z](b.md) [w](//h/x.md) <a@b.co> note[^1]\n\n[^1]: foot\n\n```x\trow\ncode data-line=\"1\">\n```\n",
    )?;
    rig.drive(&["open", &path]);
    let html = pane_frame(&mut rig, &mut ws, 1)["html"]
        .as_str()
        .unwrap_or("")
        .to_string();
    assert!(html.contains("&lt;script&gt;"), "{html}");
    assert!(html.contains("&lt;b&gt;"), "{html}");
    assert!(!html.contains("<script") && !html.contains("<b>"), "{html}");
    // Only the `https` link keeps an `href`, a relative link gets a `data-href`, and the
    // footnote reference is text.
    assert_eq!(html.matches(" href=").count(), 1, "{html}");
    assert!(html.contains(r#"href="https://example.com""#), "{html}");
    assert!(html.contains(r##"data-href="#top""##), "{html}");
    assert!(html.contains(r#"data-href="b.md""#), "{html}");
    assert!(!html.contains(r#"data-href="//"#), "{html}");
    assert!(!html.contains(r#"data-href="a@b.co""#), "{html}");
    assert!(html.contains("note[^1]"), "{html}");
    assert!(html.contains("[1]: foot"), "{html}");
    let heading = &blocks(&html)[0].1;
    assert!(!heading.contains("id="), "{heading}");
    assert!(!heading.contains(r#"class="row""#), "{heading}");
    assert_eq!(heading.matches("data-line").count(), 1, "{heading}");
    // An unknown fence language can't add a class, and code can't fake a line's attribute.
    assert!(!html.contains("language-"), "{html}");
    assert!(html.contains("data-line=&quot;1&quot;&gt;"), "{html}");
    Ok(())
}

#[test]
fn the_layout_says_when_the_agent_is_ready() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let layout = rig.until(&mut ws, "layout", |f| f.is("layout")).json();
    assert_eq!(layout["agent"], false, "{layout}");
    rig.drive(&["ready"]);
    rig.until(
        &mut ws,
        "ready layout",
        |f| matches!(f, Frame::Json(v) if v["t"] == "layout" && v["agent"] == true),
    );
    Ok(())
}

/// #211: the user drags the line between two panes. Laura keeps that size when the agent opens
/// another pane, `laura layout` marks each pane the split sizes, and a double-click gives the size
/// back to Laura. A drag that would make a pane too small changes nothing.
#[test]
fn a_dragged_split_keeps_its_size() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (_a, a) = file("a.rs", &five_lines())?;
    let (_b, b) = file("b.rs", &five_lines())?;
    let (_c, c) = file("c.rs", &five_lines())?;
    rig.drive(&["open", &a]);
    rig.drive(&["open", &b, "--split", "1", "--dir", "h"]);
    let before = layout_when(&mut rig, &mut ws, "pane 2", |v| v["focus"] == 2);
    let cols = before["cols"].as_u64().unwrap_or(0);
    assert_eq!(
        before["splits"].as_array().map(Vec::len),
        Some(1),
        "{before}"
    );
    let split = &before["splits"][0];
    assert_eq!(split["dir"], "horizontal", "{split}");
    assert_eq!(
        (&split["first"], &split["second"]),
        (&json!([1]), &json!([2]))
    );
    assert_eq!(split["pinned"], false, "{split}");
    let range = |s: &Value| {
        (
            s["min"].as_u64().unwrap_or(0),
            s["max"].as_u64().unwrap_or(0),
        )
    };
    let (min, max) = range(split);
    assert!(1 < min && min < 50 && 50 < max && max < 99, "{split}");

    let acted = rig.act(
        &mut ws,
        json!({"act": "resize", "a": 1, "b": 2, "ratio": 70}),
    );
    assert_eq!(acted["ok"], true, "{acted}");
    let pinned = layout_when(&mut rig, &mut ws, "pinned", |v| {
        v["splits"][0]["pinned"] == true
    });
    assert_eq!(cells(&pinned, 1)[2], cols * 70 / 100, "{pinned}");

    // The agent's next pane leaves the user's size alone.
    rig.drive(&["open", &c, "--split", "2", "--dir", "h"]);
    let three = layout_when(&mut rig, &mut ws, "pane 3", |v| v["focus"] == 3);
    assert_eq!(cells(&three, 1), cells(&pinned, 1), "{three}");
    let report: Value = serde_json::from_str(&rig.drive(&["layout"]))?;
    for id in 1..=3 {
        assert_eq!(pane_of(&report, id)["pinned"], true, "{report}");
    }
    assert!(pane_of(&report, 0).get("pinned").is_none(), "{report}");

    let acted = rig.act(&mut ws, json!({"act": "unpin", "a": 1, "b": 2}));
    assert_eq!(acted["ok"], true, "{acted}");
    let back = layout_when(&mut rig, &mut ws, "unpinned", |v| {
        v["splits"][0]["pinned"] == false
    });
    assert_eq!(cells(&back, 1), cells(&before, 1), "{back}");
    let report: Value = serde_json::from_str(&rig.drive(&["layout"]))?;
    assert!(pane_of(&report, 1).get("pinned").is_none(), "{report}");

    let (min, _) = range(&back["splits"][0]);
    let acted = rig.act(
        &mut ws,
        json!({"act": "resize", "a": 1, "b": 2, "ratio": min - 1}),
    );
    assert_eq!(acted["ok"], false, "{acted}");
    assert_eq!(acted["text"], NO_ROOM_TO_RESIZE, "{acted}");
    let report: Value = serde_json::from_str(&rig.drive(&["layout"]))?;
    assert_eq!(
        pane_of(&report, 1)["rect"]["width"],
        cells(&back, 1)[2],
        "{report}"
    );
    let acted = rig.act(
        &mut ws,
        json!({"act": "resize", "a": 1, "b": 2, "ratio": min}),
    );
    assert_eq!(acted["ok"], true, "{acted}");
    // A pane closed while the user dragged: the line is gone.
    let acted = rig.act(
        &mut ws,
        json!({"act": "resize", "a": 1, "b": 9, "ratio": 50}),
    );
    assert_eq!(acted["ok"], false, "{acted}");
    assert_eq!(acted["text"], NO_SPLIT, "{acted}");
    Ok(())
}

/// #211: the user sizes the docked shell, puts the shell back in the drawer and docks it again:
/// Laura keeps the user's size for the shell's line.
#[test]
fn docking_again_keeps_the_shells_size() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (_dir, path) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &path]);
    let layout = layout_when(&mut rig, &mut ws, "pane 1", |v| v["focus"] == 1);
    let cols = layout["cols"].as_u64().unwrap_or(0);
    assert_eq!(rig.act(&mut ws, json!({"act": "dock"}))["ok"], true);
    let acted = rig.act(
        &mut ws,
        json!({"act": "resize", "a": 0, "b": 1, "ratio": 25}),
    );
    assert_eq!(acted["ok"], true, "{acted}");
    let sized = layout_when(&mut rig, &mut ws, "pinned", |v| {
        v["splits"][0]["pinned"] == true
    });
    assert_eq!(cells(&sized, 0)[2], cols * 25 / 100, "{sized}");
    rig.act(&mut ws, json!({"act": "drawer"}));
    layout_when(&mut rig, &mut ws, "drawer", |v| {
        v["panes"][0]["drawer"] == true
    });
    assert_eq!(rig.act(&mut ws, json!({"act": "dock"}))["ok"], true);
    let again = layout_when(&mut rig, &mut ws, "docked again", |v| {
        v["panes"][0]["drawer"] == false
    });
    assert_eq!(cells(&again, 0), cells(&sized, 0), "{again}");
    assert_eq!(again["splits"][0]["pinned"], true, "{again}");
    Ok(())
}

/// #211: the user's size for the shell's line no longer leaves room for the panes beside the shell:
/// docking again gives the shell Laura's size.
#[test]
fn docking_again_drops_a_size_that_no_longer_fits() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    send(&mut ws, json!({"view": {"cols": 80, "rows": 24}}));
    rig.until(
        &mut ws,
        "resized layout",
        |f| matches!(f, Frame::Json(v) if v["t"] == "layout" && v["cols"] == 80),
    );
    let (_a, a) = file("a.rs", &five_lines())?;
    let (_b, b) = file("b.rs", &five_lines())?;
    rig.drive(&["open", &a]);
    layout_when(&mut rig, &mut ws, "pane 1", |v| v["focus"] == 1);
    assert_eq!(rig.act(&mut ws, json!({"act": "dock"}))["ok"], true);
    // Pane 1 gets 4 of the 80 columns.
    let acted = rig.act(
        &mut ws,
        json!({"act": "resize", "a": 0, "b": 1, "ratio": 95}),
    );
    assert_eq!(acted["ok"], true, "{acted}");
    rig.act(&mut ws, json!({"act": "drawer"}));
    layout_when(&mut rig, &mut ws, "drawer", |v| {
        v["panes"][0]["drawer"] == true
    });
    rig.drive(&["open", &b, "--split", "1", "--dir", "h"]);
    layout_when(&mut rig, &mut ws, "pane 2", |v| v["focus"] == 2);
    let acted = rig.act(&mut ws, json!({"act": "dock"}));
    assert_eq!(acted["ok"], true, "{acted}");
    let docked = layout_when(&mut rig, &mut ws, "docked", |v| {
        v["panes"][0]["drawer"] == false
    });
    assert_eq!(cells(&docked, 0)[2], 80 * 40 / 100, "{docked}");
    assert_eq!(docked["splits"][0]["pinned"], false, "{docked}");
    Ok(())
}

/// #211: the help names the line between panes in both front-ends, and its keystrokes in the web
/// app, where the keyboard reaches the line.
#[test]
fn the_help_names_the_line_between_panes() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let strings = rig.until(&mut ws, "strings", |f| f.is("strings")).json();
    let workspace = strings["help"]
        .as_array()
        .and_then(|gs| gs.iter().find(|g| g[0] == "Workspace"))
        .expect("a Workspace group");
    let line = |keys: &[(&str, &str)]| {
        keys.iter()
            .any(|&(k, d)| k == "drag" && d.starts_with("On the line between panes"))
    };
    let web: Vec<(&str, &str)> = workspace[1]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|k| Some((k[0].as_str()?, k[1].as_str()?)))
        .collect();
    assert!(line(&web), "{workspace}");
    assert!(web.iter().any(|&(k, _)| k == "← → ↑ ↓ Home"), "{workspace}");
    let tui = laura::view::help(false);
    assert!(line(&tui[0].1), "{:?}", tui[0]);
    assert!(
        !tui[0].1.iter().any(|&(k, _)| k == "← → ↑ ↓ Home"),
        "{:?}",
        tui[0]
    );
    Ok(())
}

/// #216: the hint line of a focused shell, and of a focused editor view, lists keystrokes only:
/// each pair has a keystroke.
#[test]
fn a_focused_panes_hint_lists_keystrokes_only() -> Result<()> {
    let mut rig = Rig::new()?;
    rig.tab.editor = Ok(fake_nvim());
    let mut ws = rig.connect();
    let only_keystrokes = |l: &Value| {
        let hint = l["hints"]["pane"].as_array().cloned().unwrap_or_default();
        assert!(!hint.is_empty(), "{l}");
        assert!(hint.iter().all(|p| p[0] != ""), "{hint:?}");
    };
    only_keystrokes(&layout_when(&mut rig, &mut ws, "the shell", |l| {
        l["focus"] == 0
    }));
    let (_dir, path) = file("a.rs", &five_lines())?;
    assert_eq!(rig.drive(&["open", "--edit", &path]), "1");
    rig.act(&mut ws, json!({"act": "focus", "pane": 1}));
    let editor = layout_when(&mut rig, &mut ws, "the editor view", |l| {
        l["focus"] == 1 && pairs(&l["hints"]["pane"]).contains("Ctrl+L file view")
    });
    only_keystrokes(&editor);
    Ok(())
}

/// #289: over the start canvas, a say (#293) or `Ctrl+`` minimizes the drawer to the shell button
/// while the shell keeps the focus. A keystroke for the shell, `Ctrl+``, `Ctrl+.`, or the agent's first pane opens it,
/// and the start canvas comes back with the drawer open.
#[test]
fn the_drawer_minimizes_over_the_start_canvas() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    layout_when(&mut rig, &mut ws, "the canvas", |l| !l["canvas"].is_null());
    rig.drive(&["say", "hi"]);
    let min = layout_when(&mut rig, &mut ws, "minimized by the say", |l| {
        l["said"] == true && l["drawer_open"] == false
    });
    assert_eq!(min["focus"], 0, "{min}");
    assert!(
        pairs(&min["hints"]["pane"]).contains("Ctrl+` show the drawer"),
        "{min}"
    );
    assert!(
        !pairs(&min["hints"]["pane"]).contains("drawer height"),
        "{min}"
    );
    assert!(!pairs(&min["hints"]["pane"]).contains("Ctrl+."), "{min}");

    // `Ctrl+.` opens the minimized drawer as `Ctrl+`` does.
    rig.act(&mut ws, json!({"act": "flip_drawer"}));
    layout_when(&mut rig, &mut ws, "flipped open", |l| {
        l["drawer_open"] == true
    });
    rig.act(&mut ws, json!({"act": "toggle_drawer"}));
    layout_when(&mut rig, &mut ws, "minimized to type", |l| {
        l["drawer_open"] == false
    });

    type_in(&mut ws, 0, b"x")?;
    let open = layout_when(&mut rig, &mut ws, "typed", |l| l["drawer_open"] == true);
    assert_eq!(open["said"], false, "{open}");

    rig.act(&mut ws, json!({"act": "toggle_drawer"}));
    layout_when(&mut rig, &mut ws, "minimized again", |l| {
        l["drawer_open"] == false
    });
    rig.act(&mut ws, json!({"act": "toggle_drawer"}));
    layout_when(&mut rig, &mut ws, "opened", |l| l["drawer_open"] == true);

    // Under the lock the shell keeps the keystrokes, so the drawer minimizes and a keystroke opens it.
    rig.act(&mut ws, json!({"act": "lock"}));
    layout_when(&mut rig, &mut ws, "locked", |l| {
        l["modes"].to_string().contains("locked")
    });
    rig.act(&mut ws, json!({"act": "toggle_drawer"}));
    layout_when(&mut rig, &mut ws, "minimized under the lock", |l| {
        l["drawer_open"] == false
    });
    type_in(&mut ws, 0, b"x")?;
    layout_when(&mut rig, &mut ws, "typed under the lock", |l| {
        l["drawer_open"] == true
    });
    rig.act(&mut ws, json!({"act": "lock"}));

    // The agent's first pane replaces the start canvas: the drawer opens over the pane.
    rig.act(&mut ws, json!({"act": "toggle_drawer"}));
    layout_when(&mut rig, &mut ws, "minimized before the pane", |l| {
        l["drawer_open"] == false
    });
    let (_dir, a) = file("a.rs", &five_lines())?;
    assert_eq!(rig.drive(&["open", &a, "--no-focus"]), "1");
    let pane = layout_when(&mut rig, &mut ws, "the pane", |l| l["canvas"].is_null());
    assert_eq!(pane["focus"], 0, "{pane}");
    assert_eq!(pane["drawer_open"], true, "{pane}");

    // The start canvas comes back with the drawer open, also after a say minimized it.
    rig.drive(&["say", "done"]);
    layout_when(&mut rig, &mut ws, "minimized beside the pane", |l| {
        l["drawer_open"] == false
    });
    rig.drive(&["close", "1"]);
    let back = layout_when(&mut rig, &mut ws, "the canvas again", |l| {
        !l["canvas"].is_null()
    });
    assert_eq!(back["drawer_open"], true, "{back}");

    // `close --all` too.
    assert_eq!(rig.drive(&["open", &a, "--no-focus"]), "2");
    layout_when(&mut rig, &mut ws, "the pane again", |l| {
        l["canvas"].is_null()
    });
    rig.drive(&["say", "done again"]);
    layout_when(&mut rig, &mut ws, "minimized before close --all", |l| {
        l["drawer_open"] == false
    });
    rig.drive(&["close", "--all"]);
    let all = layout_when(&mut rig, &mut ws, "the canvas after close --all", |l| {
        !l["canvas"].is_null()
    });
    assert_eq!(all["drawer_open"], true, "{all}");
    Ok(())
}

/// #289: beside a pane, `Ctrl+`` from the shell gives the focus to the pane the user left, or the
/// first pane when that one closed; from the pane, back to the shell.
#[test]
fn toggle_drawer_moves_the_focus_beside_a_pane() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    layout_when(&mut rig, &mut ws, "layout", |_| true);
    let (_a, a) = file("a.rs", &five_lines())?;
    let (_b, b) = file("b.rs", &five_lines())?;
    rig.drive(&["open", &a, "--no-focus"]);
    rig.drive(&["open", &b, "--no-focus"]);
    rig.act(&mut ws, json!({"act": "toggle_drawer", "to": 2}));
    assert_eq!(rig.tab.focus, 2);
    rig.act(&mut ws, json!({"act": "toggle_drawer", "to": 2}));
    assert_eq!(rig.tab.focus, 0);
    rig.act(&mut ws, json!({"act": "toggle_drawer", "to": 99}));
    assert_eq!(rig.tab.focus, 1, "the first pane");
    Ok(())
}

/// The lock over an editor pane leaves the editor pane the keystrokes: the drawer stays closed.
#[test]
fn the_lock_over_an_editor_pane_leaves_the_drawer_closed() -> Result<()> {
    let mut rig = Rig::new()?;
    rig.tab.editor = Ok(fake_nvim());
    let mut ws = rig.connect();
    layout_when(&mut rig, &mut ws, "layout", |_| true);
    let (_dir, path) = file("a.rs", &five_lines())?;
    assert_eq!(rig.drive(&["open", "--edit", &path]), "1");
    rig.act(&mut ws, json!({"act": "focus", "pane": 1}));
    rig.act(&mut ws, json!({"act": "lock"}));
    let l = layout_when(&mut rig, &mut ws, "locked", |l| {
        l["modes"].to_string().contains("locked")
    });
    assert_eq!(l["focus"], 1, "{l}");
    assert_eq!(l["drawer_open"], false, "{l}");
    Ok(())
}
