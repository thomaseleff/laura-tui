//! The files in the workspace's folder that the pane selector lists: the files git tracks or would
//! add, else (also when git lists none) each file below the folder but the hidden ones. A thread
//! reads the list each time the pane selector opens, and the view gets it in a `files` frame.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use serde_json::json;

use crate::Tab;
use crate::gitdiff;
use crate::tab::Overlay;

/// shortcut: a bigger folder lists only its first 50,000 files by name, folder by folder; page the
/// list when a user needs more.
const MOST: usize = 50_000;

/// The folder's files, from `root`, with `/` between names. The walk, and the check of git's files
/// on disk, end early once `stop` is set.
fn list(root: &Path, stop: &AtomicBool) -> Vec<String> {
    // git lists nothing in a folder that a repository ignores: walk it.
    let mut files = gitdiff::ls_files(root)
        .filter(|f| !f.is_empty())
        .unwrap_or_else(|| walk(root, stop));
    // git lists a file with a merge conflict once per side.
    files.sort_unstable();
    files.dedup();
    // git lists a deleted tracked file, a submodule and a nested repository, and the walk a link to
    // a folder or a broken link: the pane selector lists only what `open_path` opens.
    files
        .into_iter()
        .take_while(|_| !stop.load(Relaxed))
        .filter(|f| root.join(f).is_file())
        .take(MOST)
        .collect()
}

/// The files below `root` without git, but no hidden name (`.git`, `.env`). Does not enter a link
/// to a folder, which could loop; `list` drops the link. Ends at the next folder once `stop` is set.
fn walk(root: &Path, stop: &AtomicBool) -> Vec<String> {
    let mut files = Vec::new();
    // `(path, is_dir)`; a folder pushes its entries in reverse name order, so the walk takes the
    // paths in name order and `MOST` keeps the first ones.
    let mut stack = vec![(String::new(), true)];
    while let Some((path, is_dir)) = stack.pop() {
        if !is_dir {
            files.push(path);
            if files.len() >= MOST {
                break;
            }
            continue;
        }
        if stop.load(Relaxed) {
            break;
        }
        let Ok(read) = std::fs::read_dir(root.join(&path)) else {
            continue;
        };
        let mut entries: Vec<_> = read.flatten().collect();
        entries.sort_by_key(|e| std::cmp::Reverse(e.file_name()));
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let child = if path.is_empty() {
                name
            } else {
                format!("{path}/{name}")
            };
            // `DirEntry::file_type` does not follow a link.
            if let Ok(t) = e.file_type() {
                stack.push((child, t.is_dir()));
            }
        }
    }
    files
}

/// The `files` frame while the pane selector is open, read again each time it opens.
#[derive(Default)]
pub(super) struct FolderFiles {
    frame: Option<Arc<str>>,
    pending: Option<Receiver<Arc<str>>>,
    /// Set when the pane selector closes, so a walk of a big folder does not run on.
    stop: Arc<AtomicBool>,
}

impl FolderFiles {
    /// The `files` frame, once the thread has read the list of `root`; `None` while `tab` shows no
    /// pane selector, or the thread still reads.
    pub(super) fn pick(&mut self, tab: &Tab, root: &Path) -> Option<&Arc<str>> {
        if tab.overlay() != Some(Overlay::Selector) {
            self.close();
            return None;
        }
        if self.frame.is_none() && self.pending.is_none() {
            let (tx, rx) = channel();
            let root = root.to_path_buf();
            let stop = self.stop.clone();
            crate::log::spawn("folder-files", move || {
                let frame = json!({"t": "files", "files": list(&root, &stop)}).to_string();
                // An error: the pane selector closed while the thread read.
                let _ = tx.send(frame.into());
            });
            self.pending = Some(rx);
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                Ok(f) => (self.frame, self.pending) = (Some(f), None),
                Err(TryRecvError::Disconnected) => {
                    tracing::warn!("the thread that reads the folder's files ended");
                    // An empty list, so the selector opens without a thread each turn.
                    self.frame = Some(json!({"t": "files", "files": []}).to_string().into());
                    self.pending = None;
                }
            }
        }
        self.frame.as_ref()
    }

    /// Stops a walk still running, and drops its receiver.
    pub(super) fn close(&mut self) {
        if self.frame.is_some() || self.pending.is_some() {
            self.stop.store(true, Relaxed);
            *self = FolderFiles::default();
        }
    }
}
