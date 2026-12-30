//! The History in the drawer: one row for each `laura` command of the agent's, each say and each
//! submitted inline review; a click that shows a command again; a drawer that keeps its view
//! through a say and a wait; a say that minimizes the drawer while the shell has the focus; and a
//! move into the shell under a say, which opens the drawer on the shell; and a reply to a say.

use super::*;

thread_local! {
    /// The History as the test's view holds it. A view's first `history` frame is from 0, which
    /// replaces what another test on the thread left.
    static ROWS: std::cell::RefCell<Vec<Value>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The next `history` frame on `ws` after which the History, `{"rows": [...]}`, matches `want`;
/// with the frame's `from` and the rows it `sent`.
fn history_when(rig: &mut Rig, ws: &mut Ws, what: &str, want: impl Fn(&Value) -> bool) -> Value {
    let v = rig
        .until(ws, what, |f| match f {
            Frame::Json(v) if v["t"] == "history" => want(&json!({ "rows": held(v) })),
            _ => false,
        })
        .json();
    json!({"rows": ROWS.with_borrow(Clone::clone), "from": v["from"], "sent": v["rows"]})
}

/// The History after `history` frame `v`: the rows before its `from`, then its rows.
fn held(v: &Value) -> Vec<Value> {
    ROWS.with_borrow_mut(|rows| {
        let from = v["from"].as_u64().unwrap_or_default() as usize;
        assert!(
            from <= rows.len(),
            "the test skipped a history frame: from {from}, {} rows held",
            rows.len()
        );
        rows.truncate(from);
        rows.extend(v["rows"].as_array().into_iter().flatten().cloned());
        rows.clone()
    })
}

/// The `wait` events in the test home's journal of `session`.
fn waits(session: &str) -> Vec<Value> {
    events(session, "wait")
}

/// Each row's kind, or its verb for a command.
fn verbs(h: &Value) -> Vec<String> {
    h["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            r["verb"]
                .as_str()
                .or(r["kind"].as_str())
                .unwrap_or("")
                .into()
        })
        .collect()
}

/// The number of rows in the History frame `h`.
fn count(h: &Value) -> usize {
    h["rows"].as_array().map_or(0, Vec::len)
}

/// Click History row `row`, as the last `history_when` held it; Laura's `acted` reply.
fn replay(rig: &mut Rig, ws: &mut Ws, row: usize) -> Value {
    let at = ROWS.with_borrow(|rows| rows[row]["at"].clone());
    rig.act(
        ws,
        json!({"act": "replay", "pane": 0, "row": row, "at": at}),
    )
}

/// One row for each command that the agent's `laura` journals, for each say and for each submitted
/// inline review. `layout`, `feedback` and a failed command add none. A new session starts an empty
/// History with its ready row.
#[test]
fn each_command_gets_a_row() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let name = session("history-rows");
    rig.drive(&["ready", "--session", &name]);
    let h = history_when(&mut rig, &mut ws, "the ready row", |c| {
        c["rows"][0]["kind"] == "ready"
    });
    assert_ne!(h["rows"][0]["replay"], true, "{h}");
    rig.drive(&["ready", "--session", &name, "--title", "Flat profile"]);
    let h = history_when(&mut rig, &mut ws, "the session label", |c| {
        c["rows"][0]["title"] == "Flat profile" && count(c) == 1
    });
    assert_eq!(h["from"], 0, "a new label sends the whole History: {h}");

    let (_a, a) = file("a.rs", &five_lines())?;
    let (_b, b) = file("b.rs", &five_lines())?;
    let (_c, c) = changed_file("c.txt", "keep\nold\n", "keep\nnew\n")?;
    rig.drive(&["open", &a, "--no-focus"]);
    rig.drive(&["open", &b, "--no-focus", "--highlight", "2", "3"]);
    let pane = rig.drive(&["open", &c, "--no-focus"]);
    rig.drive(&["diff", "--pane", pane.trim()]);
    rig.drive(&["diff", "--pane", pane.trim(), "--off"]);
    rig.drive(&["layout"]);
    rig.drive(&["feedback", "--positive", "fine"]);
    assert!(
        !rig.run(&["highlight", "2", "--pane", "99"])
            .status
            .success()
    );
    rig.drive(&["say", "Look at **this**"]);
    let h = history_when(&mut rig, &mut ws, "the say", |c| {
        c["rows"]
            .as_array()
            .and_then(|r| r.last())
            .is_some_and(|r| r["kind"] == "say")
    });
    let want = [
        "ready",
        "open",
        "open",
        "highlight",
        "open",
        "diff",
        "diff",
        "say",
    ];
    assert_eq!(verbs(&h), want, "{h}");
    let replay: Vec<bool> = (0..want.len())
        .map(|i| h["rows"][i]["replay"] == true)
        .collect();
    assert_eq!(
        replay,
        [false, true, true, true, true, true, false, false],
        "{h}"
    );
    assert_eq!(h["rows"][1]["target"], "a.rs", "{h}");
    assert_eq!(h["rows"][3]["target"], "b.rs:L2–3", "{h}");
    assert_eq!(h["rows"][5]["target"], "c.txt · on", "{h}");
    assert_eq!(h["rows"][6]["target"], "c.txt · off", "{h}");
    let html = h["rows"][7]["html"].as_str().unwrap_or_default();
    assert!(html.contains("<strong>this</strong>"), "{h}");
    assert!(
        rig.tab.drawer_shows_shell(),
        "a say keeps the drawer's view"
    );

    rig.act(
        &mut ws,
        json!({"act": "comment", "pane": 1, "line": 2, "text": "why"}),
    );
    let acted = rig.act(&mut ws, json!({"act": "submit", "pane": 1, "body": ""}));
    assert_eq!(acted["ok"], true, "{acted}");
    let h = history_when(&mut rig, &mut ws, "the review row", |c| count(c) == 9);
    assert_eq!(h["from"], 8, "a new row sends only the new row: {h}");
    assert_eq!(h["sent"].as_array().map(Vec::len), Some(1), "{h}");
    assert_eq!(h["rows"][8]["kind"], "review", "{h}");
    assert_eq!(h["rows"][8]["path"], "a.rs", "{h}");
    assert_eq!(h["rows"][8]["comments"], 1, "{h}");

    rig.drive(&["ready", "--session", &session("history-other")]);
    let h = history_when(&mut rig, &mut ws, "a new session", |c| {
        count(c) == 1 && c["rows"][0]["kind"] == "ready"
    });
    assert_eq!(h["from"], 0, "a new session sends the whole History: {h}");
    Ok(())
}

/// After `/clear`, Laura starts the new chat's session as `ready` does: a new journal and an
/// empty History at once, with the session label, which the new chat's own `ready` keeps.
#[test]
fn a_clear_starts_the_new_chats_history_and_journal() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let name = session("history-clear");
    rig.drive(&["ready", "--session", &name, "--title", "Clear label"]);
    let (_a, a) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &a, "--no-focus"]);
    history_when(&mut rig, &mut ws, "a.rs's row", |c| count(c) == 2);

    let next = session("history-clear-next");
    let start = json!({"hook_event_name": "SessionStart", "session_id": next, "source": "clear"});
    let out = rig.hook(&start.to_string());
    assert!(out.status.success(), "laura hook SessionStart failed");
    let h = history_when(&mut rig, &mut ws, "the new History", |c| count(c) == 1);
    assert_eq!(verbs(&h), ["ready"], "{h}");
    assert_eq!(
        h["rows"][0]["title"], "Clear label",
        "the ready row keeps the label: {h}"
    );
    let readies = events(&next, "ready");
    assert!(
        readies.iter().any(|e| e["title"] == "Clear label"),
        "the new journal's ready keeps the label: {readies:?}"
    );
    rig.drive(&["say", "A new chat"]);
    assert!(
        !events(&next, "say").is_empty(),
        "the say is in the new chat's journal"
    );
    assert!(
        events(&name, "say").is_empty(),
        "the say is not in the old chat's journal"
    );

    let ready: Value = serde_json::from_str(&rig.drive(&["ready", "--session", &next]))?;
    let journal = ready["journal"].as_str().unwrap_or_default();
    assert!(journal.contains(&next), "the new chat's journal: {ready}");
    // A re-`ready` adds no row, so a second say shows whether the History kept its rows.
    rig.drive(&["say", "Still the new chat"]);
    let h = history_when(&mut rig, &mut ws, "the second say", |c| count(c) == 3);
    assert_eq!(verbs(&h), ["ready", "say", "say"], "{h}");
    Ok(())
}

/// The first `ready` goes first and keeps the rows of the commands that the agent ran before it:
/// they belong to the same work.
#[test]
fn the_first_ready_keeps_the_rows_before_it() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (_a, a) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &a, "--no-focus"]);
    history_when(&mut rig, &mut ws, "a.rs's row", |c| count(c) == 1);
    rig.drive(&["ready", "--session", &session("history-first")]);
    let h = history_when(&mut rig, &mut ws, "the ready row", |c| count(c) == 2);
    assert_eq!(verbs(&h), ["ready", "open"], "{h}");
    Ok(())
}

/// An open row whose pane closed opens the file again, as the user's act: Laura journals the open
/// and adds no row. A file that is gone shows `GONE`.
#[test]
fn an_open_row_opens_its_file_again() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let name = session("history-open");
    rig.drive(&["ready", "--session", &name]);
    let (dir, a) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &a, "--no-focus"]);
    rig.drive(&["close", "1"]);
    history_when(&mut rig, &mut ws, "the close row", |c| count(c) == 3);
    let acted = replay(&mut rig, &mut ws, 1);
    assert_eq!(acted["ok"], true, "{acted}");
    layout_when(&mut rig, &mut ws, "a.rs again, focused", |l| {
        l["focus"] == 2
            && l["panes"]
                .as_array()
                .is_some_and(|ps| ps.iter().any(|p| p["id"] == 2))
    });
    assert_eq!(events(&name, "open").len(), 2);
    rig.drive(&["say", "again"]);
    let h = history_when(&mut rig, &mut ws, "the say", |c| {
        c["rows"]
            .as_array()
            .and_then(|r| r.last())
            .is_some_and(|r| r["kind"] == "say")
    });
    assert_eq!(count(&h), 4, "the replay added a row: {h}");

    rig.act(&mut ws, json!({"act": "close", "pane": 2}));
    drop(dir);
    let acted = replay(&mut rig, &mut ws, 1);
    assert_eq!(
        acted["text"],
        laura::tab::GONE.replace("{path}", &a),
        "{acted}"
    );
    assert!(rig.tab.panels.is_empty(), "the replay opened a pane");
    Ok(())
}

/// A click on a row that a new session replaced does nothing: the row's time names the row the
/// user saw.
#[test]
fn a_replay_of_a_replaced_row_does_nothing() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    rig.drive(&["ready", "--session", &session("history-old")]);
    let (_a, a) = file("a.rs", &five_lines())?;
    let (_b, b) = file("b.rs", &five_lines())?;
    rig.drive(&["open", &a, "--no-focus"]);
    history_when(&mut rig, &mut ws, "a.rs's row", |c| count(c) == 2);
    let old = ROWS.with_borrow(|rows| rows[1]["at"].clone());
    rig.drive(&["ready", "--session", &session("history-new")]);
    rig.drive(&["open", &b, "--no-focus"]);
    history_when(&mut rig, &mut ws, "b.rs's row", |c| {
        count(c) == 2 && c["rows"][1]["target"] == "b.rs"
    });
    let acted = rig.act(
        &mut ws,
        json!({"act": "replay", "pane": 0, "row": 1, "at": old}),
    );
    assert_eq!(acted["ok"], true, "{acted}");
    assert_eq!(rig.tab.focus, 0, "the old row focused a pane");
    assert_eq!(replay(&mut rig, &mut ws, 1)["ok"], true);
    assert_eq!(rig.tab.focus, 2, "b.rs's row focuses b.rs");
    Ok(())
}

/// A highlight row finds its pane by its file, never by its pane id: after `open --panel`, the row
/// shows `NOT_OPEN` and leaves the pane as it is. On a frozen pane, the row shows `FROZEN`.
#[test]
fn a_highlight_row_finds_its_pane_by_file() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    rig.drive(&["ready", "--session", &session("history-highlight")]);
    let (_a, a) = file("a.rs", &five_lines())?;
    let (_b, b) = file("b.rs", &five_lines())?;
    rig.drive(&["open", &a, "--no-focus", "--highlight", "2", "3"]);
    rig.drive(&["open", &b, "--panel", "1", "--no-focus"]);
    history_when(&mut rig, &mut ws, "the replace", |c| count(c) == 4);
    let before = rig.tab.panels[&1].highlight_lines();
    let acted = replay(&mut rig, &mut ws, 2);
    assert_eq!(
        acted["text"],
        laura::tab::NOT_OPEN.replace("{name}", "a.rs"),
        "{acted}"
    );
    assert!(rig.tab.panels[&1].path.ends_with("b.rs"));
    assert_eq!(rig.tab.panels[&1].highlight_lines(), before);

    assert_eq!(replay(&mut rig, &mut ws, 1)["ok"], true);
    layout_when(&mut rig, &mut ws, "a.rs in pane 2", |l| l["focus"] == 2);
    rig.act(&mut ws, json!({"act": "focus", "pane": 0}));
    let acted = replay(&mut rig, &mut ws, 2);
    assert_eq!(acted["ok"], true, "{acted}");
    assert_eq!(rig.tab.panels[&2].highlight_lines(), Some([2, 3]));
    assert_eq!(rig.tab.focus, 2, "the replay focuses the pane");

    rig.act(
        &mut ws,
        json!({"act": "comment", "pane": 2, "line": 1, "text": "x"}),
    );
    std::fs::write(&a, "changed on disk\n")?;
    layout_when(&mut rig, &mut ws, "frozen", |l| {
        l["panes"]
            .as_array()
            .is_some_and(|ps| ps.iter().any(|p| p["id"] == 2 && p["frozen"] == true))
    });
    let acted = replay(&mut rig, &mut ws, 2);
    assert_eq!(
        acted["text"],
        laura::tab::FROZEN.replace("{n}", "2"),
        "{acted}"
    );
    Ok(())
}

/// #407: a highlight row whose lines are blank lines now shows `NOTHING_SHOWN`, and the pane keeps
/// its highlight.
#[test]
fn a_highlight_row_that_shows_nothing_now_shows_a_notice() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    rig.drive(&["ready", "--session", &session("history-nothing")]);
    let (_dir, path) = file("doc.md", "one\n\ntwo\nmore\n\nend\n")?;
    rig.drive(&["open", &path, "--no-focus", "--highlight", "3", "4"]);
    rig.drive(&["highlight", "3", "--pane", "1"]);
    history_when(&mut rig, &mut ws, "the highlights", |c| count(c) == 4);
    std::fs::write(&path, "one\n\n\n\nend, now on line five\n")?;
    rig.until(
        &mut ws,
        "the reload",
        |f| matches!(f, Frame::Json(v) if v["id"] == 1 && v["reloaded"] == true),
    );
    rig.drive(&["highlight", "5", "--pane", "1"]);
    history_when(&mut rig, &mut ws, "the last highlight", |c| count(c) == 5);
    for (row, lines) in [(2, "lines 3–4"), (3, "line 3")] {
        let acted = replay(&mut rig, &mut ws, row);
        assert_eq!(
            acted["text"],
            laura::tab::NOTHING_SHOWN
                .replace("{n}", "1")
                .replace("{lines}", lines),
            "{acted}"
        );
        assert_eq!(rig.tab.panels[&1].highlight_lines(), Some([5, 5]));
    }
    Ok(())
}

/// A highlight row of lines whose file an editor pane shows now shows `IN_EDITOR`.
#[test]
fn a_highlight_row_in_an_editor_pane_shows_a_notice() -> Result<()> {
    let mut rig = Rig::new()?;
    rig.tab.editor = Ok(fake_nvim());
    let mut ws = rig.connect();
    let (_a, a) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &a, "--no-focus", "--highlight", "2", "3"]);
    rig.drive(&["open", &a, "--panel", "1", "--edit"]);
    history_when(&mut rig, &mut ws, "the edit row", |c| count(c) == 3);
    assert!(rig.tab.editors.contains_key(&1), "pane 1 is an editor pane");
    let acted = replay(&mut rig, &mut ws, 1);
    assert_eq!(
        acted["text"],
        laura::tab::IN_EDITOR.replace("{n}", "1"),
        "{acted}"
    );
    Ok(())
}

/// `laura tail`'s open row shows nothing again: Laura deletes the tail's file with its pane.
#[test]
fn a_tail_open_row_shows_nothing_again() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    assert!(rig.run(&["tail", "--title", "t"]).status.success());
    let h = history_when(&mut rig, &mut ws, "the tail's open row", |c| {
        verbs(c).contains(&"open".to_string())
    });
    let open = h["rows"]
        .as_array()
        .and_then(|rs| rs.iter().find(|r| r["verb"] == "open"))
        .cloned()
        .unwrap_or_default();
    assert_eq!(open["replay"], false, "{h}");
    Ok(())
}

/// The row of verb `verb`, or `Value::Null` when no row has it.
fn row(h: &Value, verb: &str) -> Value {
    h["rows"]
        .as_array()
        .and_then(|rs| rs.iter().find(|r| r["verb"] == verb))
        .cloned()
        .unwrap_or_default()
}

/// #277: a `laura tail`'s rows name the tail by its `--title`, not by its spool's file name.
#[test]
fn a_tail_open_row_shows_the_tail_title() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    assert!(rig.run(&["tail", "--title", "build"]).status.success());
    let h = history_when(&mut rig, &mut ws, "the tail's open row", |c| {
        verbs(c).contains(&"open".to_string())
    });
    let open = row(&h, "open");
    assert_eq!(open["target"], "build", "{h}");
    assert_eq!(open["replay"], false, "{h}");
    Ok(())
}

/// #277: a title's outer `-` is not part of the stem, so the row and the pane read one title.
#[test]
fn a_title_with_an_outer_dash_reads_one_title() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    assert!(rig.run(&["tail", "--title", "build--"]).status.success());
    let h = history_when(&mut rig, &mut ws, "the tail's open row", |c| {
        verbs(c).contains(&"open".to_string())
    });
    assert_eq!(row(&h, "open")["target"], "build", "{h}");
    let pane = rig.tab.panels.values().next().expect("a tail pane");
    assert_eq!(
        pane.tail_title.as_deref(),
        Some("build"),
        "the pane reads the row"
    );
    let name = Path::new(&pane.path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    assert!(
        name.starts_with("build-") && !name.starts_with("build--"),
        "{name}"
    );
    Ok(())
}

/// A title whose only characters the rule turns into `-` and a space names no tail, so it reads the
/// default rather than a blank pane and a file that starts with a space.
#[test]
fn a_title_of_only_dashes_and_spaces_reads_the_default() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    assert!(rig.run(&["tail", "--title", "! !"]).status.success());
    let h = history_when(&mut rig, &mut ws, "the tail's open row", |c| {
        verbs(c).contains(&"open".to_string())
    });
    assert_eq!(row(&h, "open")["target"], "tail", "{h}");
    let pane = rig.tab.panels.values().next().expect("a tail pane");
    assert_eq!(
        pane.tail_title.as_deref(),
        Some("tail"),
        "the pane reads the row"
    );
    Ok(())
}

/// A tail with no `--title` reads its default stem, `tail`, as its row's name.
#[test]
fn a_tail_row_without_a_title_shows_tail() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    assert!(rig.run(&["tail"]).status.success());
    let h = history_when(&mut rig, &mut ws, "the tail's open row", |c| {
        verbs(c).contains(&"open".to_string())
    });
    assert_eq!(row(&h, "open")["target"], "tail", "{h}");
    Ok(())
}

/// A spool's name is a rule Laura reads back only where Laura owns the spool: a file of the same
/// name elsewhere keeps its own name.
#[test]
fn a_file_named_like_a_spool_keeps_its_name() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (_dir, path) = file("build-4127.txt", "hello\n")?;
    rig.drive(&["open", &path]);
    let h = history_when(&mut rig, &mut ws, "the file's open row", |c| {
        verbs(c).contains(&"open".to_string())
    });
    assert_eq!(row(&h, "open")["target"], "build-4127.txt", "{h}");
    Ok(())
}

/// #277: a `comment` row and a `review` row on a tail pane read the tail's title, as its `open`
/// row does. The tail holds a line, or a comment's `line 1` is past the file's end.
#[test]
fn a_review_row_on_a_tail_pane_shows_the_tail_title() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    rig.drive(&["ready"]);
    let out = rig.run_with_stdin(&["tail", "--title", "build"], "hello\n");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The tail's pane reads its spool on its own clock.
    rig.until(&mut ws, "the tail's line", |f| match f {
        Frame::Json(v) if v["t"] == "pane" && v["id"] == 1 => {
            v["html"].as_str().is_some_and(|h| h.contains("hello"))
        }
        _ => false,
    });
    // A new view reads the History from 0, so the rows this test holds are all of them.
    let mut ws = rig.connect();
    rig.drive(&["comment", "1", "watching", "--pane", "1"]);
    assert_eq!(
        rig.act(&mut ws, json!({"act": "begin_review", "pane": 1}))["ok"],
        true
    );
    assert_eq!(
        rig.act(&mut ws, json!({"act": "submit", "pane": 1, "body": ""}))["ok"],
        true
    );
    let h = history_when(
        &mut rig,
        &mut ws,
        "the tail's comment and review rows",
        |c| {
            verbs(c).contains(&"comment".to_string())
                && c["rows"]
                    .as_array()
                    .is_some_and(|rs| rs.iter().any(|r| r["kind"] == "review"))
        },
    );
    assert_eq!(row(&h, "comment")["target"], "build:L1", "{h}");
    let review = h["rows"]
        .as_array()
        .and_then(|rs| rs.iter().find(|r| r["kind"] == "review"))
        .cloned()
        .unwrap_or_default();
    assert_eq!(review["path"], "build", "{h}");
    Ok(())
}

/// A diff row that turned the diff view on turns it on again; the row that turned it off shows nothing again.
#[test]
fn a_diff_row_turns_the_diff_view_on_again() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (_c, c) = changed_file("c.txt", "keep\nold\n", "keep\nnew\n")?;
    rig.drive(&["open", &c, "--no-focus"]);
    rig.drive(&["diff", "--pane", "1"]);
    rig.drive(&["diff", "--pane", "1", "--off"]);
    history_when(&mut rig, &mut ws, "the diff rows", |c| count(c) == 3);
    assert_eq!(replay(&mut rig, &mut ws, 2)["ok"], true);
    assert!(
        !rig.tab.panels[&1].diff_view,
        "the off row turned the diff view on"
    );
    assert_eq!(replay(&mut rig, &mut ws, 1)["ok"], true);
    assert!(rig.tab.panels[&1].diff_view);
    Ok(())
}

/// A comment row moves the cursor to the comment's line and adds no thread.
#[test]
fn a_comment_row_moves_the_cursor() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    rig.drive(&["ready", "--session", &session("history-comment")]);
    let (_a, a) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &a, "--no-focus"]);
    rig.drive(&["comment", "4", "look", "--pane", "1"]);
    history_when(&mut rig, &mut ws, "the comment row", |c| count(c) == 3);
    rig.act(&mut ws, json!({"act": "set_cursor", "pane": 1, "line": 1}));
    assert_eq!(replay(&mut rig, &mut ws, 2)["ok"], true);
    assert_eq!(rig.tab.panels[&1].cursor_line(), 4);
    assert_eq!(rig.tab.panels[&1].thread_count(), 1);
    assert_eq!(rig.tab.focus, 1);
    Ok(())
}

/// A wait keeps the drawer's view, leaves a drawer that a say minimized minimized (#293), adds no
/// row, and journals whether a say came since the user last sent a message.
#[cfg(unix)]
#[test]
fn a_wait_keeps_the_drawer_view() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    layout_when(&mut rig, &mut ws, "layout", |_| true);
    let name = session("history-bell");
    rig.drive(&["ready", "--session", &name]);
    history_when(&mut rig, &mut ws, "the ready", |c| c["rows"][0].is_object());
    rig.act(&mut ws, json!({"act": "flip_drawer"}));
    layout_when(&mut rig, &mut ws, "the History", |l| {
        l["drawer_view"] == "history"
    });
    rig.drive(&["say", "hi"]);
    history_when(&mut rig, &mut ws, "the say", |c| {
        c["rows"][1]["kind"] == "say"
    });
    // The user's keystrokes come after the say, so the bell comes with no say since.
    type_in(&mut ws, 0, b"printf '\\007'\r")?;
    let l = layout_when(&mut rig, &mut ws, "the unsaid wait", |l| {
        l["unsaid"] == true
    });
    assert_eq!(l["drawer_view"], "history", "{l}");
    assert_eq!(waits(&name)[0]["said"], false, "{:?}", waits(&name));

    // The shell rings once the test makes `go`, after the agent's say.
    let dir = tempfile::tempdir()?;
    let go = dir.path().join("go");
    let cmd = format!(
        "while [ ! -f {} ]; do sleep 0.05; done; printf '\\007'\r",
        go.display()
    );
    type_in(&mut ws, 0, cmd.as_bytes())?;
    layout_when(&mut rig, &mut ws, "the wait ended", |l| {
        l["waiting"] == false
    });
    rig.drive(&["say", "Run the tests?"]);
    history_when(&mut rig, &mut ws, "the second say", |c| {
        c["rows"][2]["kind"] == "say"
    });
    std::fs::write(&go, "")?;
    let l = layout_when(&mut rig, &mut ws, "the said wait", |l| l["waiting"] == true);
    assert_eq!(l["drawer_view"], "history", "{l}");
    assert_eq!(l["drawer_open"], false, "{l}");
    assert_eq!(waits(&name).len(), 2, "{:?}", waits(&name));
    assert_eq!(waits(&name)[1]["said"], true, "{:?}", waits(&name));
    let later = rig.idle(&mut ws, 5);
    assert!(
        !later.into_iter().any(|f| f.is("history")),
        "a wait added a row"
    );
    Ok(())
}

/// The layout frame's `said` holds from a say until the user sends a message, and the next say
/// sets it again: the shell button shows the say only while `said` holds. A keystroke opens the
/// drawer and keeps the say (#383).
#[test]
fn said_holds_until_the_user_sends_a_message() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let l = layout_when(&mut rig, &mut ws, "layout", |_| true);
    assert_eq!(l["said"], false, "{l}");
    rig.drive(&["say", "hi"]);
    layout_when(&mut rig, &mut ws, "said", |l| {
        l["said"] == true && l["drawer_open"] == false
    });
    type_in(&mut ws, 0, b"x")?;
    let typed = layout_when(&mut rig, &mut ws, "typed", |l| l["drawer_open"] == true);
    assert_eq!(typed["said"], true, "{typed}");
    // `Alt+Enter` is the agent CLI's new line, not a send. The minimize after it brings a layout
    // frame that Laura builds after the write.
    type_in(&mut ws, 0, b"\x1b\r")?;
    rig.act(&mut ws, json!({"act": "toggle_drawer"}));
    let newline = layout_when(&mut rig, &mut ws, "new line", |l| l["drawer_open"] == false);
    assert_eq!(newline["said"], true, "{newline}");
    type_in(&mut ws, 0, b"\r")?;
    layout_when(&mut rig, &mut ws, "sent", |l| l["said"] == false);
    rig.drive(&["say", "again"]);
    layout_when(&mut rig, &mut ws, "said again", |l| l["said"] == true);
    Ok(())
}

/// A paste into the shell opens the drawer and keeps the say: the agent CLI sends nothing until the
/// user presses `Enter` (#383).
#[test]
fn a_paste_keeps_the_say() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    layout_when(&mut rig, &mut ws, "layout", |_| true);
    rig.drive(&["say", "hi"]);
    layout_when(&mut rig, &mut ws, "said", |l| {
        l["said"] == true && l["drawer_open"] == false
    });
    let acted = rig.act(
        &mut ws,
        json!({"act": "paste", "pane": 0, "text": "a reply"}),
    );
    assert_eq!(acted["ok"], true, "{acted}");
    let pasted = layout_when(&mut rig, &mut ws, "pasted", |l| l["drawer_open"] == true);
    assert_eq!(pasted["said"], true, "{pasted}");
    Ok(())
}

/// #293: a say minimizes the drawer while the shell has the focus, on the shell or the History, so
/// the shell button shows the say, and a keystroke opens the drawer. A say with a pane focused, or
/// the shell docked, minimizes nothing.
#[test]
fn a_say_minimizes_the_drawer_while_the_shell_has_the_focus() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    layout_when(&mut rig, &mut ws, "layout", |_| true);
    let (_a, a) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &a, "--no-focus"]);
    layout_when(&mut rig, &mut ws, "the pane", |l| {
        l["canvas"].is_null() && l["drawer_open"] == true
    });
    rig.drive(&["say", "Run the tests?"]);
    let min = layout_when(&mut rig, &mut ws, "minimized", |l| {
        l["said"] == true && l["drawer_open"] == false
    });
    assert_eq!(min["focus"], 0, "{min}");
    assert!(!pairs(&min["hints"]["pane"]).contains("Ctrl+."), "{min}");

    type_in(&mut ws, 0, b"\r")?;
    layout_when(&mut rig, &mut ws, "sent", |l| {
        l["drawer_open"] == true && l["said"] == false
    });

    // With a pane focused, a say leaves the drawer to open on the move back into the shell.
    rig.act(&mut ws, json!({"act": "focus", "pane": 1}));
    rig.drive(&["say", "Look at a.rs"]);
    layout_when(&mut rig, &mut ws, "said beside the pane", |l| {
        l["said"] == true && l["focus"] == 1
    });
    rig.act(&mut ws, json!({"act": "focus", "pane": 0}));
    let back = layout_when(&mut rig, &mut ws, "back in the shell", |l| {
        l["focus"] == 0 && l["drawer_open"] == true
    });
    assert_eq!(back["drawer_view"], "shell", "{back}");

    rig.act(&mut ws, json!({"act": "flip_drawer"}));
    rig.drive(&["say", "On the History"]);
    layout_when(&mut rig, &mut ws, "minimized on the History", |l| {
        l["drawer_view"] == "history" && l["drawer_open"] == false
    });

    type_in(&mut ws, 0, b"x")?;
    layout_when(&mut rig, &mut ws, "typed again", |l| {
        l["drawer_open"] == true
    });
    rig.act(&mut ws, json!({"act": "dock"}));
    rig.drive(&["say", "Docked"]);
    layout_when(&mut rig, &mut ws, "said docked", |l| l["said"] == true);
    rig.act(&mut ws, json!({"act": "drawer"}));
    layout_when(&mut rig, &mut ws, "undocked open", |l| {
        l["drawer_open"] == true
    });
    Ok(())
}

/// While the shell button shows a say, a move into the shell from a pane opens the drawer on the
/// shell, where the user answers: by `focus` and by `flip_drawer`. With no say, the drawer keeps
/// the History.
#[test]
fn a_move_into_the_shell_opens_the_drawer_on_the_shell_while_a_say_shows() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    layout_when(&mut rig, &mut ws, "layout", |_| true);
    let (_a, a) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &a, "--no-focus"]);
    let to_history = |rig: &mut Rig, ws: &mut Ws| {
        rig.act(ws, json!({"act": "flip_drawer"}));
        assert!(!rig.tab.drawer_shows_shell(), "the History");
    };
    to_history(&mut rig, &mut ws);
    rig.drive(&["say", "Run the tests?"]);
    layout_when(&mut rig, &mut ws, "said", |l| l["said"] == true);
    rig.act(&mut ws, json!({"act": "focus", "pane": 1}));
    assert!(
        !rig.tab.drawer_shows_shell(),
        "a move into a pane keeps the view"
    );
    rig.act(&mut ws, json!({"act": "focus", "pane": 0}));
    assert!(rig.tab.drawer_shows_shell(), "focus 0 under a say");

    to_history(&mut rig, &mut ws);
    rig.act(&mut ws, json!({"act": "focus", "pane": 1}));
    rig.act(&mut ws, json!({"act": "flip_drawer"}));
    assert_eq!(rig.tab.focus, 0);
    assert!(
        rig.tab.drawer_shows_shell(),
        "Ctrl+. from a pane under a say"
    );

    to_history(&mut rig, &mut ws);
    type_in(&mut ws, 0, b"\r")?;
    layout_when(&mut rig, &mut ws, "answered", |l| l["said"] == false);
    rig.act(&mut ws, json!({"act": "focus", "pane": 1}));
    rig.act(&mut ws, json!({"act": "focus", "pane": 0}));
    assert!(
        !rig.tab.drawer_shows_shell(),
        "no say: the drawer keeps the History"
    );

    // A docked shell has no drawer: the pane keeps the view the user left it on.
    rig.act(&mut ws, json!({"act": "dock"}));
    assert!(!rig.tab.drawer_shows_shell(), "the docked History");
    rig.drive(&["say", "Ship it?"]);
    layout_when(&mut rig, &mut ws, "said again", |l| l["said"] == true);
    rig.act(&mut ws, json!({"act": "focus", "pane": 1}));
    rig.act(&mut ws, json!({"act": "focus", "pane": 0}));
    assert!(
        !rig.tab.drawer_shows_shell(),
        "a docked shell keeps the History under a say"
    );
    Ok(())
}

/// #325: `Ctrl+``, the shell button, `Ctrl+.` and `Enter` in the Reply field from a pane show the
/// docked shell, not the History, while the shell button shows a say, so the user can answer. Without
/// a say, the pane keeps its view.
#[test]
fn the_shell_button_shows_the_docked_shell_while_a_say_shows() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    layout_when(&mut rig, &mut ws, "layout", |_| true);
    rig.drive(&["ready", "--session", &session("history-docked-say")]);
    let (_a, a) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &a, "--no-focus"]);
    rig.act(&mut ws, json!({"act": "dock"}));
    rig.act(&mut ws, json!({"act": "focus", "pane": 0}));
    let to_history = |rig: &mut Rig, ws: &mut Ws| {
        rig.act(ws, json!({"act": "flip_drawer"}));
        assert!(!rig.tab.drawer_shows_shell(), "the docked History");
        rig.act(ws, json!({"act": "focus", "pane": 1}));
    };
    to_history(&mut rig, &mut ws);
    rig.drive(&["say", "Run the tests?"]);
    layout_when(&mut rig, &mut ws, "said", |l| l["said"] == true);
    rig.act(&mut ws, json!({"act": "toggle_drawer"}));
    assert_eq!(rig.tab.focus, 0);
    assert!(rig.tab.drawer_shows_shell(), "the shell button under a say");

    to_history(&mut rig, &mut ws);
    rig.act(&mut ws, json!({"act": "flip_drawer"}));
    assert_eq!(rig.tab.focus, 0);
    assert!(rig.tab.drawer_shows_shell(), "Ctrl+. under a say");

    to_history(&mut rig, &mut ws);
    let at = say(&mut rig, &mut ws, "Ship it?");
    let acted = rig.act(&mut ws, json!({"act": "reply", "text": "yes", "at": at}));
    assert_eq!(acted["ok"], true, "{acted}");
    assert_eq!(rig.tab.focus, 0);
    assert!(rig.tab.drawer_shows_shell(), "Enter in the Reply field");

    // The reply answered the say.
    to_history(&mut rig, &mut ws);
    rig.act(&mut ws, json!({"act": "toggle_drawer"}));
    assert_eq!(rig.tab.focus, 0);
    assert!(
        !rig.tab.drawer_shows_shell(),
        "no say: the docked shell keeps the History"
    );
    Ok(())
}

/// Says `body` and waits until the view has the say's row and the layout shows the say: the row's
/// `at`, which the web app sends with a reply.
fn say(rig: &mut Rig, ws: &mut Ws, body: &str) -> u64 {
    rig.drive(&["say", body]);
    let (at, said) = (std::cell::Cell::new(None), std::cell::Cell::new(false));
    rig.until(ws, "the say's row and the layout under it", |f| {
        if let Frame::Json(v) = f {
            match v["t"].as_str() {
                Some("history") => {
                    let mut rows = v["rows"].as_array().into_iter().flatten();
                    if let Some(r) = rows.rfind(|r| r["kind"] == "say") {
                        at.set(r["at"].as_u64());
                    }
                }
                Some("layout") if v["said"] == true => said.set(true),
                _ => {}
            }
        }
        at.get().is_some() && said.get()
    });
    at.get().expect("the wait ends on the say's row")
}

/// The shell's screen after a reply `text` to the say `body`, in a new ready workspace; `at` gives
/// the say's `at`, or another time.
fn reply_to(body: &str, text: &str, at: impl Fn(u64) -> u64) -> Result<String> {
    let mut rig = Rig::cat("cat")?;
    let mut ws = rig.connect();
    rig.drive(&["ready", "--session", &session("history-reply-quote")]);
    let said = say(&mut rig, &mut ws, body);
    let acted = rig.act(
        &mut ws,
        json!({"act": "reply", "text": text, "at": at(said)}),
    );
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows(text);
    Ok(rig.tab.pty.with_screen(|s| s.contents()))
}

/// #328: the reply's block comes first, so a reply that starts with `/` or `!` is text for the
/// agent, not a command at its prompt.
#[test]
fn a_reply_that_starts_with_a_slash_starts_with_the_block() -> Result<()> {
    let screen = reply_to("Run the tests?", "/help", |at| at)?;
    let block = screen.find("[laura reply · re: \"Run the tests?\"]");
    assert!(
        block.is_some_and(|b| Some(b) < screen.find("/help")),
        "{screen}"
    );
    Ok(())
}

/// #328: the block quotes the say's first line of text, as plain text, in at most 60 characters.
#[test]
fn a_reply_quotes_its_say_in_short() -> Result<()> {
    let screen = reply_to(
        "**Done.** See [the CLI](docs/cli.md#commands)",
        "answer ok",
        |at| at,
    )?;
    assert!(screen.contains("re: \"Done. See the CLI\"]"), "{screen}");
    let screen = reply_to(
        "```sh\ncargo test\n```\nShall I run it?",
        "answer yes",
        |at| at,
    )?;
    assert!(screen.contains("re: \"Shall I run it?\"]"), "{screen}");
    // A cut in a word ends at the word before it, and `…` marks what Laura drops.
    let screen = reply_to(
        &format!("{}décembres et la suite", "mot ".repeat(13)),
        "answer a",
        |at| at,
    )?;
    let quote = format!("re: \"{}…\"]", "mot ".repeat(13).trim_end());
    assert!(screen.contains(&quote), "{screen}");
    // A line with no space is cut at 60 characters, not inside a character's bytes.
    let screen = reply_to(&"é".repeat(70), "answer b", |at| at)?;
    assert!(
        screen.contains(&format!("re: \"{}…\"]", "é".repeat(60))),
        "{screen}"
    );
    // A soft break joins the paragraph's lines, as the rendered say does.
    let screen = reply_to("Done, the tests\npass.", "answer d", |at| at)?;
    assert!(
        screen.contains("re: \"Done, the tests pass.\"]"),
        "{screen}"
    );
    // A nested list starts a line of its own.
    let screen = reply_to("- Done:\n  - tests pass", "answer e", |at| at)?;
    assert!(screen.contains("re: \"Done:…\"]"), "{screen}");
    // A say with no text, only code, names no say.
    let screen = reply_to("```sh\ncargo test\n```", "answer f", |at| at)?;
    assert!(screen.contains("[laura reply]"), "{screen}");
    assert!(!screen.contains("re: "), "{screen}");
    // With no say at `at`, as after a `ready` that cleared the History, the block names none.
    let screen = reply_to("Run the tests?", "answer c", |at| at + 1)?;
    assert!(screen.contains("[laura reply]"), "{screen}");
    assert!(!screen.contains("re: "), "{screen}");
    Ok(())
}

/// The Reply field under a say: Laura writes the reply into the shell, journals it, adds a `reply`
/// row, and opens the drawer on the shell, where the agent answers. An empty reply writes nothing.
#[test]
fn a_reply_to_a_say_goes_into_the_shell() -> Result<()> {
    let mut rig = Rig::cat("cat")?;
    let mut ws = rig.connect();
    let name = session("history-reply");
    rig.drive(&["ready", "--session", &name]);
    let (_a, a) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &a]);
    // The drawer on the History, the focus on the pane.
    rig.act(&mut ws, json!({"act": "flip_drawer"}));
    rig.act(&mut ws, json!({"act": "flip_drawer"}));
    rig.act(&mut ws, json!({"act": "focus", "pane": 1}));
    assert!(!rig.tab.drawer_shows_shell());
    let at = say(&mut rig, &mut ws, "Run the tests?");
    assert_eq!(rig.tab.focus, 1);

    let acted = rig.act(&mut ws, json!({"act": "reply", "text": " "}));
    assert_eq!(acted["ok"], true, "{acted}");
    assert_eq!(rig.tab.focus, 1, "an empty reply does nothing");
    assert!(events(&name, "reply").is_empty());

    let acted = rig.act(
        &mut ws,
        json!({"act": "reply", "text": "yes, run them", "at": at}),
    );
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("[laura reply · re: \"Run the tests?\"]");
    rig.shell_shows("yes, run them");
    // A new view gets the whole History and the layout, in either order.
    let mut ws = rig.connect();
    let (row, layout) = (std::cell::RefCell::new(None), std::cell::RefCell::new(None));
    rig.until(&mut ws, "the reply's row and a layout", |f| {
        if let Frame::Json(v) = f {
            match v["t"].as_str() {
                Some("history") => {
                    let last = v["rows"].as_array().and_then(|r| r.last()).cloned();
                    *row.borrow_mut() = last.filter(|r| r["kind"] == "reply");
                }
                Some("layout") => *layout.borrow_mut() = Some(v.clone()),
                _ => {}
            }
        }
        row.borrow().is_some() && layout.borrow().is_some()
    });
    let row = row.take().unwrap_or_default();
    assert_eq!(row["body"], "yes, run them", "{row}");
    let l = layout.take().unwrap_or_default();
    assert_eq!(l["focus"], 0, "{l}");
    assert_eq!(l["drawer_open"], true, "{l}");
    assert_eq!(l["drawer_view"], "shell", "{l}");
    assert_eq!(l["said"], false, "{l}");
    let replies = events(&name, "reply");
    assert_eq!(replies.len(), 1, "{replies:?}");
    assert_eq!(replies[0]["body"], "yes, run them");
    Ok(())
}

/// A reply before `laura ready` writes nothing, and its notice names the reply.
#[test]
fn a_reply_before_ready_names_the_reply() -> Result<()> {
    let mut rig = Rig::cat("cat")?;
    let mut ws = rig.connect();
    rig.drive(&["say", "Run the tests?"]);
    layout_when(&mut rig, &mut ws, "said", |l| l["said"] == true);
    let acted = rig.act(&mut ws, json!({"act": "reply", "text": "too early"}));
    assert_eq!(acted["ok"], false, "{acted}");
    assert_eq!(acted["text"], laura::tab::REPLY_NEEDS_READY, "{acted}");
    // A reply after `laura ready` reaches the shell, and the early one is not before it.
    rig.drive(&["ready", "--session", &session("history-reply-early")]);
    let acted = rig.act(&mut ws, json!({"act": "reply", "text": "in time"}));
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("in time");
    assert!(
        !rig.tab
            .pty
            .with_screen(|s| s.contents())
            .contains("too early")
    );
    Ok(())
}
