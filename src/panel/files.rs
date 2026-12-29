//! The files below the folder Laura started in that the pane selector lists: the files git tracks
//! or would add, else each file below the folder without a hidden name ([`hidden`]). After git's
//! files come the files that git ignores below the paths that the `include_ignored` setting names,
//! without hidden ones, each under its own path below the folder. The walk, the folder browser and
//! the file route skip a hidden name; git's list keeps a tracked one, such as `.gitignore`.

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
            let added = ignored(root, &include_ignored(), git.len(), stop);
            git.extend(added);
            git
        }
        // git lists nothing in a folder that a repository ignores: walk it.
        None => walk(root, &[(String::new(), true)], 0, stop)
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

/// The files that git ignores below `starts`, from [`gitdiff::ls_ignored`]: a start at or below a
/// folder that git ignores walks the start, and an ignored path at or below a start walks or adds
/// the path. The walk never enters a folder that git lists files from, so no file is in both lists,
/// and git or the disk spells each one. `counted` files come before them.
fn ignored(root: &Path, starts: &[String], counted: usize, stop: &AtomicBool) -> BTreeSet<String> {
    let starts: Vec<(String, bool)> = starts.iter().filter_map(|s| real(root, s)).collect();
    if starts.is_empty() {
        return BTreeSet::new();
    }
    let mut walks = Vec::new();
    for entry in gitdiff::ls_ignored(root).unwrap_or_default() {
        let (path, is_dir) = match entry.strip_suffix('/') {
            Some(p) => (p, true),
            None => (entry.as_str(), false),
        };
        if path.split('/').any(hidden) {
            continue;
        }
        for start in &starts {
            if below(path, &start.0) {
                walks.push((path.to_string(), is_dir));
            } else if is_dir && below(&start.0, path) {
                walks.push(start.clone());
            }
        }
    }
    walks.sort_unstable();
    walks.dedup();
    walk(root, &walks, counted, stop)
}

/// Whether `path` is `folder` or below it; every path is below `""`.
fn below(path: &str, folder: &str) -> bool {
    folder.is_empty()
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// `start`'s real path below `root` (canonical), with `/` between its names, and whether it is a
/// folder. A link resolves, so a file keeps one name and the disk's spelling. `None` for a path
/// that is missing, outside `root` or hidden, such as a link to `..` or to `.cache`, or Windows'
/// `NUL`.
fn real(root: &Path, start: &str) -> Option<(String, bool)> {
    let path = root.join(start).canonicalize().ok()?;
    let names: Vec<&str> = (path.strip_prefix(root).ok()?.iter())
        .map(|n| n.to_str())
        .collect::<Option<_>>()?;
    (!names.iter().any(|n| hidden(n))).then(|| (names.join("/"), path.is_dir()))
}

/// The files below each of `starts` (`(path, is_dir)`; `""` is `root`, which is canonical),
/// sorted and each once, but no [`hidden`] name. With `counted` files before them, the walk stops
/// at `MOST`. Does not enter a link below a start, which could loop; `list` drops a link to a
/// folder. Ends at the next folder once `stop` is set.
fn walk(
    root: &Path,
    starts: &[(String, bool)],
    counted: usize,
    stop: &AtomicBool,
) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    // A folder pushes its entries in reverse name order, so the walk takes the paths in name order
    // and `MOST` keeps the first ones.
    let mut stack: Vec<(String, bool)> = starts.iter().rev().cloned().collect();
    while let Some((path, is_dir)) = stack.pop() {
        if !is_dir {
            if files.insert(path) && counted + files.len() >= MOST {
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
