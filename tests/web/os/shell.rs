//! The shell's PTY in the web app: its size and reflow, pastes (ConPTY on Windows), and long
//! headers (`http.rs`).

use super::*;

/// The web app sizes the shell from its own type, and Laura clamps the size as it clamps `view`.
#[test]
fn a_shell_size_resizes_the_shell() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    rig.until(&mut ws, "layout", |f| f.is("layout"));
    for (sent, want) in [((50, 12), (12, 50)), ((0, 0), (5, 20))] {
        send(&mut ws, json!({"shell": {"cols": sent.0, "rows": sent.1}}));
        let start = Instant::now();
        while rig.tab.pty.with_screen(|s| s.size()) != want {
            assert!(
                start.elapsed() < common::DEADLINE,
                "never resized to {want:?}"
            );
            rig.pump();
            thread::sleep(Duration::from_millis(5));
        }
        // `laura layout` reports the shell's own rows, not its rect's.
        let report: Value = serde_json::from_str(&rig.drive(&["layout"]))?;
        assert_eq!(report["panes"][0]["visible_rows"], want.0, "{report}");
        // The child sees the size too.
        #[cfg(unix)]
        {
            rig.tab.pty.write(b"clear; stty size\r")?;
            rig.shell_shows(&format!("{} {}", want.0, want.1));
        }
    }
    Ok(())
}

/// Runs `script` in a 30-row shell, makes the shell 10 rows once the screen shows `ready`, and
/// returns the screen's trimmed lines once the screen shows `done`.
#[cfg(unix)]
fn shrink_during(script: &[u8], ready: &str, done: &str) -> Result<Vec<String>> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    rig.until(&mut ws, "layout", |f| f.is("layout"));
    let mut resize = |rig: &mut Rig, rows: u16| {
        send(&mut ws, json!({"shell": {"cols": 50, "rows": rows}}));
        let start = Instant::now();
        while rig.tab.pty.with_screen(|s| s.size()) != (rows, 50) {
            assert!(
                start.elapsed() < common::DEADLINE,
                "never resized to {rows}"
            );
            rig.pump();
            thread::sleep(Duration::from_millis(5));
        }
    };
    resize(&mut rig, 30);
    rig.tab.pty.write(script)?;
    rig.shell_shows(ready);
    resize(&mut rig, 10);
    rig.shell_shows(done);
    Ok(rig
        .tab
        .pty
        .with_screen(|s| s.contents())
        .lines()
        .map(|l| l.trim().to_owned())
        .collect())
}

/// A shorter shell scrolls its top rows into the scrollback, as xterm.js does, else a new view's
/// replay loses the last lines (#187). The shrink lands inside the child's unfinished escape code,
/// which must still end as a color, not as text.
#[cfg(unix)]
#[test]
fn a_shorter_shell_keeps_its_last_lines() -> Result<()> {
    // `'A''Z'` keeps the echoed command from matching `AZ`.
    let lines = shrink_during(
        b"clear; seq 40; printf 'A''Z\\033['; sleep 2; printf '31mB\\n'\r",
        "AZ",
        "AZB",
    )?;
    assert!(
        lines.iter().any(|l| l == "40") && lines.iter().any(|l| l == "33"),
        "lost the last lines: {lines:?}"
    );
    assert!(!lines.iter().any(|l| l == "12"), "kept the top: {lines:?}");
    assert!(
        lines.iter().any(|l| l == "AZB"),
        "broke the color: {lines:?}"
    );
    Ok(())
}

/// A shrink under a full-screen app keeps the main screen's last lines for when the app quits (#187).
#[cfg(unix)]
#[test]
fn a_shorter_shell_keeps_its_last_lines_under_a_full_screen_app() -> Result<()> {
    let lines = shrink_during(
        b"clear; seq 40; printf '\\033[?1049hAL''T'; sleep 2; printf '\\033[?1049lDO''NE\\n'\r",
        "ALT",
        "DONE",
    )?;
    assert!(
        lines.iter().any(|l| l == "40") && lines.iter().any(|l| l == "33"),
        "lost the last lines: {lines:?}"
    );
    assert!(!lines.iter().any(|l| l == "12"), "kept the top: {lines:?}");
    Ok(())
}

/// A reload's xterm takes the saved screen's size from the layout before the screen comes, else
/// rows past xterm's default 24 write over others.
#[test]
fn a_new_view_gets_the_shells_size_before_its_screen() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    rig.until(&mut ws, "layout", |f| f.is("layout"));
    send(&mut ws, json!({"shell": {"cols": 50, "rows": 12}}));
    let start = Instant::now();
    while rig.tab.pty.with_screen(|s| s.size()) != (12, 50) {
        assert!(start.elapsed() < common::DEADLINE, "never resized");
        rig.pump();
        thread::sleep(Duration::from_millis(5));
    }
    let mut reload = rig.connect();
    let first = rig.until(&mut reload, "layout or screen", |f| {
        f.is("layout") || matches!(f, Frame::Bytes(0, _))
    });
    assert_eq!(first.json()["shell"], json!({"cols": 50, "rows": 12}));
    Ok(())
}

/// The bytes a paste writes, read by `cat -v`; ConPTY reads the markers itself, so unix only.
#[cfg(unix)]
#[test]
fn a_paste_reaches_the_shell_bracketed() -> Result<()> {
    let mut rig = Rig::cat("cat -v")?;
    let mut ws = rig.connect();
    let acted = rig.act(&mut ws, json!({"act": "paste", "pane": 0, "text": "a\nb"}));
    assert_eq!(acted["ok"], true, "{acted}");
    rig.shell_shows("^[[201~");
    assert!(
        rig.tab
            .pty
            .with_screen(|s| s.contents())
            .contains("^[[200~")
    );
    Ok(())
}

#[test]
fn long_headers_still_get_the_page() -> Result<()> {
    let rig = Rig::new()?;
    let mut s = TcpStream::connect(("127.0.0.1", rig.port))?;
    let cookie = "c".repeat(20 * 1024);
    write!(
        s,
        "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nCookie: {cookie}\r\n\r\n"
    )?;
    let mut resp = String::new();
    s.read_to_string(&mut resp)?;
    assert!(
        resp.starts_with("HTTP/1.1 200"),
        "{}",
        &resp[..resp.len().min(200)]
    );
    assert!(resp.contains("Content-Security-Policy: default-src 'self'"));
    assert!(resp.contains(r#"<div id="ws""#));
    Ok(())
}
