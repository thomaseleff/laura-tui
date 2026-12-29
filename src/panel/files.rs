//! The files below the folder Laura started in that the pane selector lists: the files git tracks
//! or would add, else each file below the folder without a hidden name ([`hidden`]). After git's
//! files come the files below the paths that the `include_ignored` setting names, though git
//! ignores them, without hidden ones. The walk, the folder browser and the file route skip a hidden
//! name; git's list keeps a tracked one, such as `.gitignore`.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use serde_json::Value;

use crate::{gitdiff, settings};

/// shortcut: a bigger folder lists only its first 50,000 files by name, folder by folder; page the
/// list when a user needs more. The walk of an `include_ignored` path reads no `.gitignore` of a
/// repository inside it; read each nested repository's files when a parent folder's list fills
/// with build output.
const MOST: usize = 50_000;

/// A name that Laura does not list, walk or serve: `.git`, `.env`, `.cache`.
pub(crate) fn hidden(name: &str) -> bool {
    name.starts_with('.')
}

/// The folder's files, from `root`, with `/` between names. The walk, and the check of git's files
/// on disk, end early once `stop` is set.
pub(crate) fn list(root: &Path, stop: &AtomicBool) -> Vec<String> {
    let files = match gitdiff::ls_files(root).filter(|f| !f.is_empty()) {
        Some(mut git) => {
            git.sort_unstable();
            git.dedup(); // a file with a merge conflict, once per side
            let added = walk(root, &include_ignored(), &git, stop);
            git.extend(added);
            git
        }
        // git lists nothing in a folder that a repository ignores: walk it.
        None => walk(root, &[String::new()], &[], stop)
            .into_iter()
            .collect(),
    };
    // git lists a deleted tracked file, a submodule and a nested repository, and the walk a link to
    // a folder or a broken link: the pane selector lists only what `open_path` opens.
    files
        .into_iter()
        .take_while(|_| !stop.load(Relaxed))
        .filter(|f| root.join(f).is_file())
        .take(MOST)
        .collect()
}

/// The files below each of `starts` (`""` is `root`, a file is itself), without git, sorted and
/// each once, but no [`hidden`] name and none of `skip` (sorted). With `skip`'s files, the walk
/// stops at `MOST`; a skipped file does not count again. Does not enter a link to a folder, which
/// could loop; `list` drops the link. Ends at the next folder once `stop` is set.
fn walk(root: &Path, starts: &[String], skip: &[String], stop: &AtomicBool) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    // `(path, is_dir)`; a folder pushes its entries in reverse name order, so the walk takes the
    // paths in name order and `MOST` keeps the first ones. `symlink_metadata` does not follow a
    // link, as `DirEntry::file_type` below.
    let mut stack: Vec<(String, bool)> = starts
        .iter()
        .rev()
        .filter(|s| named(root, s))
        .filter_map(|s| Some((s.clone(), root.join(s).symlink_metadata().ok()?.is_dir())))
        .collect();
    while let Some((path, is_dir)) = stack.pop() {
        if !is_dir {
            if skip.binary_search(&path).is_err()
                && files.insert(path)
                && skip.len() + files.len() >= MOST
            {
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

/// Whether each part of `rel` is a name that its folder lists, as the folder spells it. On a disk
/// that ignores case (macOS, Windows), `Plans` opens `plans/`, and Windows opens `NUL`, `plans.` and
/// `PROGRA~1` too: the walk would list a file under a second name.
fn named(root: &Path, rel: &str) -> bool {
    let mut dir = root.to_path_buf();
    rel.split('/').filter(|p| !p.is_empty()).all(|part| {
        let found =
            std::fs::read_dir(&dir).is_ok_and(|r| r.flatten().any(|e| e.file_name() == part));
        dir.push(part);
        found
    })
}

/// The `include_ignored` setting's paths below the folder; `[]` for a value that is not a list.
fn include_ignored() -> Vec<String> {
    match settings::get("include_ignored") {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).filter_map(rel).collect(),
        _ => Vec::new(),
    }
}

/// An `include_ignored` entry as a path below the folder, with `/` between its parts, read the same
/// on each OS: `\` also splits parts, and `.` and empty parts drop. `None` for an entry that could
/// leave the folder or names a hidden part: a leading `/` or `\`, a `..`, a drive (`C:`) or an
/// NTFS stream (`a:b`).
fn rel(entry: &str) -> Option<String> {
    if entry.starts_with(['/', '\\']) {
        return None;
    }
    let mut parts = Vec::new();
    for p in entry.split(['/', '\\']) {
        match p {
            "" | "." => {}
            p if hidden(p) || p.contains(':') => return None,
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}
