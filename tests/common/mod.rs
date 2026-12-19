//! Shared by the integration tests.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a client, a fake or a screen may take. Every step spawns processes (`laura`, `cmd.exe`
/// in a ConPTY, a fake's `ping` retry), and on a loaded Windows host many tests doing so at once
/// take up to ~9 s; a hang still fails, just later.
pub const DEADLINE: Duration = Duration::from_secs(30);

/// A test's error: `?` panics at the failed step, so each record that prints on a panic (the
/// log files, `Client`, `NetLog`, the rig's last frames) also prints for an `Err`.
#[derive(Debug)]
pub enum Fail {}

impl<E: std::fmt::Display> From<E> for Fail {
    #[track_caller]
    fn from(e: E) -> Fail {
        panic!("{e:#}")
    }
}

#[allow(dead_code)] // only the crates that print records use it
pub type Result<T = (), E = Fail> = std::result::Result<T, E>;

/// This test process's log folder: Laura's children write their logs and their stderr here, and
/// Laura's browser its own log. Below the target dir, so CI keeps it (`target/tmp/logs`).
#[allow(dead_code)] // only the crates that start Laura's log call it
pub fn log_dir() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("logs")
        .join(format!(
            "{}-{}",
            env!("CARGO_CRATE_NAME"),
            std::process::id()
        ))
}

/// Turns on Laura's log for this test process and every child, once: Laura's events in this
/// process go to the test's output, and each child's to `log_dir`. A panic prints each file in
/// `log_dir` before the panic's message. nextest shows a test's output only when the test fails.
#[allow(dead_code)] // only the crates with an `isolate_home` call it
pub fn trace() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = log_dir();
        // SAFETY: once per binary, as `isolate_home`; std's env lock serializes it with std's own
        // readers (`Command` spawn, `env::var`).
        unsafe {
            if std::env::var_os("LAURA_LOG").is_none() {
                std::env::set_var("LAURA_LOG", "laura=trace,laura::hook=trace");
            }
            std::env::set_var("LAURA_LOG_DIR", &dir);
        }
        let _ = tracing_subscriber::fmt()
            .with_test_writer()
            .with_env_filter(tracing_subscriber::EnvFilter::from_env("LAURA_LOG"))
            .with_thread_names(true)
            .try_init();
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            print_logs(&dir);
            default(info);
        }));
    });
}

/// The most lines of a file that `print_logs` prints: CI keeps the whole file.
const LOG_TAIL: usize = 300;

/// Each file in `dir`, its last `LOG_TAIL` lines, once per process: the first panic's. No
/// folder: Chrome's network logs (`net/`) run to megabytes, and CI keeps them.
fn print_logs(dir: &Path) {
    static PRINTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if PRINTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    for f in files {
        let text = String::from_utf8_lossy(&std::fs::read(&f).unwrap_or_default()).into_owned();
        let lines: Vec<&str> = text.lines().collect();
        let from = lines.len().saturating_sub(LOG_TAIL);
        eprintln!(
            "──── {} (the last {} of {} lines) ────\n{}",
            f.display(),
            lines.len() - from,
            lines.len(),
            lines[from..].join("\n")
        );
    }
}

/// Puts a fake's script at `path` unless the same script is there. Each test process writes its
/// fakes, and rewriting a script that another process runs fails with ETXTBSY on Linux.
#[allow(dead_code)] // only the crates with a fake call it
pub fn write_script(path: &Path, body: &str) {
    if std::fs::read_to_string(path).is_ok_and(|s| s == body) {
        return;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, body).expect("the target dir is writable");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
            .expect("the script was just written");
    }
    // A rename puts a new file in place, so a running copy keeps the old one. Windows can't
    // replace a running script: then another process put the same one there first.
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        assert!(
            std::fs::read_to_string(path).is_ok_and(|s| s == body),
            "{}: {e}",
            path.display()
        );
    }
}
