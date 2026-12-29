//! The files below the folder Laura started in that the pane selector lists: the files git tracks
//! or would add, else each file below the folder without a hidden name ([`hidden`]). The walk, the
//! folder browser and the file route skip a hidden name; git's list keeps a tracked one, such as
//! `.gitignore`.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::gitdiff;

/// shortcut: a bigger folder lists only its first 50,000 files by name, folder by folder; page the
/// list when a user needs more.
const MOST: usize = 50_000;

/// A name that Laura does not list, walk or serve: `.git`, `.env`, `.cache`.
pub(crate) fn hidden(name: &str) -> bool {
    name.starts_with('.')
}

/// The folder's files, from `root`, with `/` between names. The walk, and the check of git's files
/// on disk, end early once `stop` is set.
pub(crate) fn list(root: &Path, stop: &AtomicBool) -> Vec<String> {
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

/// The files below `root` without git, but no [`hidden`] name. Does not enter a link to a folder,
/// which could loop; `list` drops the link. Ends at the next folder once `stop` is set.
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
            if hidden(&name) {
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
