//! The agent's turn from the `laura` plugin's hooks (`laura hook`): Laura holds an inline review, a
//! thread and a reply while a permission prompt waits, keeps the user's text, and lets it through
//! after the prompt; the end of the asked tool call or question ends the prompt, and the end of
//! another doesn't; the user's keystrokes in the shell move the turn on; a new session and the
//! agent's exit forget the turn; a hook from another session changes nothing.

use laura::tab::held_notice;

use super::*;

/// `laura hook` with `event` from `session`; it prints nothing and exits 0.
#[track_caller]
fn hook(rig: &mut Rig, event: &str, session: &str) {
    hook_on(rig, event, session, json!({}));
}

/// `laura hook` with `event` from `session`, about the call in `fields` (`bash`, `question`).
#[track_caller]
fn hook_on(rig: &mut Rig, event: &str, session: &str, fields: Value) {
    let mut json = json!({"hook_event_name": event, "session_id": session, "cwd": "/"});
    json.as_object_mut()
        .expect("a JSON object")
        .extend(fields.as_object().expect("a JSON object").clone());
    let out = rig.hook(&json.to_string());
    assert!(out.status.success(), "laura hook {event} failed");
    assert!(out.stdout.is_empty(), "laura hook printed {:?}", out.stdout);
}

/// The fields of a hook about the agent's Bash call that runs `command`.
fn bash(command: &str) -> Value {
    json!({"tool_name": "Bash", "tool_input": {"command": command, "description": "Run it"}})
}

/// The fields of a hook about the question `id` from the MCP server `server`.
fn question(server: &str, id: &str) -> Value {
    json!({"mcp_server_name": server, "elicitation_id": id})
}

/// A workspace whose agent `claude` ran `ready --session <session>`, with a file pane (`1`) that
/// holds the user's comment on line 2.
fn commented(name: &str) -> Result<(Rig, Ws, String, tempfile::TempDir)> {
    commented_on(Rig::new()?, name)
}

/// `commented`, on `rig`.
fn commented_on(mut rig: Rig, name: &str) -> Result<(Rig, Ws, String, tempfile::TempDir)> {
    let mut ws = rig.connect();
    let name = session(name);
    rig.drive(&["ready", "--session", &name, "--agent", "claude"]);
    let (dir, path) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &path]);
    let note = json!({"act": "comment", "pane": 1, "line": 2, "text": "user note"});
    assert_eq!(rig.act(&mut ws, note)["ok"], true);
    Ok((rig, ws, name, dir))
}

/// `Shift+S` then `Enter` on pane 1: the `acted` reply.
fn submit(rig: &mut Rig, ws: &mut Ws) -> Value {
    rig.act(ws, json!({"act": "begin_review", "pane": 1}));
    rig.act(ws, json!({"act": "submit", "pane": 1, "body": "overall"}))
}

fn shell_has_review(rig: &Rig) -> bool {
    rig.tab
        .pty
        .with_screen(|s| s.contents())
        .contains("[laura review")
}

#[test]
fn a_permission_prompt_holds_the_inline_review() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-hold")?;
    // The review body is open, which holds the agent's commands: the hook still returns.
    rig.act(&mut ws, json!({"act": "begin_review", "pane": 1}));
    hook(&mut rig, "PermissionRequest", &name);

    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["text"], held_notice("claude"), "{acted}");
    rig.idle(&mut ws, 5);
    assert!(
        !shell_has_review(&rig),
        "Laura pasted while the agent asked"
    );
    assert_eq!(rig.tab.panels[&1].thread_count(), 1, "the thread stays");

    hook(&mut rig, "Stop", &name);
    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("[laura review · pane #1 · ");
    Ok(())
}

#[test]
fn a_tool_that_ends_during_a_prompt_keeps_the_hold() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-parallel")?;
    hook_on(&mut rig, "PermissionRequest", &name, bash("cargo test"));
    // The agent runs tools in parallel: these hooks end other calls than the prompt's.
    hook_on(&mut rig, "PostToolUse", &name, bash("ls"));
    hook_on(&mut rig, "ElicitationResult", &name, question("other", "1"));
    hook(&mut rig, "PostToolUse", &name);

    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["text"], held_notice("claude"), "{acted}");
    rig.idle(&mut ws, 5);
    assert!(
        !shell_has_review(&rig),
        "Laura pasted while the agent asked"
    );

    // The user said "Yes", and the asked call failed.
    hook_on(&mut rig, "PostToolUseFailure", &name, bash("cargo test"));
    layout_when(&mut rig, &mut ws, "working", |l| l["turn"] == "working");
    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("[laura review · pane #1 · ");
    Ok(())
}

#[test]
fn another_hook_that_allows_the_tool_ends_the_prompt() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-allowed")?;
    // Laura's hook runs even when another hook allows the tool, and no prompt shows.
    hook_on(&mut rig, "PermissionRequest", &name, bash("cargo test"));
    hook_on(&mut rig, "PostToolUse", &name, bash("cargo test"));
    layout_when(&mut rig, &mut ws, "working", |l| l["turn"] == "working");
    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("[laura review · pane #1 · ");
    Ok(())
}

#[test]
fn allow_all_with_shift_tab_ends_the_prompt() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-shift-tab")?;
    hook_on(&mut rig, "PermissionRequest", &name, bash("cargo test"));
    layout_when(&mut rig, &mut ws, "asking", |l| l["turn"] == "asking");
    // `Shift+Tab` picks "Yes, allow all edits during this session": the call's end ends the prompt.
    type_in(&mut ws, 0, b"\x1b[Z")?;
    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["text"], held_notice("claude"), "{acted}");

    hook_on(&mut rig, "PostToolUse", &name, bash("cargo test"));
    layout_when(&mut rig, &mut ws, "working", |l| l["turn"] == "working");
    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("[laura review · pane #1 · ");
    Ok(())
}

#[test]
fn the_answered_question_ends_the_prompt() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-question")?;
    hook_on(&mut rig, "Elicitation", &name, question("s", "1"));
    layout_when(&mut rig, &mut ws, "asking", |l| l["turn"] == "asking");
    hook_on(&mut rig, "ElicitationResult", &name, question("s", "1"));
    layout_when(&mut rig, &mut ws, "working", |l| l["turn"] == "working");
    Ok(())
}

#[test]
fn the_users_keystrokes_in_the_shell_move_the_turn_on() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-keys")?;
    hook(&mut rig, "PermissionRequest", &name);
    layout_when(&mut rig, &mut ws, "asking", |l| l["turn"] == "asking");
    // `Enter` or a digit answers the prompt: "Yes" brings a hook, "No" doesn't.
    type_in(&mut ws, 0, b"\r")?;
    layout_when(&mut rig, &mut ws, "unknown", |l| l["turn"] == "unknown");
    hook(&mut rig, "PostToolUse", &name);
    layout_when(&mut rig, &mut ws, "working", |l| l["turn"] == "working");

    hook(&mut rig, "PermissionRequest", &name);
    layout_when(&mut rig, &mut ws, "asking", |l| l["turn"] == "asking");
    // `Ctrl+C` may end the turn or only clear the input.
    type_in(&mut ws, 0, b"\x03")?;
    layout_when(&mut rig, &mut ws, "unknown", |l| l["turn"] == "unknown");
    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("[laura review · pane #1 · ");
    let note = json!({"act": "comment", "pane": 1, "line": 3, "text": "again"});
    assert_eq!(rig.act(&mut ws, note)["ok"], true);

    hook(&mut rig, "PermissionRequest", &name);
    layout_when(&mut rig, &mut ws, "asking", |l| l["turn"] == "asking");
    // `Esc` declines the prompt, and no hook comes after it.
    type_in(&mut ws, 0, b"\x1b")?;
    layout_when(&mut rig, &mut ws, "idle", |l| l["turn"] == "idle");
    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("[laura review · pane #1 · ");
    Ok(())
}

#[test]
fn a_new_session_or_the_agents_exit_forgets_the_turn() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-forget")?;
    hook(&mut rig, "UserPromptSubmit", &name);
    layout_when(&mut rig, &mut ws, "working", |l| l["turn"] == "working");
    let next = session("turn-forget-next");
    rig.drive(&["ready", "--session", &next, "--agent", "claude"]);
    layout_when(&mut rig, &mut ws, "unknown", |l| l["turn"] == "unknown");

    hook(&mut rig, "UserPromptSubmit", &next);
    layout_when(&mut rig, &mut ws, "working", |l| l["turn"] == "working");
    hook(&mut rig, "SessionEnd", &next);
    layout_when(&mut rig, &mut ws, "unknown", |l| l["turn"] == "unknown");
    Ok(())
}

#[test]
fn a_hook_from_another_session_changes_nothing() -> Result<()> {
    let (mut rig, mut ws, _name, _dir) = commented("turn-other")?;
    // Such as a `claude -p` that the agent runs in the shell.
    hook(&mut rig, "PermissionRequest", "other");
    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("[laura review · pane #1 · ");
    Ok(())
}

#[test]
fn a_permission_prompt_holds_a_thread_and_a_reply() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-thread")?;
    hook(&mut rig, "PermissionRequest", &name);

    rig.act(&mut ws, json!({"act": "set_cursor", "pane": 1, "line": 4}));
    rig.act(&mut ws, json!({"act": "begin_comment", "pane": 1}));
    let thread = json!({"act": "submit_thread", "pane": 1, "line": 4, "text": "now"});
    let acted = rig.act(&mut ws, thread);
    assert_eq!(acted["text"], held_notice("claude"), "{acted}");
    assert!(
        rig.tab.draft().is_some(),
        "the comment box keeps the comment"
    );
    assert_eq!(rig.tab.panels[&1].thread_count(), 1, "no thread on line 4");

    rig.act(&mut ws, json!({"act": "cancel_draft"}));
    let acted = rig.act(&mut ws, json!({"act": "reply", "text": "yes"}));
    assert_eq!(acted["text"], held_notice("claude"), "{acted}");
    assert!(events(&name, "reply").is_empty(), "Laura wrote no reply");
    rig.idle(&mut ws, 5);
    assert!(!shell_has_review(&rig));
    Ok(())
}

#[test]
fn ctrl_enter_stays_on_the_pane_once_a_hook_tells_the_turn() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented_on(Rig::cat("cat")?, "turn-stay")?;
    let stay = |a: Value| {
        let mut a = a;
        a["after"] = json!("stay");
        a
    };
    // No hook yet: Laura can't tell what the paste did, so `Ctrl+Enter` goes to the shell as `Enter`.
    layout_when(&mut rig, &mut ws, "no stay", |l| l["stay"] == false);
    let acted = rig.act(
        &mut ws,
        stay(json!({"act": "reply", "text": "echo unknown-reply"})),
    );
    assert_eq!(acted["ok"], true, "{acted}");
    assert_eq!(rig.tab.focus, 0, "the reply moved the focus to the shell");
    rig.shell_shows("unknown-reply");

    hook(&mut rig, "Stop", &name);
    rig.act(&mut ws, json!({"act": "focus", "pane": 1}));
    layout_when(&mut rig, &mut ws, "stay", |l| l["stay"] == true);
    rig.drive(&["say", "Go?"]);
    layout_when(&mut rig, &mut ws, "the say", |l| l["said"] == true);
    let acted = rig.act(
        &mut ws,
        stay(json!({"act": "reply", "text": "echo stay-reply"})),
    );
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("stay-reply");
    layout_when(
        &mut rig,
        &mut ws,
        "the pane's focus, the drawer closed, the say ended",
        |l| l["focus"] == 1 && l["drawer_open"] == false && l["said"] == false,
    );

    rig.act(&mut ws, json!({"act": "set_cursor", "pane": 1, "line": 4}));
    rig.act(&mut ws, json!({"act": "begin_comment", "pane": 1}));
    let thread = json!({"act": "submit_thread", "pane": 1, "line": 4, "text": "now"});
    let acted = rig.act(&mut ws, stay(thread));
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("[laura review · pane #1 · ");
    assert_eq!(rig.tab.focus, 1, "the thread kept the pane's focus");
    assert!(rig.tab.draft().is_none(), "the comment box closed");

    rig.act(&mut ws, json!({"act": "begin_review", "pane": 1}));
    let review = json!({"act": "submit", "pane": 1, "body": "overall stays"});
    let acted = rig.act(&mut ws, stay(review));
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("overall stays");
    assert!(rig.tab.draft().is_none(), "the review body closed");
    layout_when(
        &mut rig,
        &mut ws,
        "the pane's focus, the drawer closed",
        |l| l["focus"] == 1 && l["drawer_open"] == false,
    );
    Ok(())
}
