//! The files below the folder Laura started in that the pane selector lists: the files git tracks
//! or would add, else each file below the folder without a hidden name ([`hidden`]). After git's
//! files come the files that git ignores below the paths that the `include_ignored` setting names,
//! without hidden ones, each under its own path below the folder. The walk, the folder browser and
//! the file route skip a hidden name; git's list keeps a tracked one, such as `.gitignore`.

use std::collections::{BTreeSet, HashMap};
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

/// The folder's files, from `root`, with `/` between names. The walk, the check of git's files on
/// disk and the read of git's ignored list end early once `stop` is set.
pub(crate) fn list(root: &Path, stop: &AtomicBool) -> Vec<String> {
    let Some(mut git) = gitdiff::ls_files(root).filter(|f| !f.is_empty()) else {
        // git lists nothing in a folder that a repository ignores: walk it.
        return walk(root, &[(String::new(), true)], MOST, stop)
            .into_iter()
            .collect();
    };
    git.sort_unstable();
    git.dedup(); // a file with a merge conflict, once per side
    // git lists a deleted tracked file, a submodule and a nested repository: the pane selector
    // lists only what `open_path` opens.
    let mut files: Vec<String> = git
        .into_iter()
        .take_while(|_| !stop.load(Relaxed))
        .filter(|f| root.join(f).is_file())
        .take(MOST)
        .collect();
    files.extend(ignored(root, &include_ignored(), MOST - files.len(), stop));
    files
}

/// The files that git ignores below `starts`, from [`gitdiff::ls_ignored`]: a start at or below a
/// folder that git ignores walks the start, and an ignored path at or below a start walks or adds
/// the path. The walk never enters a folder that git lists files from, so no file is in both lists.
/// An entry near a start goes through [`disk`], so git, the starts and the walk spell a name as the
/// disk does; a link keeps its own name. At most `room` files, and none once `stop` is set.
fn ignored(root: &Path, starts: &[String], room: usize, stop: &AtomicBool) -> BTreeSet<String> {
    if room == 0 || stop.load(Relaxed) {
        return BTreeSet::new();
    }
    let starts: Vec<(String, bool)> = starts.iter().filter_map(|s| real(root, s)).collect();
    if starts.is_empty() {
        return BTreeSet::new();
    }
    let mut walks = Vec::new();
    // An entry's real path is its folder's real path and a name, so an entry whose folder is
    // neither at or below a start nor above one cannot reach a start, and only its folder resolves.
    let mut folders: HashMap<&str, bool> = HashMap::new();
    let entries = gitdiff::ls_ignored(root).unwrap_or_default();
    for entry in entries.iter().take_while(|_| !stop.load(Relaxed)) {
        let path = entry.trim_end_matches('/');
        if path.split('/').any(hidden) {
            continue;
        }
        let folder = path.rsplit_once('/').map_or("", |(f, _)| f);
        let near = *folders.entry(folder).or_insert_with(|| {
            real(root, folder)
                .is_some_and(|(f, _)| starts.iter().any(|s| below(&f, &s.0) || below(&s.0, &f)))
        });
        if !near {
            continue;
        }
        let Some((path, is_dir)) = disk(root, path) else {
            continue;
        };
        for start in &starts {
            if below(&path, &start.0) {
                walks.push((path.clone(), is_dir));
            } else if is_dir && below(&start.0, &path) {
                walks.push(start.clone());
            }
        }
    }
    walks.sort_unstable();
    walks.dedup();
    walk(root, &walks, room, stop)
}

/// A git entry in the disk's spelling, and whether it is a folder: git spells a name as its index
/// and settings do (NFC on macOS, the index's case on Windows). A link keeps its own name and only
/// its folder resolves, so the link is listed, not followed; git never enters a linked folder.
fn disk(root: &Path, entry: &str) -> Option<(String, bool)> {
    if !root.join(entry).is_symlink() {
        return real(root, entry);
    }
    match entry.rsplit_once('/') {
        Some((folder, name)) => real(root, folder).map(|(f, _)| (format!("{f}/{name}"), false)),
        None => Some((entry.to_string(), false)),
    }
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
/// sorted and each once, but no [`hidden`] name: at most `room` of the files that `open_path`
/// opens. Does not enter a link below a start, which could loop, and keeps a link only to a file.
/// Ends once `stop` is set.
fn walk(
    root: &Path,
    starts: &[(String, bool)],
    room: usize,
    stop: &AtomicBool,
) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    // A folder pushes its entries in reverse name order, so the walk takes the paths in name order
    // and `MOST` keeps the first ones.
    let mut stack: Vec<(String, bool)> = starts.iter().rev().cloned().collect();
    while files.len() < room
        && let Some((path, is_dir)) = stack.pop()
    {
        if stop.load(Relaxed) {
            break;
        }
        if !is_dir {
            if root.join(&path).is_file() {
                files.insert(path);
            }
            continue;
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
