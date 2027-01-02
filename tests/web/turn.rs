//! The agent's turn from the `laura` plugin's hooks (`laura hook`): Laura holds an inline review and
//! a thread while a permission prompt waits, keeps the user's text, and lets it through after the
//! prompt; the end of the asked tool call or question ends the prompt, and the end of another
//! doesn't; the user's keystrokes in the shell move the turn on; a new session and the agent's exit
//! forget the turn; a hook from another session changes nothing; a context clear starts the new
//! chat's session, but not after the agent's chat exits; the bubble follows the turn, and the tool
//! at work names itself; and a turn that ends with no response waits for the user.
use laura::tab::held_notice;

use super::*;

/// The `SessionStart` hook of the chat `session`, which Claude Code starts on `source`.
#[track_caller]
fn session_start(rig: &mut Rig, session: &str, source: &str) -> String {
    hook_out(rig, "SessionStart", session, json!({"source": source}))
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
    // The user works in the pane, so a later move into the shell sends a frame.
    rig.act(&mut ws, json!({"act": "focus", "pane": 1}));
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
    // `Esc` declines the prompt and ends the turn, and no hook comes after it.
    type_in(&mut ws, 0, b"\x1b")?;
    layout_when(&mut rig, &mut ws, "ended", |l| l["turn"] == "ended");
    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("[laura review · pane #1 · ");
    Ok(())
}

/// #404: the layout frame's `status`, which each list of workspaces shows, follows the turn; a
/// prompt waits until the user answers it, not when the user moves to the shell; a bell waits too.
#[test]
fn the_status_follows_the_wait_and_the_turn() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-status")?;
    layout_when(&mut rig, &mut ws, "idle", |l| l["status"] == "idle");
    hook(&mut rig, "UserPromptSubmit", &name);
    layout_when(&mut rig, &mut ws, "working", |l| l["status"] == "working");
    hook(&mut rig, "PermissionRequest", &name);
    layout_when(&mut rig, &mut ws, "waiting", |l| l["status"] == "waiting");
    rig.act(&mut ws, json!({"act": "focus", "pane": 0}));
    let l = layout_when(&mut rig, &mut ws, "the shell's focus", |l| l["focus"] == 0);
    assert_eq!(
        l["status"], "waiting",
        "a move to the shell ended the wait: {l}"
    );
    // `Enter` answers the prompt; Laura can't tell the turn until the next hook.
    type_in(&mut ws, 0, b"\r")?;
    layout_when(&mut rig, &mut ws, "answered", |l| l["status"] == "idle");
    hook(&mut rig, "UserPromptSubmit", &name);
    layout_when(&mut rig, &mut ws, "working", |l| l["status"] == "working");
    // A turn that ends with no response waits for the user's next prompt.
    hook(&mut rig, "Interrupt", &name);
    layout_when(&mut rig, &mut ws, "ended", |l| l["status"] == "waiting");
    hook(&mut rig, "UserPromptSubmit", &name);
    layout_when(&mut rig, &mut ws, "working", |l| l["status"] == "working");
    hook(&mut rig, "Stop", &name);
    layout_when(&mut rig, &mut ws, "idle", |l| l["status"] == "idle");
    #[cfg(unix)]
    {
        rig.act(&mut ws, json!({"act": "focus", "pane": 1}));
        rig.tab.pty.write(b"printf '\\007'\r")?;
        layout_when(&mut rig, &mut ws, "the bell", |l| l["status"] == "waiting");
    }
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
fn a_permission_prompt_holds_a_thread() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-thread")?;
    hook(&mut rig, "PermissionRequest", &name);

    rig.act(&mut ws, json!({"act": "set_cursor", "pane": 1, "line": 4}));
    rig.act(
        &mut ws,
        json!({"act": "begin_comment", "pane": 1, "at": "cursor"}),
    );
    let thread = json!({"act": "submit_thread", "pane": 1, "line": 4, "text": "now"});
    let acted = rig.act(&mut ws, thread);
    assert_eq!(acted["text"], held_notice("claude"), "{acted}");
    assert!(
        rig.tab.draft().is_some(),
        "the comment box keeps the comment"
    );
    assert_eq!(rig.tab.panels[&1].thread_count(), 1, "no thread on line 4");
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
    let thread = |line: u64, text: &str| json!({"act": "submit_thread", "pane": 1, "line": line, "text": text});
    rig.act(&mut ws, json!({"act": "set_cursor", "pane": 1, "line": 3}));
    rig.act(
        &mut ws,
        json!({"act": "begin_comment", "pane": 1, "at": "cursor"}),
    );
    let acted = rig.act(&mut ws, stay(thread(3, "unknown-thread")));
    assert_eq!(acted["ok"], true, "{acted}");
    assert_eq!(rig.tab.focus, 0, "the thread moved the focus to the shell");
    rig.shell_shows("unknown-thread");

    hook(&mut rig, "Stop", &name);
    rig.act(&mut ws, json!({"act": "focus", "pane": 1}));
    layout_when(&mut rig, &mut ws, "stay", |l| l["stay"] == true);
    rig.act(&mut ws, json!({"act": "set_cursor", "pane": 1, "line": 4}));
    rig.act(
        &mut ws,
        json!({"act": "begin_comment", "pane": 1, "at": "cursor"}),
    );
    let acted = rig.act(&mut ws, stay(thread(4, "stay-thread")));
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("stay-thread");
    assert_eq!(rig.tab.focus, 1, "the thread kept the pane's focus");
    assert!(rig.tab.draft().is_none(), "the comment box closed");

    rig.act(&mut ws, json!({"act": "begin_review", "pane": 1}));
    let review = json!({"act": "submit", "pane": 1, "body": "overall stays"});
    let acted = rig.act(&mut ws, stay(review));
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("overall stays");
    assert!(rig.tab.draft().is_none(), "the review body closed");
    layout_when(&mut rig, &mut ws, "the pane's focus", |l| l["focus"] == 1);
    Ok(())
}

/// After `/clear`, Claude Code goes on in a new session: its `SessionStart` starts that session as
/// `ready` does, and tells the new chat where it runs. Laura takes the new chat's hooks and no
/// longer the old one's, and the new chat's own `ready` keeps the turn.
#[test]
fn a_clear_starts_the_new_chats_session() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-clear")?;
    let next = session("turn-clear-next");
    let out = session_start(&mut rig, &next, "clear");
    assert!(
        out.starts_with("This chat runs in a Laura workspace."),
        "{out}"
    );
    let json: Value =
        serde_json::from_str(&out[out.find('{').expect("the JSON that laura ready prints")..])?;
    let journal = json["journal"].as_str().unwrap_or_default();
    assert!(journal.contains(&next), "the new chat's journal: {json}");

    hook(&mut rig, "PermissionRequest", &next);
    layout_when(&mut rig, &mut ws, "asking", |l| l["turn"] == "asking");
    rig.drive(&["ready", "--session", &next]);
    // A focus move sends a frame after the `ready`, so it shows the `ready`'s effect.
    rig.act(&mut ws, json!({"act": "focus", "pane": 0}));
    let l = layout_when(&mut rig, &mut ws, "the shell's focus", |l| l["focus"] == 0);
    assert_eq!(
        l["turn"], "asking",
        "the new chat's ready kept the turn: {l}"
    );

    hook(&mut rig, "Stop", &name);
    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["text"], held_notice("claude"), "{acted}");
    Ok(())
}

/// A `claude` that a tool starts in the shell sends its own `SessionStart`: only a clear moves the
/// hooks.
#[test]
fn a_startup_from_another_session_keeps_the_agents_turn() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-startup")?;
    let out = session_start(&mut rig, "other", "startup");
    assert!(out.is_empty(), "laura hook printed {out:?}");
    hook(&mut rig, "PermissionRequest", "other");
    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("[laura review · pane #1 · ");

    hook(&mut rig, "UserPromptSubmit", &name);
    layout_when(&mut rig, &mut ws, "working", |l| l["turn"] == "working");
    Ok(())
}

/// A plan's "Yes, clear context": the user's `Enter` at the prompt, the old session's end, then
/// the new session's start and its first tool call.
#[test]
fn a_plan_approval_with_a_clear_keeps_the_turn() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-plan")?;
    hook(&mut rig, "PermissionRequest", &name);
    layout_when(&mut rig, &mut ws, "asking", |l| l["turn"] == "asking");
    type_in(&mut ws, 0, b"\r")?;
    layout_when(&mut rig, &mut ws, "unknown", |l| l["turn"] == "unknown");
    hook_on(&mut rig, "SessionEnd", &name, json!({"reason": "clear"}));
    let next = session("turn-plan-next");
    session_start(&mut rig, &next, "clear");
    hook(&mut rig, "PostToolUse", &next);
    layout_when(&mut rig, &mut ws, "working", |l| l["turn"] == "working");
    Ok(())
}

/// The old session's `SessionEnd` may come after the new session's start: Laura no longer takes the
/// old session's hooks.
#[test]
fn a_late_session_end_of_the_old_session_keeps_the_turn() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-late-end")?;
    let next = session("turn-late-end-next");
    session_start(&mut rig, &next, "clear");
    hook(&mut rig, "UserPromptSubmit", &next);
    layout_when(&mut rig, &mut ws, "working", |l| l["turn"] == "working");
    hook_on(&mut rig, "SessionEnd", &name, json!({"reason": "clear"}));
    // The hook's answer comes after Laura took it, so the next frame shows its effect.
    rig.act(&mut ws, json!({"act": "focus", "pane": 0}));
    let l = layout_when(&mut rig, &mut ws, "the shell's focus", |l| l["focus"] == 0);
    assert_eq!(l["turn"], "working", "{l}");
    Ok(())
}

/// After the agent's chat exits, a `claude` that the user starts in the shell and clears doesn't
/// take the hooks; a resume of the agent's chat takes them again, and its clear moves them.
#[test]
fn an_exit_keeps_the_hooks_from_a_clear_in_another_chat() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-exit")?;
    hook_on(
        &mut rig,
        "SessionEnd",
        &name,
        json!({"reason": "prompt_input_exit"}),
    );
    let out = session_start(&mut rig, "other", "clear");
    assert!(out.is_empty(), "laura hook printed {out:?}");
    hook(&mut rig, "PermissionRequest", "other");
    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("[laura review · pane #1 · ");

    hook(&mut rig, "UserPromptSubmit", &name);
    layout_when(&mut rig, &mut ws, "working", |l| l["turn"] == "working");
    let out = session_start(&mut rig, &session("turn-exit-next"), "clear");
    assert!(
        out.starts_with("This chat runs in a Laura workspace."),
        "{out}"
    );
    Ok(())
}

#[test]
fn the_tool_at_work_names_itself() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-tool")?;
    hook_on(
        &mut rig,
        "PreToolUse",
        &name,
        bash("cargo nextest run\n--no-fail-fast"),
    );
    let l = layout_when(&mut rig, &mut ws, "the tool", |l| l["turn"] == "working");
    assert_eq!(l["bubble"]["text"], "Bash cargo nextest run", "{l}");
    // A parallel call's end keeps the latest tool.
    hook_on(&mut rig, "PostToolUse", &name, bash("ls"));
    let mcp = json!({"tool_name": "mcp__chrome-devtools__click", "tool_input": {"uid": "1_2"}});
    hook_on(&mut rig, "PreToolUse", &name, mcp);
    layout_when(&mut rig, &mut ws, "the MCP tool", |l| {
        l["bubble"]["text"] == "click 1_2"
    });
    // A file's tool names the file, not its absolute path, which the bubble cuts.
    for (call, label) in [
        (
            json!({"tool_name": "Read", "tool_input": {"file_path": "/home/u/laura/src/tab/mod.rs"}}),
            "Read mod.rs",
        ),
        (
            json!({"tool_name": "NotebookEdit", "tool_input": {"cell_id": "c1", "notebook_path": "/x/a.ipynb"}}),
            "NotebookEdit a.ipynb",
        ),
        (
            json!({"tool_name": "Skill", "tool_input": {"args": "453", "skill": "ld-trail"}}),
            "Skill ld-trail",
        ),
    ] {
        hook_on(&mut rig, "PreToolUse", &name, call);
        layout_when(&mut rig, &mut ws, label, |l| l["bubble"]["text"] == label);
    }
    let long = format!("echo {}", "x".repeat(100));
    hook_on(&mut rig, "PreToolUse", &name, bash(&long));
    let l = layout_when(&mut rig, &mut ws, "the long tool", |l| {
        l["bubble"]["text"]
            .as_str()
            .is_some_and(|t| t.starts_with("Bash echo"))
    });
    let tool = l["bubble"]["text"].as_str().unwrap_or_default();
    assert!(tool.chars().count() == 80 && tool.ends_with('…'), "{tool}");

    // A permission prompt, then a parallel call that starts: the prompt still waits and holds.
    hook_on(&mut rig, "PermissionRequest", &name, bash("cargo test"));
    let l = layout_when(&mut rig, &mut ws, "asking", |l| l["turn"] == "asking");
    assert_eq!(l["bubble"], json!({"state": "waiting"}), "{l}");
    hook_on(&mut rig, "PreToolUse", &name, bash("ls"));
    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["text"], held_notice("claude"), "{acted}");
    // The asked call's end names the tool again.
    hook_on(&mut rig, "PostToolUse", &name, bash("cargo test"));
    layout_when(&mut rig, &mut ws, "the asked tool", |l| {
        l["bubble"]["text"] == "Bash cargo test"
    });
    // Also after an `Enter` at the prompt, which Laura can't tell from a "No".
    hook_on(&mut rig, "PermissionRequest", &name, bash("cargo build"));
    layout_when(&mut rig, &mut ws, "asking", |l| l["turn"] == "asking");
    type_in(&mut ws, 0, b"\r")?;
    layout_when(&mut rig, &mut ws, "answered", |l| l["turn"] == "unknown");
    hook_on(&mut rig, "PostToolUse", &name, bash("cargo build"));
    layout_when(&mut rig, &mut ws, "the answered tool", |l| {
        l["bubble"]["text"] == "Bash cargo build"
    });
    Ok(())
}

#[test]
fn a_turn_that_ends_with_no_response_waits_for_the_user() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-ended")?;
    for end in ["Interrupt", "StopFailure"] {
        hook(&mut rig, "UserPromptSubmit", &name);
        layout_when(&mut rig, &mut ws, "working", |l| l["turn"] == "working");
        hook(&mut rig, end, &name);
        let l = layout_when(&mut rig, &mut ws, end, |l| l["turn"] == "ended");
        assert_eq!(l["status"], "waiting", "{end}: {l}");
    }
    // `Esc` during a turn ends it, also when no `Interrupt` comes.
    hook(&mut rig, "UserPromptSubmit", &name);
    layout_when(&mut rig, &mut ws, "working", |l| l["turn"] == "working");
    type_in(&mut ws, 0, b"\x1b")?;
    layout_when(&mut rig, &mut ws, "Esc", |l| l["turn"] == "ended");
    // An ended turn holds no paste.
    let acted = submit(&mut rig, &mut ws);
    assert_eq!(acted["ok"], true, "{acted}");
    Ok(())
}

/// The layout frame's `bubble` after `what`, once it equals `want`.
#[track_caller]
fn bubble_when(rig: &mut Rig, ws: &mut Ws, what: &str, want: Value) {
    layout_when(rig, ws, what, |l| l["bubble"] == want);
}

/// The bubble shows, in this order: "Waiting for you" at a prompt, the tool at work, the first line
/// of the agent's response, "Waiting for you" at an end with no response or at a bell, and else the
/// agent's name.
#[test]
fn the_bubble_follows_the_turn() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = commented("turn-bubble")?;
    let stop = |rig: &mut Rig, text: &str| {
        hook_on(rig, "Stop", &name, json!({"last_assistant_message": text}));
    };
    bubble_when(&mut rig, &mut ws, "the name", json!({"state": "name"}));
    hook(&mut rig, "UserPromptSubmit", &name);
    let working = json!({"state": "working", "text": null});
    bubble_when(&mut rig, &mut ws, "working", working.clone());
    let tool = json!({"state": "working", "text": "Bash cargo test"});
    hook_on(&mut rig, "PreToolUse", &name, bash("cargo test"));
    bubble_when(&mut rig, &mut ws, "the tool", tool.clone());
    hook_on(&mut rig, "PermissionRequest", &name, bash("cargo test"));
    let waiting = json!({"state": "waiting"});
    bubble_when(&mut rig, &mut ws, "the prompt", waiting.clone());
    hook_on(&mut rig, "PostToolUse", &name, bash("cargo test"));
    bubble_when(&mut rig, &mut ws, "the tool again", tool);

    // The first line of the text, without the heading's `#`, cut where more text follows.
    stop(&mut rig, "# Title\n\nMore");
    let title = json!({"state": "response", "text": "Title…"});
    bubble_when(&mut rig, &mut ws, "the response", title);
    hook(&mut rig, "UserPromptSubmit", &name);
    stop(&mut rig, "\n\nFirst words");
    let first = json!({"state": "response", "text": "First words"});
    bubble_when(&mut rig, &mut ws, "the first line", first.clone());
    #[cfg(unix)]
    {
        // The response shows through a bell.
        rig.tab.pty.write(b"printf '\\007'\r")?;
        let l = layout_when(&mut rig, &mut ws, "the bell", |l| l["waiting"] == true);
        assert_eq!(l["bubble"], first, "{l}");
    }

    hook(&mut rig, "UserPromptSubmit", &name);
    bubble_when(&mut rig, &mut ws, "the next prompt", working);
    hook(&mut rig, "Interrupt", &name);
    bubble_when(&mut rig, &mut ws, "the interrupt", waiting.clone());
    hook(&mut rig, "UserPromptSubmit", &name);
    hook(&mut rig, "Stop", &name);
    bubble_when(&mut rig, &mut ws, "a stop with no text", waiting);
    Ok(())
}

/// Without the hooks, the bubble shows the agent's name, and "Waiting for you" from a bell until
/// the user moves to the shell.
#[test]
fn with_no_hooks_the_bubble_shows_the_name_and_a_bell_waits() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    rig.drive(&["ready", "--session", &session("turn-no-hooks")]);
    bubble_when(&mut rig, &mut ws, "the name", json!({"state": "name"}));
    #[cfg(unix)]
    {
        let (_dir, path) = file("a.rs", &five_lines())?;
        rig.drive(&["open", &path]);
        rig.tab.pty.write(b"printf '\\007'\r")?;
        bubble_when(&mut rig, &mut ws, "the bell", json!({"state": "waiting"}));
        rig.act(&mut ws, json!({"act": "focus", "pane": 0}));
        bubble_when(&mut rig, &mut ws, "the shell", json!({"state": "name"}));
    }
    Ok(())
}
