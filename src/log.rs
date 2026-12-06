//! Laura's log (#313): with `LAURA_LOG` set, Laura writes its events at each socket and process
//! boundary to `laura-<pid>.log`, in `LAURA_LOG_DIR` or else in Laura's folder's `logs`. Laura
//! never writes the log to stderr, so the TUI's screen and the CLI's output stay as they are. With
//! no `LAURA_LOG`, Laura logs nothing and creates no folder.
//!
//! Levels: `debug` for each connection, process and view (open, close, the reason); `trace` for each
//! message (its kind and size, never its payload); `warn` for an error that ends a connection or a
//! thread.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Result, anyhow};
use tracing_subscriber::EnvFilter;

/// The folder of Laura's log, when `LAURA_LOG` turns the log on.
pub fn dir() -> Option<PathBuf> {
    std::env::var_os("LAURA_LOG").filter(|v| !v.is_empty())?;
    let dir = std::env::var_os("LAURA_LOG_DIR").filter(|v| !v.is_empty());
    Some(dir.map_or_else(|| crate::platform::data_dir().join("logs"), PathBuf::from))
}

/// Start Laura's log, when `LAURA_LOG` is set. A log that Laura can't start prints one line on
/// stderr, and Laura goes on.
pub fn init() {
    let Some(dir) = dir() else {
        return;
    };
    if let Err(e) = start(&dir) {
        eprintln!("laura: no log in {}: {e:#}", dir.display());
    }
}

/// Start a thread named `name`, so each of its events names it.
pub(crate) fn spawn<F, T>(name: &str, f: F) -> std::thread::JoinHandle<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    std::thread::Builder::new()
        .name(name.to_string())
        .spawn(f)
        .expect("the OS starts a thread, as std::thread::spawn expects")
}

/// A listener's accepted connection; an accept error leaves an event, and `None`.
pub(crate) fn accepted<S>(r: std::io::Result<S>) -> Option<S> {
    r.inspect_err(|e| tracing::warn!(error = %e, "accept failed"))
        .ok()
}

fn start(dir: &Path) -> Result<()> {
    let filter = EnvFilter::try_from_env("LAURA_LOG")?;
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("laura-{}.log", std::process::id()));
    let file = std::fs::File::options()
        .create(true)
        .append(true)
        .open(path)?;
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(Mutex::new(file))
        .with_ansi(false)
        .with_thread_names(true)
        .with_target(true)
        .try_init()
        .map_err(|e| anyhow!(e))?;
    // Only the verb or flag: the other arguments can hold a say's text or a file's path.
    let verb = std::env::args().nth(1).unwrap_or_default();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), ?verb, "Laura started");
    Ok(())
}
