//! Laura's log (#313): with `LAURA_LOG` set, Laura writes its events at each socket and process
//! boundary to `laura-<pid>.log`, in `LAURA_LOG_DIR` or else in Laura's folder's `logs`. Laura
//! never writes the log to stderr, so the TUI's screen and the CLI's output stay as they are. With
//! no `LAURA_LOG`, Laura logs nothing and creates no folder. `laura hook` writes its file only when
//! `LAURA_LOG` names `laura::hook`. `docs/cli.md#logs` says what each level holds.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::{EnvFilter, Layer, layer::SubscriberExt, util::SubscriberInitExt};

/// The folder of Laura's log, when `LAURA_LOG` turns the log on.
pub(crate) fn dir() -> Option<PathBuf> {
    std::env::var_os("LAURA_LOG").filter(|v| !v.is_empty())?;
    let dir = std::env::var_os("LAURA_LOG_DIR").filter(|v| !v.is_empty());
    Some(dir.map_or_else(|| crate::platform::data_dir().join("logs"), PathBuf::from))
}

/// Start Laura's log, when `LAURA_LOG` is set and, with `only`, names that target. A log that
/// Laura can't start prints one line on stderr, and Laura goes on.
pub fn init(only: Option<&str>) {
    let Some(dir) = dir() else {
        return;
    };
    // Before `filter`, so a process that stays quiet prints no line for a bad filter either.
    if only.is_some_and(|t| !names(&std::env::var("LAURA_LOG").unwrap_or_default(), t)) {
        return;
    }
    if let Err(e) = start(&dir) {
        eprintln!("laura: no log in {}: {e:#}", dir.display());
    }
}

/// Start a thread named `name`, so each of its events names it.
pub fn spawn<F, T>(name: &str, f: F) -> std::thread::JoinHandle<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    std::thread::Builder::new()
        .name(name.to_string())
        .spawn(f)
        .expect("the OS starts a thread, as std::thread::spawn expects")
}

/// The tab socket's accepted connection; each accept leaves an event, named by the listener's
/// thread, and an accept error leaves one and `None`. The tab socket's reader can wait on a client
/// with no limit, so its accept is at `debug`.
pub(crate) fn accepted<S>(r: std::io::Result<S>) -> Option<S> {
    r.inspect(|_| tracing::debug!("accepted a connection"))
        .inspect_err(accept_failed)
        .ok()
}

/// An HTTP listener's accepted connection, as `accepted` (`main` for the Laura server, its
/// process's only listener) but at `trace`: `http::peek_head` writes the connection's `debug` line
/// within 5 s, so a port check (`http::answers`) writes none.
pub(crate) fn accepted_http<S>(r: std::io::Result<S>) -> Option<S> {
    r.inspect(|_| tracing::trace!("accepted a connection"))
        .inspect_err(accept_failed)
        .ok()
}

fn accept_failed(e: &std::io::Error) {
    tracing::warn!(error = %e, "accept failed");
}

/// How long Laura keeps its log files, so the log folder doesn't grow without a limit.
const KEEP: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Delete Laura's and Chrome's log files in `dir` older than `KEEP`. Other files stay: the user's
/// `LAURA_LOG_DIR` can hold them.
fn prune(dir: &Path) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!(error = %e, "Laura can't delete its old log files");
            return;
        }
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        let ours =
            (name.starts_with("laura-") || name.starts_with("chrome-")) && name.ends_with(".log");
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > KEEP));
        if ours && old {
            // Another Laura can have deleted the file first.
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// The filter in `LAURA_LOG`. `1` means `info`, as Laura's other `=1` variables. A directive that
/// names no level and no Laura event is an error: the log would stay empty with no word why.
fn filter(value: &str) -> Result<EnvFilter> {
    let value = if value == "1" { "info" } else { value };
    for d in value.split(',').map(str::trim).filter(|d| !d.is_empty()) {
        let target = d.split(['=', '[']).next().unwrap_or_default();
        let level = d.parse::<tracing::level_filters::LevelFilter>().is_ok();
        if !(level || target.is_empty() || target.starts_with("laura")) {
            bail!("LAURA_LOG: {d:?} names no level and no Laura event");
        }
    }
    Ok(EnvFilter::try_new(value)?)
}

/// Whether `value` turns on `target`: the last directive whose target is `target` exactly decides,
/// as in `EnvFilter`, and its level is one that `tracing` reads and isn't off (`off`, `OFF`, `0`).
/// A directive with a span (`[…]`) doesn't count, as `target` has events outside any span. A bare
/// target reads as on, as `EnvFilter` takes it at every level.
fn names(value: &str, target: &str) -> bool {
    use tracing::level_filters::LevelFilter;
    value
        .split(',')
        .map(str::trim)
        .filter(|d| !d.contains('['))
        .rfind(|d| d.split('=').next() == Some(target))
        .is_some_and(|d| {
            let level = d.rsplit_once('=').map_or("", |(_, l)| l);
            level
                .parse::<LevelFilter>()
                .is_ok_and(|l| l != LevelFilter::OFF)
        })
}

fn start(dir: &Path) -> Result<()> {
    let filter = filter(&std::env::var("LAURA_LOG")?)?;
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("laura-{}.log", std::process::id()));
    let file = crate::platform::private_file()
        .create(true)
        .append(true)
        .open(path)?;
    let layer = tracing_subscriber::fmt::layer()
        .with_writer(Mutex::new(file))
        .with_ansi(false)
        .with_thread_names(true)
        .with_target(true)
        // Only Laura's own events: a library's span can quote a file's text (tui-markdown).
        .with_filter(filter_fn(|m| m.target().starts_with("laura")))
        .with_filter(filter);
    tracing_subscriber::registry()
        .with(layer)
        .try_init()
        .map_err(|e| anyhow!(e))?;
    // Only the verb or flag: the other arguments can hold a comment's text or a file's path.
    let verb = std::env::args().nth(1).unwrap_or_default();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), ?verb, "Laura started");
    prune(dir);
    Ok(())
}
