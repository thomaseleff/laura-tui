//! The `files` frame of the pane selector: a thread reads the folder's files each time the pane
//! selector opens, and the view gets them in the frame. [`crate::panel::files`] says which files.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use serde_json::json;

use crate::Tab;
use crate::panel::files::list;
use crate::tab::Overlay;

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
