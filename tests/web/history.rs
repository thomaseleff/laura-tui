//! The says that the shell button shows: the `history` frame carries only says, and a new session
//! drops them; a wait after a say; a say that keeps the shell's place; and a reply to a say.

use super::*;

thread_local! {
    /// The says as the test's view holds them. A view's first `history` frame is from 0, which
    /// replaces what another test on the thread left.
    static ROWS: std::cell::RefCell<Vec<Value>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The next `history` frame on `ws` after which the says, `{"rows": [...]}`, match `want`;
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

/// The says after `history` frame `v`: the rows before its `from`, then its rows.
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

/// The number of says in the frame `h`.
fn count(h: &Value) -> usize {
    h["rows"].as_array().map_or(0, Vec::len)
}

/// The `history` frame carries only the says, as Laura's HTML: a command, a review or a reply adds
/// no row, a new say sends only itself, and a new session drops the says.
#[test]
fn only_a_say_gets_a_row() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let name = session("history-rows");
    rig.drive(&["ready", "--session", &name]);
    let (_a, a) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &a, "--no-focus", "--highlight", "2", "3"]);
    rig.drive(&["say", "Look at **this**"]);
    let h = history_when(&mut rig, &mut ws, "the say", |c| count(c) == 1);
    assert_eq!(h["rows"][0]["kind"], "say", "{h}");
    let html = h["rows"][0]["html"].as_str().unwrap_or_default();
    assert!(html.contains("<strong>this</strong>"), "{h}");

    rig.act(
        &mut ws,
        json!({"act": "comment", "pane": 1, "line": 2, "text": "why"}),
    );
    let acted = rig.act(&mut ws, json!({"act": "submit", "pane": 1, "body": ""}));
    assert_eq!(acted["ok"], true, "{acted}");
    rig.drive(&["say", "again"]);
    let h = history_when(&mut rig, &mut ws, "the second say", |c| count(c) == 2);
    assert_eq!(h["from"], 1, "a new say sends only the new say: {h}");

    rig.drive(&["ready", "--session", &session("history-other")]);
    let h = history_when(&mut rig, &mut ws, "a new session", |c| count(c) == 0);
    assert_eq!(h["from"], 0, "a new session sends all the says: {h}");
    Ok(())
}

/// After `/clear`, Laura starts the new chat's session as `ready` does: a new journal with the
/// session label, and no says, at once. The new chat's own `ready` keeps its says.
#[test]
fn a_clear_starts_the_new_chats_journal() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let name = session("history-clear");
    rig.drive(&["ready", "--session", &name, "--title", "Clear label"]);
    rig.drive(&["say", "The old chat"]);
    history_when(&mut rig, &mut ws, "the old say", |c| count(c) == 1);

    let next = session("history-clear-next");
    let start = json!({"hook_event_name": "SessionStart", "session_id": next, "source": "clear"});
    let out = rig.hook(&start.to_string());
    assert!(out.status.success(), "laura hook SessionStart failed");
    history_when(&mut rig, &mut ws, "no says", |c| count(c) == 0);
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
    assert_eq!(
        events(&name, "say").len(),
        1,
        "the say is not in the old chat's journal"
    );

    let ready: Value = serde_json::from_str(&rig.drive(&["ready", "--session", &next]))?;
    let journal = ready["journal"].as_str().unwrap_or_default();
    assert!(journal.contains(&next), "the new chat's journal: {ready}");
    rig.drive(&["say", "Still the new chat"]);
    history_when(&mut rig, &mut ws, "the second say", |c| count(c) == 2);
    Ok(())
}

/// A wait adds no row, and journals whether a say came since the user last sent a message.
#[cfg(unix)]
#[test]
fn a_wait_journals_whether_a_say_came() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    layout_when(&mut rig, &mut ws, "layout", |_| true);
    let name = session("history-bell");
    rig.drive(&["ready", "--session", &name]);
    rig.drive(&["say", "hi"]);
    history_when(&mut rig, &mut ws, "the say", |c| count(c) == 1);
    // The user's keystrokes come after the say, so the bell comes with no say since.
    type_in(&mut ws, 0, b"printf '\\007'\r")?;
    layout_when(&mut rig, &mut ws, "the unsaid wait", |l| {
        l["unsaid"] == true
    });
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
    history_when(&mut rig, &mut ws, "the second say", |c| count(c) == 2);
    std::fs::write(&go, "")?;
    layout_when(&mut rig, &mut ws, "the said wait", |l| l["waiting"] == true);
    assert_eq!(waits(&name).len(), 2, "{:?}", waits(&name));
    assert_eq!(waits(&name)[1]["said"], true, "{:?}", waits(&name));
    let later = rig.idle(&mut ws, 5);
    assert!(
        !later.into_iter().any(|f| f.is("history")),
        "a wait added a row"
    );
    Ok(())
}

/// Whether the user collapsed the shell, in a layout frame.
fn collapsed(l: &Value) -> bool {
    pane_of(l, 0)["collapsed"] == true
}

/// The layout frame's `said` holds from a say until the user sends a message, and the next say
/// sets it again: the shell button shows the say only while `said` holds. A keystroke opens a
/// collapsed shell and keeps the say (#383).
#[test]
fn said_holds_until_the_user_sends_a_message() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let l = layout_when(&mut rig, &mut ws, "layout", |_| true);
    assert_eq!(l["said"], false, "{l}");
    rig.act(&mut ws, json!({"act": "toggle_shell"}));
    rig.drive(&["say", "hi"]);
    layout_when(&mut rig, &mut ws, "said", |l| {
        l["said"] == true && collapsed(l)
    });
    type_in(&mut ws, 0, b"x")?;
    let typed = layout_when(&mut rig, &mut ws, "typed", |l| !collapsed(l));
    assert_eq!(typed["said"], true, "{typed}");
    // `Alt+Enter` is the agent CLI's new line, not a send. The collapse after it brings a layout
    // frame that Laura builds after the write.
    type_in(&mut ws, 0, b"\x1b\r")?;
    rig.act(&mut ws, json!({"act": "toggle_shell"}));
    let newline = layout_when(&mut rig, &mut ws, "new line", collapsed);
    assert_eq!(newline["said"], true, "{newline}");
    type_in(&mut ws, 0, b"\r")?;
    layout_when(&mut rig, &mut ws, "sent", |l| l["said"] == false);
    rig.drive(&["say", "again"]);
    layout_when(&mut rig, &mut ws, "said again", |l| l["said"] == true);
    Ok(())
}

/// A paste into a collapsed shell opens the shell and keeps the say: the agent CLI sends nothing
/// until the user presses `Enter` (#383).
#[test]
fn a_paste_keeps_the_say() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    layout_when(&mut rig, &mut ws, "layout", |_| true);
    rig.act(&mut ws, json!({"act": "toggle_shell"}));
    rig.drive(&["say", "hi"]);
    layout_when(&mut rig, &mut ws, "said", |l| {
        l["said"] == true && collapsed(l)
    });
    let acted = rig.act(
        &mut ws,
        json!({"act": "paste", "pane": 0, "text": "a reply"}),
    );
    assert_eq!(acted["ok"], true, "{acted}");
    let pasted = layout_when(&mut rig, &mut ws, "pasted", |l| !collapsed(l));
    assert_eq!(pasted["said"], true, "{pasted}");
    Ok(())
}

/// #455: a say changes neither the shell's place nor the focus: only the user collapses the shell.
#[test]
fn a_say_keeps_the_shells_place() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    layout_when(&mut rig, &mut ws, "layout", |_| true);
    let (_a, a) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &a]);
    rig.drive(&["say", "Run the tests?"]);
    let open = layout_when(&mut rig, &mut ws, "said", |l| l["said"] == true);
    assert!(!collapsed(&open), "{open}");
    assert_eq!(open["focus"], 0, "{open}");

    rig.act(&mut ws, json!({"act": "toggle_shell"}));
    layout_when(&mut rig, &mut ws, "collapsed", collapsed);
    // `drive` returns once Laura applied the say.
    rig.drive(&["say", "Look at a.rs"]);
    assert!(rig.tab.collapsed(), "the say opened the shell");
    assert_eq!(rig.tab.focus, 1, "the say moved the focus");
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
    // With no say at `at`, as after a `ready` that dropped the says, the block names none.
    let screen = reply_to("Run the tests?", "answer c", |at| at + 1)?;
    assert!(screen.contains("[laura reply]"), "{screen}");
    assert!(!screen.contains("re: "), "{screen}");
    Ok(())
}

/// The Reply field under a say: Laura writes the reply into the shell, journals it, and moves the
/// focus to the shell, where the agent answers. An empty reply writes nothing.
#[test]
fn a_reply_to_a_say_goes_into_the_shell() -> Result<()> {
    let mut rig = Rig::cat("cat")?;
    let mut ws = rig.connect();
    let name = session("history-reply");
    rig.drive(&["ready", "--session", &name]);
    let (_a, a) = file("a.rs", &five_lines())?;
    rig.drive(&["open", &a]);
    rig.act(&mut ws, json!({"act": "focus", "pane": 1}));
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
    let l = layout_when(&mut rig, &mut ws, "the reply", |l| l["said"] == false);
    assert_eq!(l["focus"], 0, "{l}");
    assert!(!collapsed(&l), "{l}");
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
