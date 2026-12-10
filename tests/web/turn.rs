//! The agent's turn from the `laura` plugin's hooks (`laura hook`): Laura holds an inline review, a
//! thread and a reply while a permission prompt waits, keeps the user's text, and lets it through
//! after the prompt; the end of another tool doesn't end the prompt; the user's keystrokes in the
//! shell move the turn on; a new session and the
//! agent's exit forget the turn; a hook from another session changes nothing.

use laura::tab::held_notice;

use super::*;

/// `laura hook` with `event` from `session`; it prints nothing and exits 0.
#[track_caller]
fn hook(rig: &mut Rig, event: &str, session: &str) {
    let json = json!({"hook_event_name": event, "session_id": session, "cwd": "/"});
    let out = rig.hook(&json.to_string());
    assert!(out.status.success(), "laura hook {event} failed");
    assert!(out.stdout.is_empty(), "laura hook printed {:?}", out.stdout);
}

/// A workspace whose agent `claude` ran `ready --session <session>`, with a file pane (`1`) that
/// holds the user's comment on line 2.
fn commented(name: &str) -> Result<(Rig, Ws, String, tempfile::TempDir)> {
    let mut rig = Rig::new()?;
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
    hook(&mut rig, "PermissionRequest", &name);
    // The agent runs tools in parallel: these hooks may end another tool than the prompt's.
    hook(&mut rig, "PostToolUse", &name);
    hook(&mut rig, "ElicitationResult", &name);

    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["text"], held_notice("claude"), "{acted}");
    rig.idle(&mut ws, 5);
    assert!(
        !shell_has_review(&rig),
        "Laura pasted while the agent asked"
    );

    type_in(&mut ws, 0, b"\r")?;
    layout_when(&mut rig, &mut ws, "unknown", |l| l["turn"] == "unknown");
    hook(&mut rig, "PostToolUse", &name);
    layout_when(&mut rig, &mut ws, "working", |l| l["turn"] == "working");
    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("[laura review · pane #1 · ");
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
