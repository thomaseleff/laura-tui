//! The layout frame: the panes' rects, the shell at the left and its collapse, the start canvas,
//! the fit of a split, the splits the user drags, the icons, the hint line and the help.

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

/// The cells of the whole workspace in a `layout` frame, and of the open shell's left 40%.
fn whole_and_shell(layout: &Value) -> ([u64; 4], [u64; 4]) {
    let (cols, rows) = (
        layout["cols"].as_u64().unwrap_or(0),
        layout["rows"].as_u64().unwrap_or(0),
    );
    ([0, 0, cols, rows], [0, 0, cols * 40 / 100, rows])
}

/// #455: a new workspace shows the shell at the left of the start canvas, and the agent's first
/// pane takes the canvas's place beside the shell, which keeps the focus.
#[test]
fn the_shell_starts_at_the_left_and_the_first_pane_opens_beside_it() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let first = layout_when(&mut rig, &mut ws, "layout", |_| true);
    let (whole, shell) = whole_and_shell(&first);
    assert_eq!(cells(&first, 0), shell, "{first}");
    assert_eq!(pane_of(&first, 0)["collapsed"], false, "{first}");
    assert!(!first["canvas"].is_null(), "{first}");
    assert_eq!(
        first["hints"]["pane"][0],
        json!(["Ctrl+`", "collapse the shell"]),
        "{first}"
    );
    let (_dir, path) = file("a.rs", &five_lines())?;
    let dry: Value = serde_json::from_str(&rig.drive(&["open", &path, "--dry-run"]))?;
    assert_eq!(rig.drive(&["open", &path]), "1");
    let layout = layout_when(&mut rig, &mut ws, "pane 1", |v| !pane_of(v, 1).is_null());
    assert_eq!(layout["focus"], 0, "{layout}");
    assert_eq!(cells(&layout, 0), shell, "{layout}");
    assert_eq!(
        cells(&layout, 1),
        [shell[2], 0, whole[2] - shell[2], whole[3]],
        "{layout}"
    );
    let report: Value = serde_json::from_str(&rig.drive(&["layout"]))?;
    assert!(report["panes"][0].get("collapsed").is_none(), "{report}");
    assert_eq!(dry["panes"][1]["rect"], report["panes"][1]["rect"], "{dry}");
    Ok(())
}

/// #455: `toggle_shell` (`Ctrl+``, the collapse button) collapses the shell: the other panes fill
/// the workspace, the focus goes to the first pane, and `laura layout` reports the shell as
/// collapsed over the whole area. The shell keeps the size that the web app sent. A second
/// `toggle_shell` opens the shell at the left with the focus.
#[test]
fn toggle_shell_collapses_and_opens_the_shell() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    send(&mut ws, json!({"shell": {"cols": 50, "rows": 20}}));
    let (_dir, path) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &path]);
    let open = layout_when(&mut rig, &mut ws, "pane 1", |v| {
        !pane_of(v, 1).is_null() && v["shell"] == json!({"cols": 50, "rows": 20})
    });
    let (whole, shell) = whole_and_shell(&open);
    assert_eq!(rig.act(&mut ws, json!({"act": "toggle_shell"}))["ok"], true);
    let collapsed = layout_when(&mut rig, &mut ws, "collapsed", |v| {
        pane_of(v, 0)["collapsed"] == true
    });
    assert_eq!(collapsed["focus"], 1, "{collapsed}");
    assert_eq!(cells(&collapsed, 1), whole, "{collapsed}");
    assert_eq!(cells(&collapsed, 0), whole, "{collapsed}");
    assert_eq!(collapsed["shell"], open["shell"], "{collapsed}");
    let report: Value = serde_json::from_str(&rig.drive(&["layout"]))?;
    assert_eq!(report["panes"][0]["collapsed"], true, "{report}");
    assert!(report["panes"][1].get("collapsed").is_none(), "{report}");
    let (cols, rows) = (whole[2], whole[3]);
    assert_eq!(
        report["panes"][0]["rect"],
        json!({"x": 0, "y": 0, "width": cols, "height": rows}),
        "{report}"
    );
    assert_eq!(report["panes"][0]["visible_rows"], 20, "{report}");
    assert_eq!(rig.act(&mut ws, json!({"act": "toggle_shell"}))["ok"], true);
    let again = layout_when(&mut rig, &mut ws, "open", |v| {
        pane_of(v, 0)["collapsed"] == false
    });
    assert_eq!(again["focus"], 0, "{again}");
    assert_eq!(cells(&again, 0), shell, "{again}");
    Ok(())
}

/// #455: beside a collapsed shell the start canvas fills the workspace, and the shell keeps the
/// focus. Only the user opens the shell: a say and the lock leave it collapsed, and a keystroke
/// for the shell opens it.
#[test]
fn the_canvas_fills_the_workspace_beside_a_collapsed_shell() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    layout_when(&mut rig, &mut ws, "the canvas", |l| !l["canvas"].is_null());
    rig.act(&mut ws, json!({"act": "toggle_shell"}));
    let collapsed = layout_when(&mut rig, &mut ws, "collapsed", |v| {
        pane_of(v, 0)["collapsed"] == true
    });
    assert_eq!(collapsed["focus"], 0, "{collapsed}");
    assert!(!collapsed["canvas"].is_null(), "{collapsed}");
    assert!(
        pairs(&collapsed["hints"]["pane"]).contains("Ctrl+` open the shell"),
        "{collapsed}"
    );
    rig.drive(&["say", "hi"]);
    rig.act(&mut ws, json!({"act": "lock"}));
    let locked = layout_when(&mut rig, &mut ws, "locked", |l| {
        l["said"] == true && l["modes"].to_string().contains("locked")
    });
    assert_eq!(pane_of(&locked, 0)["collapsed"], true, "{locked}");
    type_in(&mut ws, 0, b"x")?;
    layout_when(&mut rig, &mut ws, "typed", |v| {
        pane_of(v, 0)["collapsed"] == false
    });
    Ok(())
}

/// #455: while the shell is collapsed, a close focuses the first other pane, and the user's close
/// of the last pane leaves the shell collapsed with the focus on it, until the user's next
/// keystroke opens it.
#[test]
fn a_close_of_the_last_pane_keeps_the_shell_collapsed() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (_a, a) = file("a.rs", &five_lines())?;
    let (_b, b) = file("b.rs", &five_lines())?;
    rig.drive(&["open", &a]);
    rig.drive(&["open", &b]);
    layout_when(&mut rig, &mut ws, "pane 2", |v| !pane_of(v, 2).is_null());
    rig.act(&mut ws, json!({"act": "toggle_shell", "to": 2}));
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
    assert_eq!(pane_of(&alone, 0)["collapsed"], true, "{alone}");
    type_in(&mut ws, 0, b"x")?;
    layout_when(&mut rig, &mut ws, "typed", |v| {
        pane_of(v, 0)["collapsed"] == false
    });
    Ok(())
}

/// #455: with the shell collapsed, Laura tiles as if the shell weren't there: a second open
/// dwindles across the whole area, and a split of the shell splits the first other pane. The
/// agent's `focus 0`, `open` and `close` leave the shell collapsed, and the agent's `open`
/// focuses the new pane, since the user doesn't see the shell.
#[test]
fn a_collapsed_shell_tiles_without_the_shell() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (_a, a) = file("a.rs", &five_lines())?;
    let (_b, b) = file("b.rs", &five_lines())?;
    rig.drive(&["open", &a]);
    layout_when(&mut rig, &mut ws, "pane 1", |v| !pane_of(v, 1).is_null());
    rig.act(&mut ws, json!({"act": "toggle_shell"}));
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
    rig.drive(&["focus", "0"]);
    rig.drive(&["open", &a, "--dir", "h"]);
    let three = layout_when(&mut rig, &mut ws, "pane 3", |v| !pane_of(v, 3).is_null());
    assert_eq!(
        cells(&three, 1)[2] + cells(&three, 3)[2],
        cols / 2,
        "{three}"
    );
    assert_eq!(cells(&three, 2), cells(&two, 2), "{three}");
    rig.drive(&["open", &b, "--split", "0", "--dir", "v"]);
    let four = layout_when(&mut rig, &mut ws, "pane 4", |v| v["focus"] == 4);
    assert_eq!(cells(&four, 1)[3] + cells(&four, 4)[3], rows, "{four}");
    rig.drive(&["close", "4"]);
    let report: Value = serde_json::from_str(&rig.drive(&["layout"]))?;
    assert_eq!(report["panes"][0]["collapsed"], true, "{report}");
    Ok(())
}

/// #455: in a narrow window, the agent's panes still open beside the shell, and `laura layout`
/// reports the narrow panes as clipped.
#[test]
fn three_panes_in_a_narrow_window_open_beside_the_shell() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    send(&mut ws, json!({"view": {"cols": 60, "rows": 24}}));
    layout_when(&mut rig, &mut ws, "resized", |v| v["cols"] == 60);
    let (_a, a) = file("a.rs", &"a long line of code\n".repeat(40))?;
    for id in ["1", "2", "3"] {
        assert_eq!(rig.drive(&["open", &a]), id);
    }
    let report: Value = serde_json::from_str(&rig.drive(&["layout"]))?;
    let shell = &report["panes"][0]["rect"];
    assert_eq!(shell["x"], 0, "{report}");
    assert_eq!(shell["width"], 60 * 40 / 100, "{report}");
    for id in 1..=3 {
        let p = pane_of(&report, id);
        assert!(
            p["rect"]["x"].as_u64() >= shell["width"].as_u64(),
            "{report}"
        );
        assert_eq!(p["clipped"], true, "{report}");
    }
    Ok(())
}

/// #455: an open without `--split` splits another pane, or returns the error, and never splits
/// the open shell.
#[test]
fn a_bare_open_with_no_room_keeps_the_shells_width() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    send(&mut ws, json!({"view": {"cols": 60, "rows": 24}}));
    layout_when(&mut rig, &mut ws, "resized", |v| v["cols"] == 60);
    let (_a, a) = file("a.rs", &"a long line of code\n".repeat(40))?;
    let shell = |rig: &mut Rig| -> Result<Value> {
        assert_eq!(rig.tab.focus, 0, "the open shell keeps the focus");
        let report: Value = serde_json::from_str(&rig.drive(&["layout"]))?;
        Ok(report["panes"][0]["rect"].clone())
    };
    let docked = json!({"x": 0, "y": 0, "width": 24, "height": 24});
    rig.drive(&["open", &a]);
    for flags in [["--dir", "v"], ["--side", "first"]] {
        rig.drive(&["open", &a, flags[0], flags[1]]);
        assert_eq!(shell(&mut rig)?, docked, "after {flags:?}");
    }
    let mut stderr = String::new();
    for _ in 0..20 {
        let out = rig.run(&["open", &a]);
        if !out.status.success() {
            stderr = String::from_utf8_lossy(&out.stderr).into_owned();
            break;
        }
        assert_eq!(shell(&mut rig)?, docked);
    }
    assert!(
        stderr.contains("split would shrink a pane below"),
        "{stderr}"
    );
    Ok(())
}

/// #455: a submit focuses the shell, where the agent answers, and leaves a collapsed shell
/// collapsed until the user's next keystroke.
#[test]
fn a_submit_keeps_the_shell_collapsed() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (_dir, path) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &path]);
    rig.drive(&["ready"]);
    rig.act(&mut ws, json!({"act": "toggle_shell"}));
    rig.act(
        &mut ws,
        json!({"act": "comment", "pane": 1, "line": 2, "text": "why"}),
    );
    let acted = rig.act(&mut ws, json!({"act": "submit", "pane": 1, "body": ""}));
    assert_eq!(acted["ok"], true, "{acted}");
    layout_when(&mut rig, &mut ws, "the collapsed shell", |v| {
        v["focus"] == 0 && pane_of(v, 0)["collapsed"] == true
    });
    Ok(())
}

/// #455: the agent's `open` leaves the focus in the open shell that has it, and focuses the new
/// pane from a pane or while the shell is collapsed. The user's open from the shell focuses it.
#[test]
fn laura_open_leaves_the_focus_in_the_open_shell() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (_dir, path) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &path]);
    let one = layout_when(&mut rig, &mut ws, "pane 1", |v| !pane_of(v, 1).is_null());
    assert_eq!(one["focus"], 0, "{one}");
    rig.act(&mut ws, json!({"act": "focus", "pane": 1}));
    rig.drive(&["open", &path]);
    layout_when(&mut rig, &mut ws, "pane 2", |v| v["focus"] == 2);
    rig.act(&mut ws, json!({"act": "focus", "pane": 0}));
    rig.act(&mut ws, json!({"act": "toggle_shell", "to": 2}));
    rig.drive(&["focus", "0"]);
    rig.drive(&["open", &path]);
    layout_when(&mut rig, &mut ws, "pane 3", |v| v["focus"] == 3);
    rig.act(&mut ws, json!({"act": "focus", "pane": 0}));
    rig.act(
        &mut ws,
        json!({"act": "open_path", "pane": 0, "path": path}),
    );
    let user = layout_when(&mut rig, &mut ws, "the user's open", |v| v["focus"] != 0);
    assert_eq!(pane_of(&user, 0)["collapsed"], false, "{user}");
    Ok(())
}

/// #112: a bare open fits a stacked pane to its file's rows plus the web app's three-row border.
/// The browser draws markdown blocks taller than their rows, so a markdown file gets half. The
/// shell is at the left, so the second pane stacks under the first.
#[test]
fn a_stacked_split_fits_a_plain_file_but_not_markdown_in_the_web_app() -> Result<()> {
    for (name, body, want) in [
        ("c.txt", five_lines(), 8),
        ("c.txt", String::new(), 4),
        ("c.md", "# Title\n\npara\n".to_string(), 20),
    ] {
        let mut rig = Rig::new()?;
        let (_a, a) = file("a.txt", "x\n")?;
        let (_c, path) = file(name, &body)?;
        rig.drive(&["open", &a]);
        rig.drive(&["open", &path]);
        let report: Value = serde_json::from_str(&rig.drive(&["layout"]))?;
        assert_eq!(report["panes"][2]["rect"]["height"], want, "{report}");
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
        .and_then(|gs| gs.iter().find(|g| g[0] == "In comment mode"))
        .expect("a comment mode group");
    let keys = group[1].as_array().expect("the group's keystrokes");
    assert!(keys.iter().any(|k| k[0] == "Esc"), "{group}");
    assert!(
        keys.iter()
            .any(|k| k[0] == "click" && k[1] == "Comment on a line or an element"),
        "{group}"
    );
    // A file pane's comment mode picks a line; a page's picks an element.
    let (_dir, path) = changed_file("a.txt", "one\n", "one\n")?;
    rig.drive(&["open", &path]);
    rig.drive(&["focus", "1"]);
    let layout = rig
        .until(
            &mut ws,
            "the file's layout",
            |f| matches!(f, Frame::Json(v) if v["t"] == "layout" && v["focus"] == 1),
        )
        .json();
    assert_eq!(
        pairs(&layout["hints"]["comment_mode"]),
        "Click a line to comment · Esc leave comment mode"
    );
    assert!(pairs(&layout["hints"]["pane"]).contains("↑ ↓ scroll"));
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

/// #405: the hint line names `Ctrl+Enter` by its send. Once a hook tells the agent's turn, the
/// comment box and the review body read `quiet submit`, and the Reply field `quiet send`. Without
/// the hooks, the comment box reads `submit now`, and the review body and the Reply field don't
/// name `Ctrl+Enter`, which does what `Enter` does.
#[test]
fn ctrl_enter_names_its_send_with_and_without_hooks() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let name = session("hints-stay");
    rig.drive(&["ready", "--session", &name, "--agent", "claude"]);
    let (_dir, path) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &path]);
    let note = json!({"act": "comment", "pane": 1, "line": 2, "text": "user note"});
    assert_eq!(rig.act(&mut ws, note)["ok"], true);
    // The mode's hint for the draft `begin` opens, and the Reply field's hint.
    let hints = |rig: &mut Rig, ws: &mut Ws, begin: &str, stay: bool| {
        rig.act(ws, json!({"act": begin, "pane": 1, "at": "cursor"}));
        let kind = if begin == "begin_review" {
            "review"
        } else {
            "comment"
        };
        let layout = layout_with(rig, ws, begin, |v| {
            v["draft"]["kind"] == kind && v["stay"] == stay
        });
        rig.act(ws, json!({"act": "cancel_draft"}));
        layout_with(rig, ws, "no draft", |v| v["draft"].is_null());
        (
            pairs(&layout["hints"]["mode"]),
            pairs(&layout["hints"]["reply"]),
        )
    };

    let (comment, reply) = hints(&mut rig, &mut ws, "begin_comment", false);
    assert!(comment.contains("Ctrl+Enter submit now"), "{comment}");
    assert!(!reply.contains("Ctrl+Enter"), "{reply}");
    let (review, _) = hints(&mut rig, &mut ws, "begin_review", false);
    assert!(!review.contains("Ctrl+Enter"), "{review}");

    let stop = json!({"hook_event_name": "Stop", "session_id": name});
    assert!(rig.hook(&stop.to_string()).status.success());
    let (comment, reply) = hints(&mut rig, &mut ws, "begin_comment", true);
    assert!(comment.contains("Ctrl+Enter quiet submit"), "{comment}");
    assert!(reply.contains("Ctrl+Enter quiet send"), "{reply}");
    let (review, _) = hints(&mut rig, &mut ws, "begin_review", true);
    assert!(review.contains("Ctrl+Enter quiet submit"), "{review}");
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
    // The panes fill the workspace beside the collapsed shell, so the one line is pane 1's and 2's.
    rig.act(&mut ws, json!({"act": "toggle_shell"}));
    rig.drive(&["open", &a]);
    rig.drive(&["open", &b, "--split", "1", "--dir", "h"]);
    let before = layout_when(&mut rig, &mut ws, "pane 2", |v| !pane_of(v, 2).is_null());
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
    let three = layout_when(&mut rig, &mut ws, "pane 3", |v| !pane_of(v, 3).is_null());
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

/// #211, #455: the user sizes the shell, collapses it and opens it again: Laura keeps the user's
/// size for the shell's line.
#[test]
fn opening_the_shell_again_keeps_its_size() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (_dir, path) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &path]);
    let layout = layout_when(&mut rig, &mut ws, "pane 1", |v| !pane_of(v, 1).is_null());
    let cols = layout["cols"].as_u64().unwrap_or(0);
    let acted = rig.act(
        &mut ws,
        json!({"act": "resize", "a": 0, "b": 1, "ratio": 25}),
    );
    assert_eq!(acted["ok"], true, "{acted}");
    let sized = layout_when(&mut rig, &mut ws, "pinned", |v| {
        v["splits"][0]["pinned"] == true
    });
    assert_eq!(cells(&sized, 0)[2], cols * 25 / 100, "{sized}");
    rig.act(&mut ws, json!({"act": "toggle_shell"}));
    layout_when(&mut rig, &mut ws, "collapsed", |v| {
        pane_of(v, 0)["collapsed"] == true
    });
    rig.act(&mut ws, json!({"act": "toggle_shell"}));
    let again = layout_when(&mut rig, &mut ws, "open again", |v| {
        pane_of(v, 0)["collapsed"] == false
    });
    assert_eq!(cells(&again, 0), cells(&sized, 0), "{again}");
    assert_eq!(again["splits"][0]["pinned"], true, "{again}");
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

/// #289, #455: from the shell, `toggle_shell` collapses the shell and gives the focus to the pane
/// the user left, or the first pane when that one closed; on a collapsed shell, it opens the shell
/// with the focus.
#[test]
fn toggle_shell_moves_the_focus_beside_a_pane() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    layout_when(&mut rig, &mut ws, "layout", |_| true);
    let (_a, a) = file("a.rs", &five_lines())?;
    let (_b, b) = file("b.rs", &five_lines())?;
    rig.drive(&["open", &a]);
    rig.drive(&["open", &b]);
    rig.act(&mut ws, json!({"act": "toggle_shell", "to": 2}));
    assert_eq!((rig.tab.focus, rig.tab.collapsed()), (2, true));
    rig.act(&mut ws, json!({"act": "toggle_shell", "to": 2}));
    assert_eq!((rig.tab.focus, rig.tab.collapsed()), (0, false));
    rig.act(&mut ws, json!({"act": "toggle_shell", "to": 99}));
    assert_eq!(rig.tab.focus, 1, "the first pane");
    Ok(())
}

/// The lock over an editor pane leaves the editor pane the keystrokes and the focus.
#[test]
fn the_lock_over_an_editor_pane_keeps_the_focus() -> Result<()> {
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
    Ok(())
}
