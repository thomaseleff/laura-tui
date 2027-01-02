//! The `open`/`close`/`ready` verbs cross the real seam (binary → tab socket → `Tab::drain` → response) and land the right state; `--help`/`--version` work. State, not pixels.

mod common;

use std::io::Write;
use std::process::{Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use assert_cmd::Command;
use common::Result;
use laura::{Message, Rect, Response, Tab};

/// `ready` journals into `target/tmp/.laura`, not the real `~/.laura`.
fn isolate_home() {
    crate::common::trace();
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: once per binary; std's env lock serializes it with std's own readers (`Command` spawn, `env::var`).
    ONCE.call_once(|| unsafe {
        std::env::set_var("HOME", env!("CARGO_TARGET_TMPDIR"));
        std::env::set_var("USERPROFILE", env!("CARGO_TARGET_TMPDIR"));
    });
}

fn spawn_tab() -> Result<Tab> {
    isolate_home();
    let cmd = portable_pty::CommandBuilder::new(if cfg!(windows) { "cmd.exe" } else { "/bin/sh" });
    Ok(Tab::spawn(cmd, 24, 80)?)
}

fn area() -> Rect {
    Rect::new(0, 0, 120, 40)
}

/// Run `laura <args>` against a raw socket and return the one decoded request (reply `Ok`).
fn send_and_recv(args: &[&str]) -> Result<Message> {
    // Short: on macOS the name is a `/tmp` path, which `sun_path` caps at 104 bytes.
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let seq = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = format!("laura-test-{}-{seq}.sock", std::process::id());
    let (rx, _, _) = laura::protocol::serve(&name)?;
    let n = name.clone();
    let a: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let h = thread::spawn(move || {
        Command::cargo_bin("laura")
            .unwrap()
            .args(&a)
            .env("LAURA_TAB", &n)
            .assert()
            .success();
    });
    let (msg, reply) = rx.recv_timeout(common::DEADLINE)?;
    reply.send(&Response::Ok);
    h.join().unwrap();
    Ok(msg)
}

/// Run `laura <args>` against a real tab, draining (and replying) until the client exits; return its output.
fn drive_tab(tab: &mut Tab, args: &[&str]) -> Output {
    let name = tab.socket.clone();
    let a: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let (tx, rx) = mpsc::channel();
    let h = thread::spawn(move || {
        let out = Command::cargo_bin("laura")
            .unwrap()
            .args(&a)
            .env("LAURA_TAB", &name)
            .output()
            .unwrap();
        tx.send(out).unwrap();
    });
    let start = Instant::now();
    let out = loop {
        tab.drain(area());
        if let Ok(out) = rx.try_recv() {
            break out;
        }
        assert!(start.elapsed() < common::DEADLINE, "client timed out");
        thread::sleep(Duration::from_millis(5));
    };
    h.join().unwrap();
    assert!(out.status.success(), "laura {args:?} exited non-zero");
    out
}

#[test]
fn open_focuses_by_default_and_no_focus_opts_out() -> Result<()> {
    let file = tempfile::NamedTempFile::new()?;
    let path = file.path().to_str().unwrap();

    let Message::Open { focus, .. } = send_and_recv(&["open", path])? else {
        panic!("expected Open");
    };
    assert!(focus, "open defaults to focus");

    let Message::Open { focus, .. } = send_and_recv(&["open", path, "--no-focus"])? else {
        panic!("expected Open");
    };
    assert!(!focus, "--no-focus opts out");
    Ok(())
}

#[test]
fn close_clears_the_panel() -> Result<()> {
    let mut file = tempfile::NamedTempFile::new()?;
    writeln!(file, "content")?;
    let path = file.path().to_str().unwrap();

    let mut tab = spawn_tab()?;

    drive_tab(&mut tab, &["open", path]);
    assert!(!tab.panels.is_empty(), "open should have added a panel");

    // The agent's open left the focus in the shell, so `close` names the pane.
    drive_tab(&mut tab, &["close", "1"]);
    assert!(tab.panels.is_empty(), "close should remove the panel");
    Ok(())
}

#[test]
fn ready_marks_the_tab_and_returns_the_layout() -> Result<()> {
    let file = tempfile::NamedTempFile::new()?;
    let path = file.path().to_str().unwrap();
    let mut tab = spawn_tab()?;
    assert!(!tab.agent, "tabs start non-agent (fail closed)");

    drive_tab(&mut tab, &["open", path]);
    let out = drive_tab(&mut tab, &["ready"]);
    assert!(tab.agent, "ready should mark the tab as hosting an agent");

    let v: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    assert!(v["journal"].as_str().unwrap().ends_with(".ndjson"), "{v}");
    assert_eq!(v["web_app"], false, "{v}");
    let panes = v["layout"]["panes"].as_array().unwrap();
    assert!(
        panes
            .iter()
            .any(|p| p["id"].as_u64() == Some(1) && p["path"].as_str() == Some(path)),
        "{v}"
    );
    Ok(())
}

/// A reused PID can't repeat an old process's default session name: the name embeds the
/// process nonce, as the socket name does.
#[test]
fn the_default_session_name_embeds_the_process_nonce() -> Result<()> {
    let mut tab = spawn_tab()?;
    let out = drive_tab(&mut tab, &["ready"]);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let journal = std::path::PathBuf::from(v["journal"].as_str().unwrap());
    let stem = journal.file_stem().unwrap().to_str().unwrap();
    let seg = format!("-{:x}-", laura::tab::process_nonce());
    assert!(
        stem.contains(&seg),
        "session {stem} must embed nonce segment {seg}"
    );
    Ok(())
}

#[test]
fn ready_outside_a_workspace_fails() -> Result<()> {
    Command::cargo_bin("laura")?
        .arg("ready")
        .env_remove("LAURA_TAB")
        .assert()
        .code(1)
        .stderr(predicates::str::contains("not inside a Laura workspace"));
    Ok(())
}

/// A host from before `layout` (upgraded while running) still answers `ready`.
#[test]
fn ready_against_an_older_host_succeeds() -> Result<()> {
    use interprocess::local_socket::{GenericNamespaced, ListenerOptions, prelude::*};
    use std::io::{BufRead, BufReader};

    let name = format!("laura-test-{}-old-host.sock", std::process::id());
    let listener = ListenerOptions::new()
        .name(name.as_str().to_ns_name::<GenericNamespaced>()?)
        .create_sync()?;
    let host = thread::spawn(move || -> std::io::Result<()> {
        let mut conn = BufReader::new(listener.accept()?);
        conn.read_line(&mut String::new())?;
        conn.get_mut()
            .write_all(b"{\"type\":\"ready\",\"journal\":\"/old/s.ndjson\",\"experimental\":[]}\n")
    });
    let out = Command::cargo_bin("laura")?
        .arg("ready")
        .env("LAURA_TAB", &name)
        .output()?;
    host.join().unwrap()?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    assert_eq!(v["journal"], "/old/s.ndjson");
    assert!(v["layout"].is_null(), "{v}");
    Ok(())
}

#[test]
fn help_and_version_exit_zero() -> Result<()> {
    Command::cargo_bin("laura")?
        .arg("--help")
        .assert()
        .success()
        .stdout(predicates::str::contains("Usage"));
    Command::cargo_bin("laura")?
        .arg("--version")
        .assert()
        .success()
        .stdout(predicates::str::contains("laura"));
    Ok(())
}

/// `laura --web -- <shell> <script>` with `envs` set and `LAURA_LOG`/`LAURA_LOG_DIR` cleared
/// first, in `home`: the process, once it printed its URL. With a `script`, the shell runs it and
/// ends.
fn laura_web(
    home: &std::path::Path,
    envs: &[(&str, &std::ffi::OsStr)],
    script: Option<&str>,
) -> Result<Child> {
    use std::io::{BufRead, BufReader};
    let (shell, run) = if cfg!(windows) {
        ("cmd.exe", "/c")
    } else {
        ("/bin/sh", "-c")
    };
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_laura"));
    cmd.args(["--web", "--port", "0", "--", shell])
        .args(script.map(|s| [run, s]).into_iter().flatten())
        .current_dir(home)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env_remove("LAURA_TAB")
        .env_remove("LAURA_LOG")
        .env_remove("LAURA_LOG_DIR")
        .envs(envs.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = Child(cmd.spawn()?, String::new());
    let stdout = child.0.stdout.take().expect("stdout is piped");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stdout).read_line(&mut line);
        let _ = tx.send(line);
    });
    let url = rx.recv_timeout(common::DEADLINE)?;
    assert!(url.starts_with("http://"), "{url:?}");
    child.1 = url.trim().to_owned();
    Ok(child)
}

/// The workspace and its URL. Kills the workspace on drop, so a failed assertion doesn't leave it
/// running.
struct Child(std::process::Child, String);

impl Child {
    /// End the workspace: what it wrote on stderr.
    fn stop(mut self) -> Result<String> {
        use std::io::Read;
        self.0.kill()?;
        self.0.wait()?;
        let mut err = String::new();
        if let Some(mut e) = self.0.stderr.take() {
            e.read_to_string(&mut err)?;
        }
        Ok(err)
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// What `laura --web` prints on stderr with no log, from a pipe: the label of its URL.
const WEB_STDERR: &str = "Open this URL in a web browser:";

#[test]
fn laura_log_writes_the_log_to_a_file_and_not_to_stderr() -> Result<()> {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let logs = home.path().join("logs");
    let child = laura_web(
        home.path(),
        &[
            ("LAURA_LOG", "debug".as_ref()),
            ("LAURA_LOG_DIR", logs.as_os_str()),
        ],
        None,
    )?;
    let log = logs.join(format!("laura-{}.log", child.0.id()));
    let start = Instant::now();
    while !std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Laura started")) {
        assert!(start.elapsed() < common::DEADLINE, "no log at {log:?}");
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(child.stop()?.trim(), WEB_STDERR);
    Ok(())
}

#[test]
fn a_connection_with_no_head_leaves_a_debug_event() -> Result<()> {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let logs = home.path().join("logs");
    let child = laura_web(
        home.path(),
        &[
            ("LAURA_LOG", "debug".as_ref()),
            ("LAURA_LOG_DIR", logs.as_os_str()),
        ],
        None,
    )?;
    let addr = child.1["http://".len()..]
        .split('/')
        .next()
        .unwrap_or_default();
    drop(std::net::TcpStream::connect(addr)?);
    // Sends no byte, so Laura's read times out.
    let _silent = std::net::TcpStream::connect(addr)?;
    let log = logs.join(format!("laura-{}.log", child.0.id()));
    let start = Instant::now();
    while !std::fs::read_to_string(&log).is_ok_and(|s| {
        s.contains("closed before its head") && s.contains("no full head within 5 s")
    }) {
        assert!(
            start.elapsed() < common::DEADLINE,
            "no event: {}",
            std::fs::read_to_string(&log).unwrap_or_default()
        );
        thread::sleep(Duration::from_millis(20));
    }
    let log = std::fs::read_to_string(&log)?;
    assert!(!log.contains("the connection ended"), "{log}");
    Ok(())
}

#[test]
fn a_port_check_writes_no_debug_line() -> Result<()> {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let logs = home.path().join("logs");
    // The workspace's `watch` thread checks every workspace's port every 2 s, its own too.
    let child = laura_web(
        home.path(),
        &[
            ("LAURA_LOG", "trace".as_ref()),
            ("LAURA_LOG_DIR", logs.as_os_str()),
        ],
        None,
    )?;
    let log = logs.join(format!("laura-{}.log", child.0.id()));
    let start = Instant::now();
    while !std::fs::read_to_string(&log).is_ok_and(|s| s.contains("a port check")) {
        assert!(
            start.elapsed() < common::DEADLINE,
            "no port check: {}",
            std::fs::read_to_string(&log).unwrap_or_default()
        );
        thread::sleep(Duration::from_millis(20));
    }
    // No view connects, so a `debug` line from a listener's thread would be the check's.
    let log = std::fs::read_to_string(&log)?;
    let debug = log.lines().find(|l| {
        let w: Vec<_> = l.split_whitespace().take(3).collect();
        w.get(1) == Some(&"DEBUG") && matches!(w.get(2), Some(&"http" | &"http-accept"))
    });
    assert!(debug.is_none(), "{log}");
    Ok(())
}

#[test]
fn a_tab_socket_connection_writes_its_accept_at_debug() -> Result<()> {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let logs = home.path().join("logs");
    // The tab socket's reader waits on a client with no limit, so the accept is the line that
    // names a client that sends nothing.
    let script = format!("{} ready", env!("CARGO_BIN_EXE_laura"));
    let child = laura_web(
        home.path(),
        &[
            ("LAURA_LOG", "debug".as_ref()),
            ("LAURA_LOG_DIR", logs.as_os_str()),
        ],
        Some(&script),
    )?;
    let log = logs.join(format!("laura-{}.log", child.0.id()));
    let start = Instant::now();
    while !std::fs::read_to_string(&log).is_ok_and(|s| {
        s.lines().any(|l| {
            l.split_whitespace()
                .skip(1)
                .take(2)
                .eq(["DEBUG", "tab-socket"])
                && l.ends_with("accepted a connection")
        })
    }) {
        assert!(
            start.elapsed() < common::DEADLINE,
            "no accept: {}",
            std::fs::read_to_string(&log).unwrap_or_default()
        );
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

#[test]
fn a_hook_leaves_its_event_and_session_at_debug_and_not_its_text() -> Result<()> {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let logs = home.path().join("logs");
    let hook = serde_json::json!({
        "hook_event_name": "UserPromptSubmit",
        "session_id": "log-hook",
        "prompt": "a secret plan",
    });
    std::fs::write(home.path().join("hook.json"), hook.to_string())?;
    let laura = env!("CARGO_BIN_EXE_laura");
    let script = format!("{laura} ready --session log-hook && {laura} hook < hook.json");
    let child = laura_web(
        home.path(),
        &[
            ("LAURA_LOG", "debug".as_ref()),
            ("LAURA_LOG_DIR", logs.as_os_str()),
        ],
        Some(&script),
    )?;
    let journal = home.path().join(".laura/sessions/log-hook.ndjson");
    let start = Instant::now();
    while !std::fs::read_to_string(&journal).is_ok_and(|s| s.contains(r#""type":"prompt""#)) {
        assert!(
            start.elapsed() < common::DEADLINE,
            "no prompt in {journal:?}"
        );
        thread::sleep(Duration::from_millis(20));
    }
    let log = std::fs::read_to_string(logs.join(format!("laura-{}.log", child.0.id())))?;
    let line = log
        .lines()
        .find(|l| l.contains(" hook "))
        .unwrap_or_default();
    assert!(
        line.contains("UserPromptSubmit") && line.contains("log-hook"),
        "the hook's line names its event and session: {log}"
    );
    assert!(
        !log.contains("a secret plan"),
        "the log holds no prompt: {log}"
    );
    Ok(())
}

#[test]
fn a_reset_on_a_kept_connection_leaves_a_debug_event() -> Result<()> {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let logs = home.path().join("logs");
    let child = laura_web(
        home.path(),
        &[
            ("LAURA_LOG", "debug".as_ref()),
            ("LAURA_LOG_DIR", logs.as_os_str()),
        ],
        None,
    )?;
    let addr = child.1["http://".len()..]
        .split('/')
        .next()
        .unwrap_or_default();
    let mut stream = std::net::TcpStream::connect(addr)?;
    // A 404 has no body: its head's end is the last byte Laura writes.
    write!(stream, "GET /missing HTTP/1.1\r\nHost: {addr}\r\n\r\n")?;
    let mut buf = [0u8; 4096];
    loop {
        let n = stream.peek(&mut buf)?;
        if buf[..n].ends_with(b"\r\n\r\n") {
            break;
        }
        assert!(n > 0, "Laura closed the connection");
    }
    // Closes with the response unread, so the OS sends a reset, not a close.
    drop(stream);
    let log = logs.join(format!("laura-{}.log", child.0.id()));
    let start = Instant::now();
    while !std::fs::read_to_string(&log).is_ok_and(|s| {
        s.contains("the client reset the connection") || s.contains("the connection ended")
    }) {
        assert!(
            start.elapsed() < common::DEADLINE,
            "no event: {}",
            std::fs::read_to_string(&log).unwrap_or_default()
        );
        thread::sleep(Duration::from_millis(20));
    }
    let log = std::fs::read_to_string(&log)?;
    assert!(log.contains("the client reset the connection"), "{log}");
    assert!(!log.contains("the connection ended"), "{log}");
    Ok(())
}

#[test]
fn with_no_laura_log_laura_writes_no_log() -> Result<()> {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let child = laura_web(home.path(), &[], None)?;
    assert_eq!(child.stop()?.trim(), WEB_STDERR);
    let logs = home.path().join(".laura").join("logs");
    assert!(!logs.exists(), "{logs:?}");
    Ok(())
}

#[test]
fn the_log_holds_no_comment_text() -> Result<()> {
    let logs = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    // With no workspace, `comment` fails after Laura starts its log.
    Command::cargo_bin("laura")?
        .args(["comment", "1", "a private comment"])
        .env_remove("LAURA_TAB")
        .env("LAURA_LOG", "debug")
        .env("LAURA_LOG_DIR", logs.path())
        .assert()
        .code(1);
    let mut files = std::fs::read_dir(logs.path())?.collect::<std::io::Result<Vec<_>>>()?;
    assert_eq!(files.len(), 1, "{files:?}");
    let path = files.remove(0).path();
    let log = std::fs::read_to_string(&path)?;
    assert!(
        log.contains("Laura started") && log.contains("verb=\"comment\""),
        "{log}"
    );
    assert!(!log.contains("a private comment"), "{log}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path)?.permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "only the user can read the log");
    }
    Ok(())
}

/// Claude Code runs `laura hook` at each tool use, so the hook writes no file of its own unless
/// `LAURA_LOG` names `laura::hook`, and prints nothing for a bad filter (#337).
#[test]
fn laura_hook_writes_no_log_file() -> Result<()> {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let logs = tmp.path().join("logs");
    for filter in [
        "debug",
        "laura::hook=off",
        "laura::hook=0",
        "laura::hook=debug,laura::hook=off",
        "laura::hook[s]=debug",
        "verbose",
    ] {
        Command::cargo_bin("laura")?
            .arg("hook")
            .env_remove("LAURA_TAB")
            .env("LAURA_LOG", filter)
            .env("LAURA_LOG_DIR", &logs)
            .write_stdin("{}")
            .assert()
            .success()
            .stdout("")
            .stderr("");
    }
    assert!(!logs.exists(), "{logs:?}");
    Ok(())
}

#[test]
fn laura_hook_logs_when_the_filter_names_it() -> Result<()> {
    // The hook's events are in no span, so a span directive after the target's doesn't count.
    for filter in ["laura::hook=debug", "laura::hook=debug,laura::hook[s]=off"] {
        let logs = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
        Command::cargo_bin("laura")?
            .arg("hook")
            .env_remove("LAURA_TAB")
            .env("LAURA_LOG", filter)
            .env("LAURA_LOG_DIR", logs.path())
            .write_stdin("{}")
            .assert()
            .success()
            .stdout("");
        let files = std::fs::read_dir(logs.path())?.collect::<std::io::Result<Vec<_>>>()?;
        assert_eq!(files.len(), 1, "{filter}: {files:?}");
        let log = std::fs::read_to_string(files[0].path())?;
        // `start` opens the file before any event, so the line, not the file, shows the target.
        assert!(
            log.lines()
                .any(|l| l.contains("laura::hook") && l.contains("a hook outside a workspace")),
            "{filter}: {log}"
        );
    }
    Ok(())
}

#[test]
fn laura_log_holds_no_markdown_link() -> Result<()> {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let logs = home.path().join("logs");
    std::fs::write(
        home.path().join("doc.md"),
        "[docs](https://example.test/?token=SECRET-TOKEN-123)\n",
    )?;
    // The shell renders the file through the workspace, then marks the reply with `done`.
    let mark = if cfg!(windows) {
        "type nul > done"
    } else {
        ": > done"
    };
    // No quotes: cmd.exe reads Rust's escaped quotes as text.
    let script = format!("{} open doc.md && {mark}", env!("CARGO_BIN_EXE_laura"));
    let child = laura_web(
        home.path(),
        &[
            ("LAURA_LOG", "debug".as_ref()),
            ("LAURA_LOG_DIR", logs.as_os_str()),
        ],
        Some(&script),
    )?;
    let start = Instant::now();
    while !home.path().join("done").exists() {
        assert!(
            start.elapsed() < common::DEADLINE,
            "laura open didn't reply"
        );
        thread::sleep(Duration::from_millis(20));
    }
    child.stop()?;
    for f in std::fs::read_dir(&logs)? {
        let path = f?.path();
        let log = std::fs::read_to_string(&path)?;
        assert!(!log.contains("SECRET-TOKEN-123"), "{path:?}: {log}");
    }
    Ok(())
}

/// The agent answers in the chat: `laura say` is no longer a command.
#[test]
fn laura_say_is_no_command() -> Result<()> {
    Command::cargo_bin("laura")?
        .args(["say", "hi"])
        .env_remove("LAURA_TAB")
        .assert()
        .code(2)
        .stderr(predicates::str::contains("unexpected argument 'say' found"));
    Ok(())
}

#[test]
fn laura_log_1_writes_the_info_events() -> Result<()> {
    let logs = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    Command::cargo_bin("laura")?
        .args(["focus", "1"])
        .env_remove("LAURA_TAB")
        .env("LAURA_LOG", "1")
        .env("LAURA_LOG_DIR", logs.path())
        .assert()
        .code(1);
    let mut files = std::fs::read_dir(logs.path())?.collect::<std::io::Result<Vec<_>>>()?;
    assert_eq!(files.len(), 1, "{files:?}");
    let log = std::fs::read_to_string(files.remove(0).path())?;
    assert!(log.contains("Laura started"), "{log}");
    Ok(())
}

#[test]
fn a_laura_log_that_names_no_laura_event_shows_an_error() -> Result<()> {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let logs = home.path().join("logs");
    Command::cargo_bin("laura")?
        .args(["focus", "1"])
        .env_remove("LAURA_TAB")
        .env("LAURA_LOG", "verbose")
        .env("LAURA_LOG_DIR", &logs)
        .assert()
        .code(1)
        .stderr(predicates::str::contains(
            "LAURA_LOG: \"verbose\" names no level and no Laura event",
        ));
    assert!(!logs.exists(), "{logs:?}");
    Ok(())
}

#[test]
fn laura_deletes_its_log_files_after_7_days() -> Result<()> {
    let logs = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let eight_days_ago = std::time::SystemTime::now() - Duration::from_secs(8 * 24 * 60 * 60);
    for name in ["laura-1.log", "chrome-1-0.log", "notes.log", "laura-2.log"] {
        let f = std::fs::File::create(logs.path().join(name))?;
        if name != "laura-2.log" {
            f.set_modified(eight_days_ago)?;
        }
    }
    Command::cargo_bin("laura")?
        .args(["focus", "1"])
        .env_remove("LAURA_TAB")
        .env("LAURA_LOG", "debug")
        .env("LAURA_LOG_DIR", logs.path())
        .assert()
        .code(1);
    let mut left: Vec<String> = std::fs::read_dir(logs.path())?
        .map(|e| Ok(e?.file_name().to_string_lossy().into_owned()))
        .collect::<std::io::Result<_>>()?;
    left.sort();
    // `laura-2.log`, `notes.log`, and the new `laura-<pid>.log`.
    assert_eq!(left.len(), 3, "{left:?}");
    assert!(
        left.contains(&"laura-2.log".into()) && left.contains(&"notes.log".into()),
        "{left:?}"
    );
    Ok(())
}

/// Claude Code reads a `PermissionRequest` hook's output and exit code as an answer, so `laura
/// hook` prints nothing and exits 0 outside a workspace, on a workspace that is gone, and on input
/// it can't read.
#[test]
fn laura_hook_prints_nothing_and_exits_zero() -> Result<()> {
    let event = r#"{"hook_event_name":"PermissionRequest","session_id":"s"}"#;
    for (tab, stdin) in [
        (None, event),
        (None, "not json"),
        (Some("laura-test-gone.sock"), event),
        (Some("laura-test-gone.sock"), "not json"),
    ] {
        let mut cmd = Command::cargo_bin("laura")?;
        cmd.arg("hook").env_remove("LAURA_TAB").write_stdin(stdin);
        if let Some(tab) = tab {
            cmd.env("LAURA_TAB", tab);
        }
        cmd.assert().success().stdout("");
    }
    Ok(())
}

/// An installed `laura` older than `laura hook` exits 2, which Claude Code reads as "deny" on a
/// permission prompt and as "block" on `Stop`: each of the plugin's hooks exits 0 anyway.
#[cfg(unix)]
#[test]
fn the_plugins_hooks_exit_zero_with_an_old_laura() -> Result<()> {
    let hooks = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/plugins/laura/hooks/hooks.json"
    ))?;
    let hooks: serde_json::Value = serde_json::from_str(&hooks)?;
    let commands: Vec<&str> = hooks["hooks"]
        .as_object()
        .expect("hooks.json has a hooks object")
        .values()
        .flat_map(|groups| groups.as_array().expect("each event lists its groups"))
        .flat_map(|group| {
            group["hooks"]
                .as_array()
                .expect("each group lists its hooks")
        })
        .map(|hook| hook["command"].as_str().expect("each hook is a command"))
        .collect();
    assert!(!commands.is_empty());

    let bin = tempfile::tempdir()?;
    common::write_script(&bin.path().join("laura"), "#!/bin/sh\nexit 2\n");
    let path = format!("{}:{}", bin.path().display(), std::env::var("PATH")?);
    for command in commands {
        let out = std::process::Command::new("sh")
            .args(["-c", command])
            .env("PATH", &path)
            .stdin(Stdio::null())
            .output()?;
        assert!(out.status.success(), "{command}: {:?}", out.status);
        assert!(out.stdout.is_empty(), "{command}: {:?}", out.stdout);
    }
    Ok(())
}
