//! A view's socket and the PTY's buffers: a stalled or late view never blocks the shell, and a
//! view that reads too late closes.

use super::*;

#[test]
fn a_stalled_view_never_blocks_the_shell() -> Result<()> {
    let rig = Rig::new()?;
    let (_, stalled) = rig.tab.pty.subscribe();
    let (_, counter) = rig.tab.pty.subscribe();
    // Each keystroke echoes as its own chunk; type until the reader has sent well past the bound.
    let (mut chunks, start) = (0, Instant::now());
    while chunks < 400 {
        assert!(start.elapsed() < common::DEADLINE, "only {chunks} chunks");
        rig.tab.pty.write(b"x")?;
        thread::sleep(Duration::from_millis(2));
        chunks += counter.try_iter().count();
    }
    rig.tab.pty.write(b"\recho stallmark\r")?;
    let start = Instant::now();
    while !rig
        .tab
        .pty
        .with_screen(|s| s.contents())
        .contains("stallmark")
    {
        assert!(start.elapsed() < common::DEADLINE, "the shell stalled");
        thread::sleep(Duration::from_millis(10));
    }
    let mut left = 0;
    loop {
        match stalled.try_recv() {
            Ok(_) => left += 1,
            Err(mpsc::TryRecvError::Disconnected) => break,
            Err(mpsc::TryRecvError::Empty) => panic!("the stalled view is still subscribed"),
        }
    }
    assert!(left <= 256, "{left}");
    Ok(())
}

/// Runs `seq 1 n` while the view doesn't read, then reads the view until the done mark or the
/// close: the text that came, and whether the view closed. The pump sleeps 2 ms: the shell's
/// subscription holds 256 chunks, so a slower pump would drop the view for a full subscription.
#[cfg(unix)]
fn read_late(n: u32) -> Result<(String, bool)> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    rig.until(&mut ws, "replay", |f| matches!(f, Frame::Bytes(0, _)));
    // `echo;`: the prompt can come after the echoed command, so `1` starts a line of its own.
    // `-f`: macOS's `seq` writes 1000000 as `1e+06`. `se''qdone` keeps the echoed command from
    // matching.
    rig.tab
        .pty
        .write(format!("echo; seq -f %.0f 1 {n}; echo se''qdone\r").as_bytes())?;
    let start = Instant::now();
    while !rig
        .tab
        .pty
        .with_screen(|s| s.contents())
        .contains("seqdone")
    {
        assert!(start.elapsed() < common::DEADLINE, "seq didn't finish");
        rig.pump();
        thread::sleep(Duration::from_millis(2));
    }
    let mut out = Vec::new();
    let text = |out: &[u8]| String::from_utf8_lossy(out).into_owned();
    // A chunk is at most 4 KB, so the mark is in the last chunk's bytes.
    while !out.windows(7).rev().take(4200).any(|w| w == b"seqdone") {
        assert!(
            start.elapsed() < common::DEADLINE,
            "the view got no done mark"
        );
        rig.pump();
        while let Some(f) = rig.read(&mut ws) {
            match f {
                Frame::Bytes(0, b) => out.extend(b),
                Frame::Closed => return Ok((text(&out), true)),
                _ => {}
            }
        }
    }
    Ok((text(&out), false))
}

/// The count of `text`'s lines that are 1, 2, 3… in order, else where they stop, with the lines
/// around it and the lines that aren't numbers.
#[cfg(unix)]
fn count_in_order(text: &str) -> Result<usize, String> {
    // macOS's tty can write `\r\r\n`.
    let lines: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    let nums: Vec<u32> = lines.iter().filter_map(|l| l.parse().ok()).collect();
    let Some(gap) = nums.iter().zip(1..).position(|(n, i)| *n != i) else {
        return Ok(nums.len());
    };
    let near = &nums[gap.saturating_sub(3)..(gap + 3).min(nums.len())];
    let other: Vec<&&str> = lines.iter().filter(|l| l.parse::<u32>().is_err()).collect();
    Err(format!(
        "{} numbers, a gap at {gap}: {near:?}; not numbers: {other:?}",
        nums.len()
    ))
}

/// A view that stops reading fills its socket; Laura holds the frames and the view gets them all.
// ConPTY repaints the screen, not the shell's bytes, so cmd's lines don't come in order. The size
// sits between Linux's loopback sockets (~2.5 MB) and those plus the view's queue; other Unixes
// size their sockets and PTY chunks apart.
#[cfg(target_os = "linux")]
#[test]
fn a_view_that_reads_late_gets_every_line_in_order() -> Result<()> {
    let n = 450_000; // ~3.1 MB
    let (text, closed) = read_late(n)?;
    assert!(!closed, "the view closed: {:?}", count_in_order(&text));
    assert_eq!(count_in_order(&text), Ok(n as usize));
    Ok(())
}

/// A view that reads too late fills Laura's queue: Laura closes the view, and the lines that came
/// are in order.
#[cfg(unix)]
#[test]
fn a_view_that_reads_too_late_closes() -> Result<()> {
    // ~15 MB: past the view's sockets and its queue of 1,024 frames of at most 4 KB, also on macOS.
    let (mut text, closed) = read_late(2_000_000)?;
    assert!(closed, "{:?}", count_in_order(&text));
    // The close can cut the last line.
    text.truncate(text.rfind('\n').unwrap_or(0));
    assert!(count_in_order(&text).is_ok(), "{:?}", count_in_order(&text));
    Ok(())
}
