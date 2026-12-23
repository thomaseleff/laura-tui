//! Feat #15: `laura highlight <start> <end>` sets a panel's 0-based highlight range and centers the
//! span in the viewport. State through the real seam (binary → socket → `Tab::drain`), no pixels.

mod common;

use std::io::Write;
use std::process::Output;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use assert_cmd::Command;
use laura::{Rect, Tab};

fn spawn_tab() -> Result<Tab> {
    let cmd = portable_pty::CommandBuilder::new(if cfg!(windows) { "cmd.exe" } else { "/bin/sh" });
    Tab::spawn(cmd, 24, 80)
}

fn area() -> Rect {
    Rect::new(0, 0, 120, 40)
}

/// Run `laura <args>` against a real tab, draining (and replying) until it exits; return trimmed stdout.
fn drive(tab: &mut Tab, args: &[&str]) -> String {
    let out = run(tab, args);
    assert!(
        out.status.success(),
        "laura {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// [`drive`]'s output, whatever the exit code.
fn run(tab: &mut Tab, args: &[&str]) -> Output {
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
    out
}

#[test]
fn highlight_sets_range_and_anchor() -> Result<()> {
    // 10-line file so clamps have room.
    let mut f = tempfile::Builder::new().suffix(".txt").tempfile()?;
    for i in 1..=10 {
        writeln!(f, "line {i}")?;
    }
    let p = f.path().to_str().unwrap().to_string();

    let mut tab = spawn_tab()?;
    let id: u64 = drive(&mut tab, &["open", &p, "--no-focus"]).parse()?;
    let id_s = id.to_string();

    // 1-based 3..=5 → 0-based (2, 4); cursor anchors on lo.
    drive(&mut tab, &["highlight", "3", "5", "--pane", &id_s]);
    let panel = &tab.panels[&id];
    assert_eq!(panel.highlight, Some((2, 4)));
    assert_eq!(panel.cursor, 2);

    // Fully out-of-range clamps to the last line.
    drive(&mut tab, &["highlight", "999", "--pane", &id_s]);
    assert_eq!(tab.panels[&id].highlight, Some((9, 9)));

    // Single-line form: end defaults to start.
    drive(&mut tab, &["highlight", "2", "--pane", &id_s]);
    assert_eq!(tab.panels[&id].highlight, Some((1, 1)));
    Ok(())
}

/// A fresh highlight centers its span in the viewport (short passage), and top-anchors it when the
/// passage is taller than the pane — asserted through the public `scroll_offset` seam.
#[test]
fn highlight_centers_then_top_anchors() -> Result<()> {
    let mut f = tempfile::Builder::new().suffix(".txt").tempfile()?;
    for i in 1..=100 {
        writeln!(f, "line {i}")?;
    }
    let p = f.path().to_str().unwrap().to_string();

    let mut tab = spawn_tab()?;
    let id: u64 = drive(&mut tab, &["open", &p, "--no-focus"]).parse()?;

    // Short span (1-based 40..=52 → rows 39..=51, height 13) in a 20-row viewport: centered, so
    // ~3 rows of context sit above the span's first row (margin = (20-13)/2 = 3).
    drive(
        &mut tab,
        &["highlight", "40", "52", "--pane", &id.to_string()],
    );
    let panel = &tab.panels[&id];
    let layout = panel.layout(80);
    assert_eq!(panel.scroll_offset(&layout, 20), 36);
    // Centers once: the next frame keeps the view (no snap).
    assert_eq!(panel.scroll_offset(&layout, 20), 36);

    // Span taller than the 8-row viewport: margin saturates to 0, top-anchored at the first row.
    drive(
        &mut tab,
        &["highlight", "40", "60", "--pane", &id.to_string()],
    );
    let panel = &tab.panels[&id];
    assert_eq!(panel.scroll_offset(&panel.layout(80), 8), 39);
    assert_eq!(panel.scroll_offset(&panel.layout(80), 8), 39);
    Ok(())
}

/// `highlight` then `highlight --off` before the next frame keeps the view: the view only follows
/// the cursor to the bottom row, and doesn't center the cleared span.
#[test]
fn highlight_cleared_before_frame_keeps_view() -> Result<()> {
    let mut f = tempfile::Builder::new().suffix(".txt").tempfile()?;
    for i in 1..=100 {
        writeln!(f, "line {i}")?;
    }
    let p = f.path().to_str().unwrap().to_string();

    let mut tab = spawn_tab()?;
    let id = drive(&mut tab, &["open", &p, "--no-focus"]);
    let id_n: u64 = id.parse()?;
    drive(&mut tab, &["highlight", "60", "--pane", &id]);
    drive(&mut tab, &["highlight", "--off", "--pane", &id]);
    let panel = &tab.panels[&id_n];
    assert_eq!(panel.scroll_offset(&panel.layout(80), 20), 40);
    Ok(())
}

/// `highlight --off` clears a set highlight through the CLI seam; a second `--off` is a harmless no-op.
#[test]
fn highlight_off_clears() -> Result<()> {
    let mut f = tempfile::Builder::new().suffix(".txt").tempfile()?;
    for i in 1..=10 {
        writeln!(f, "line {i}")?;
    }
    let p = f.path().to_str().unwrap().to_string();

    let mut tab = spawn_tab()?;
    let id: u64 = drive(&mut tab, &["open", &p, "--no-focus"]).parse()?;
    let id_s = id.to_string();

    drive(&mut tab, &["highlight", "3", "5", "--pane", &id_s]);
    assert_eq!(tab.panels[&id].highlight, Some((2, 4)));

    drive(&mut tab, &["highlight", "--off", "--pane", &id_s]);
    assert_eq!(tab.panels[&id].highlight, None);

    // Idempotent: clearing an already-clear pane stays cleared.
    drive(&mut tab, &["highlight", "--off", "--pane", &id_s]);
    assert_eq!(tab.panels[&id].highlight, None);
    Ok(())
}

/// `open --highlight <start> <end>` paints the new panel already pointed-at: same panel state as the
/// standalone verb, proving the shared `set_highlight` fires on open (open-and-point in one call).
#[test]
fn open_highlight_points_on_open() -> Result<()> {
    let mut f = tempfile::Builder::new().suffix(".txt").tempfile()?;
    for i in 1..=10 {
        writeln!(f, "line {i}")?;
    }
    let p = f.path().to_str().unwrap().to_string();

    let mut tab = spawn_tab()?;
    let id: u64 = drive(
        &mut tab,
        &["open", &p, "--no-focus", "--highlight", "3", "5"],
    )
    .parse()?;
    let panel = &tab.panels[&id];
    assert_eq!(panel.highlight, Some((2, 4)));
    assert_eq!(panel.cursor, 2);

    // Single-line form: end defaults to start.
    let id2: u64 = drive(&mut tab, &["open", &p, "--no-focus", "--highlight", "2"]).parse()?;
    assert_eq!(tab.panels[&id2].highlight, Some((1, 1)));
    Ok(())
}

/// A markdown file with a blank line 2, a paragraph on 3 and 4, a reference definition on 6, and
/// its last block on 8.
const BLOCKS: &str = "one\n\ntwo\nmore\n\n[x]: y\n\nend\n";

/// #407: lines that belong to no block return an error, and leave the highlight, the cursor and the
/// journal as they were. A range loses such lines at both ends.
#[test]
fn a_highlight_that_shows_nothing_is_an_error() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let md = dir.path().join("doc.md");
    std::fs::write(&md, BLOCKS)?;
    let md = md.to_str().unwrap();
    let mut tab = spawn_tab()?;
    let session = format!("highlight-nothing-{}", std::process::id());
    let ready = drive(&mut tab, &["ready", "--session", &session]);
    let ready: serde_json::Value = serde_json::from_str(&ready)?;
    let journal = ready["journal"].as_str().expect("the journal").to_string();
    let highlights = || -> Result<usize> {
        let text = std::fs::read_to_string(&journal)?;
        Ok(text.matches(r#""type":"highlight""#).count())
    };

    // A blank line opens the pane with no highlight, and warns.
    let out = run(&mut tab, &["open", md, "--no-focus", "--highlight", "2"]);
    assert!(out.status.success());
    let nothing =
        |lines: &str| format!("pane #1 shows nothing on {lines}: highlight a line of a block");
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(err.contains(&nothing("line 2")), "{err}");
    assert_eq!(tab.panels[&1].highlight, None);
    assert_eq!(
        highlights()?,
        0,
        "a highlight that never showed is in the journal"
    );

    // From a blank line into the paragraph, and past it: the paragraph's rows alone.
    drive(&mut tab, &["highlight", "2", "6", "--pane", "1"]);
    let lit = (tab.panels[&1].highlight, tab.panels[&1].cursor);
    assert_eq!(tab.panels[&1].highlight_lines(), Some([3, 4]));
    assert_eq!(lit.0.map(|(lo, _)| lo), Some(lit.1), "the cursor's row");
    assert_eq!(highlights()?, 1);

    for (args, lines) in [
        (&["highlight", "2", "--pane", "1"][..], "line 2"),
        (&["highlight", "6", "--pane", "1"], "line 6"),
        (&["highlight", "7", "5", "--pane", "1"], "lines 5–7"),
    ] {
        let out = run(&mut tab, args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(err.contains(&nothing(lines)), "{err}");
        assert_eq!((tab.panels[&1].highlight, tab.panels[&1].cursor), lit);
    }
    assert_eq!(highlights()?, 1);

    // A code file highlights a blank line.
    let rs = dir.path().join("a.rs");
    std::fs::write(&rs, "fn a() {}\n\nfn b() {}\n")?;
    let out = run(
        &mut tab,
        &["open", rs.to_str().unwrap(), "--highlight", "2"],
    );
    assert!(out.status.success());
    assert_eq!(tab.panels[&2].highlight, Some((1, 1)));
    assert_eq!(highlights()?, 2);
    Ok(())
}

/// #407: a reload that leaves the highlight on no block clears it, or Laura would dim every block.
#[test]
fn a_reload_that_empties_the_highlight_clears_it() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let md = dir.path().join("doc.md");
    std::fs::write(&md, BLOCKS)?;
    let mut tab = spawn_tab()?;
    drive(
        &mut tab,
        &["open", md.to_str().unwrap(), "--highlight", "3"],
    );
    let panel = tab.panels.get_mut(&1).expect("the pane");
    assert_eq!(panel.highlight_lines(), Some([3, 4]));
    std::fs::write(&md, "one\n\n\n\nend, below three blank lines\n")?;
    assert!(panel.reload_if_changed());
    assert_eq!(panel.highlight, None);

    // Also when the file then shows no block at all.
    panel.set_highlight(1, 1)?;
    std::fs::write(&md, "\n\n\n")?;
    assert!(panel.reload_if_changed());
    assert_eq!(panel.highlight, None);
    Ok(())
}

/// The final review of PR 413: markdown that shows nothing returns the error for each line, on open
/// too, and a code file with only blank lines still highlights one.
#[test]
fn a_highlight_on_markdown_that_shows_nothing_is_an_error() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut tab = spawn_tab()?;
    for (id, text) in [(1, "\n\n\n"), (2, "[x]: y\n[z]: w\n")] {
        let md = dir.path().join(format!("{id}.md"));
        std::fs::write(&md, text)?;
        let md = md.to_str().unwrap();
        let nothing = format!("pane #{id} shows nothing on line 2: highlight a line of a block");
        let out = run(&mut tab, &["open", md, "--no-focus", "--highlight", "2"]);
        assert!(out.status.success());
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(err.contains(&nothing), "{err}");
        let out = run(&mut tab, &["highlight", "2", "--pane", &id.to_string()]);
        assert_eq!(out.status.code(), Some(1), "{text:?}");
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(err.contains(&nothing), "{err}");
        assert_eq!(tab.panels[&id].highlight, None);
    }
    let rs = dir.path().join("a.rs");
    std::fs::write(&rs, "\n\n\n")?;
    drive(
        &mut tab,
        &["open", rs.to_str().unwrap(), "--highlight", "2"],
    );
    assert_eq!(tab.panels[&3].highlight, Some((1, 1)));
    Ok(())
}

/// A code block hides its fences: the opening one highlights the first code line, and the closing one
/// the last. The fences of an empty code block show nothing.
#[test]
fn a_fence_highlights_the_code_beside_it() -> Result<()> {
    // A blank line, text, and the end of the file below a closing fence.
    let text =
        "text above\n```\na\nb\n```\n\n```\nc\nd\n```\ntext below\n\n```\n```\n\n```\ne\nf\n```\n";
    let dir = tempfile::tempdir()?;
    let md = dir.path().join("doc.md");
    std::fs::write(&md, text)?;
    let mut tab = spawn_tab()?;
    drive(&mut tab, &["open", md.to_str().unwrap()]);
    for (args, lines) in [
        (&["2"][..], [3, 3]),
        (&["5"], [4, 4]),
        (&["5", "6"], [4, 4]),
        (&["6", "7"], [8, 8]),
        (&["10"], [9, 9]),
        (&["16"], [17, 17]),
        (&["19"], [18, 18]),
        (&["2", "5"], [3, 4]),
        (&["1", "2"], [1, 3]),
        (&["10", "11"], [9, 11]),
        (&["5", "7"], [4, 8]),
        (&["5", "10"], [4, 9]),
        (&["99"], [18, 18]),
    ] {
        let args = [&["highlight"][..], args, &["--pane", "1"]].concat();
        drive(&mut tab, &args);
        assert_eq!(tab.panels[&1].highlight_lines(), Some(lines), "{args:?}");
    }
    for args in [&["13"][..], &["14"], &["12", "15"]] {
        let args = [&["highlight"][..], args, &["--pane", "1"]].concat();
        let out = run(&mut tab, &args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert_eq!(tab.panels[&1].highlight_lines(), Some([18, 18]), "{args:?}");
    }
    Ok(())
}
