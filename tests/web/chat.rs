//! The journal of the agent's chat, from the `laura` plugin's hooks (`laura hook`): each prompt of
//! the user's and each response of the agent's, but not the blocks that Laura writes into the chat;
//! each inline review's whole block; a new chat's first prompt, which comes before its `ready`; and
//! nothing from another session.

use super::*;

/// The user's `prompt` in the chat `session`.
#[track_caller]
fn prompt(rig: &mut Rig, session: &str, prompt: &str) {
    hook_on(rig, "UserPromptSubmit", session, json!({"prompt": prompt}));
}

/// The agent's turn in the chat `session` ends with `response`.
#[track_caller]
fn stop(rig: &mut Rig, session: &str, response: Value) {
    let fields = json!({"last_assistant_message": response, "stop_hook_active": false});
    hook_on(rig, "Stop", session, fields);
}

/// The `body` of each event of type `kind` in the journal of `session`.
fn bodies(session: &str, kind: &str) -> Vec<String> {
    events(session, kind)
        .iter()
        .map(|e| e["body"].as_str().unwrap_or_default().to_string())
        .collect()
}

/// A workspace whose agent ran `ready --session <session>`.
fn ready(name: &str) -> Result<(Rig, String)> {
    let mut rig = Rig::new()?;
    let name = session(name);
    rig.drive(&["ready", "--session", &name, "--agent", "claude"]);
    Ok((rig, name))
}

#[test]
fn the_journal_holds_each_prompt_and_response() -> Result<()> {
    let (mut rig, name) = ready("chat-turn")?;
    prompt(&mut rig, &name, "fix the bug");
    // The user queues a second prompt while the agent works; one turn answers both.
    prompt(&mut rig, &name, "and add a test");
    stop(&mut rig, &name, json!("Fixed, with a test."));
    // A turn that ends with no text, or no field, journals no response.
    prompt(&mut rig, &name, "thanks");
    stop(&mut rig, &name, json!(""));
    hook(&mut rig, "Stop", &name);

    assert_eq!(
        bodies(&name, "prompt"),
        ["fix the bug", "and add a test", "thanks"]
    );
    assert_eq!(bodies(&name, "response"), ["Fixed, with a test."]);
    Ok(())
}

#[test]
fn a_turn_that_ends_with_an_error_or_an_interrupt_journals_no_response() -> Result<()> {
    let (mut rig, name) = ready("chat-failure")?;
    prompt(&mut rig, &name, "go");
    // `StopFailure`'s text is the API error's.
    let error = json!({"last_assistant_message": "API Error: 529 overloaded"});
    hook_on(&mut rig, "StopFailure", &name, error);
    hook_on(&mut rig, "Interrupt", &name, json!({"source": "user"}));

    assert_eq!(bodies(&name, "prompt"), ["go"]);
    assert!(events(&name, "response").is_empty(), "no response");
    Ok(())
}

#[test]
fn the_blocks_that_laura_writes_are_no_prompts() -> Result<()> {
    let (mut rig, name) = ready("chat-own")?;
    for block in [
        "[laura review · pane #1 · a.rs]\nline 2: why?",
        "[laura reply · re: \"Done\"]\nyes",
        "[laura reply]\nyes",
        "<task-notification>\n<task-id>1</task-id>\n</task-notification>",
    ] {
        prompt(&mut rig, &name, block);
    }
    assert!(events(&name, "prompt").is_empty(), "no prompt");
    Ok(())
}

#[test]
fn a_review_journals_its_block() -> Result<()> {
    let (mut rig, mut ws, name, _dir) = {
        let mut rig = Rig::new()?;
        let ws = rig.connect();
        let name = session("chat-review");
        rig.drive(&["ready", "--session", &name, "--agent", "claude"]);
        let (dir, path) = file("a.rs", &five_lines())?;
        rig.drive(&["open", &path]);
        (rig, ws, name, dir)
    };
    let note = json!({"act": "comment", "pane": 1, "line": 2, "text": "user note"});
    assert_eq!(rig.act(&mut ws, note)["ok"], true);
    rig.act(&mut ws, json!({"act": "begin_review", "pane": 1}));
    let acted = rig.act(
        &mut ws,
        json!({"act": "submit", "pane": 1, "body": "overall"}),
    );
    assert_eq!(acted["ok"], true, "{acted}");
    // `Ctrl+Enter`: one thread, with no review body.
    let thread = json!({"act": "submit_thread", "pane": 1, "line": 3, "text": "one more"});
    assert_eq!(rig.act(&mut ws, thread)["ok"], true);

    let reviews = events(&name, "review");
    assert_eq!(reviews.len(), 2, "{reviews:?}");
    let blocks: Vec<&str> = reviews.iter().filter_map(|r| r["block"].as_str()).collect();
    assert!(
        blocks[0].starts_with("[laura review · pane #1 · ")
            && blocks[0].contains("user note")
            && blocks[0].contains("overall"),
        "{blocks:?}"
    );
    assert!(blocks[1].contains("one more"), "{blocks:?}");
    assert_eq!(reviews[0]["body"], "overall", "the review body stays");

    // Claude Code's hook sends the block back as the prompt.
    for block in blocks {
        prompt(&mut rig, &name, block);
    }
    assert!(events(&name, "prompt").is_empty(), "no prompt");
    Ok(())
}

#[test]
fn a_new_chats_first_prompt_journals_at_its_ready() -> Result<()> {
    let mut rig = Rig::new()?;
    let (name, other) = (session("chat-first"), session("chat-first-other"));
    // The user starts the agent and types the first prompt; the agent runs `ready` after it.
    prompt(&mut rig, &name, "plan the release");
    rig.drive(&["ready", "--session", &name]);
    assert_eq!(bodies(&name, "prompt"), ["plan the release"]);
    let ts: Vec<Value> = events(&name, "ready")
        .into_iter()
        .chain(events(&name, "prompt"))
        .map(|e| e["ts"].clone())
        .collect();
    assert!(ts[0].as_u64() <= ts[1].as_u64(), "ready, then the prompt");

    // Another session's prompt, then a `ready` of a third: neither journal holds it.
    prompt(&mut rig, &other, "a claude -p in the shell");
    let third = session("chat-first-third");
    rig.drive(&["ready", "--session", &third]);
    assert!(events(&third, "prompt").is_empty(), "the third holds none");
    // `ready` dropped it: a later `ready` of that session journals nothing.
    rig.drive(&["ready", "--session", &other]);
    assert!(events(&other, "prompt").is_empty(), "the other holds none");
    Ok(())
}

#[test]
fn another_sessions_hooks_journal_nothing() -> Result<()> {
    let (mut rig, name) = ready("chat-ours")?;
    let other = session("chat-ours-other");
    prompt(&mut rig, &other, "a claude -p in the shell");
    stop(&mut rig, &other, json!("done"));
    assert!(events(&name, "prompt").is_empty(), "no prompt");
    assert!(events(&name, "response").is_empty(), "no response");
    assert!(events(&other, "prompt").is_empty(), "no journal of its own");
    Ok(())
}
