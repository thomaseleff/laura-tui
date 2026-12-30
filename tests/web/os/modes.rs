//! The pane selector's files under the user's settings (#442), from `laura --web` end to end with
//! its own `HOME`: the paths in `include_ignored`, read the same way on each OS, on its disk.

use super::*;

/// Opens the pane selector, reads its `files` frame, and closes the pane selector, so that the next
/// open reads the settings and the folder again.
fn files(ws: &mut Ws) -> Vec<String> {
    send(ws, json!({"act": "overlay", "overlay": "selector"}));
    let start = Instant::now();
    let files = loop {
        if let Some(Frame::Json(v)) = read(ws)
            && v["t"] == "files"
        {
            break v["files"].clone();
        }
        assert!(start.elapsed() < common::DEADLINE, "no files frame");
    };
    send(ws, json!({"act": "overlay", "overlay": null}));
    loop {
        if let Some(Frame::Json(v)) = read(ws)
            && v["t"] == "acted"
        {
            break;
        }
        assert!(start.elapsed() < common::DEADLINE, "no acted frame");
    }
    serde_json::from_value(files).expect("a list of paths")
}

fn write(path: &Path, body: &str) -> Result<()> {
    std::fs::create_dir_all(path.parent().expect("a parent folder"))?;
    std::fs::write(path, body)?;
    Ok(())
}

/// A repository at `repo` with `ignore` as its `.gitignore`, `files` on disk and in git's index
/// but for the ignored ones, and `src/a.rs`.
fn repo(repo: &Path, ignore: &str, files: &[&str]) -> Result<()> {
    write(&repo.join("src/a.rs"), "fn main() {}\n")?;
    write(&repo.join(".gitignore"), ignore)?;
    for f in files {
        write(&repo.join(f), "x\n")?;
    }
    git(repo, &["init", "-q"]);
    git(repo, &["add", "."]);
    Ok(())
}

/// Writes `include_ignored` in the settings of `home`.
fn include(home: &Path, paths: Value) -> Result<()> {
    let v = json!({ "include_ignored": paths });
    write(&home.join(".laura/settings.json"), &v.to_string())
}

#[test]
fn a_setting_lists_the_files_that_gitignore_names() -> Result<()> {
    let home = tempfile::tempdir()?;
    let top = tempfile::tempdir()?;
    let repo_dir = top.path().join("repo");
    let ignore = "plans/\ntmp/\nnotes/\n.env\n.cache/\n";
    let on_disk = [
        "plans/p.md",
        "tmp/t.md",
        "tmp/plans/x.md",
        "notes/n.md",
        ".env",
        ".cache/c.txt",
    ];
    repo(&repo_dir, ignore, &on_disk)?;
    let repo = repo_dir.as_path();
    // A tracked file in `tmp/`, so git lists `tmp/`'s ignored paths one by one.
    write(&repo.join("tmp/forced/k.md"), "x\n")?;
    git(repo, &["add", "-f", "tmp/forced/k.md"]);
    write(&top.path().join("x/out.md"), "x\n")?;
    let (_child, mut ws) = laura_web_at(repo, home.path())?;

    let f = files(&mut ws);
    assert!(f.contains(&"src/a.rs".into()), "{f:?}");
    assert!(!f.contains(&"plans/p.md".into()), "{f:?}");

    // The entries that leave the folder or name a hidden part add nothing on any OS, and one that
    // spells a folder in another case lists no second name; `\` splits the parts on each OS.
    include(
        home.path(),
        json!([
            "plans/",
            "Plans",
            ".cache/",
            "../x",
            "/etc",
            "C:\\x",
            "C:x",
            "\\\\srv\\x",
            "notes\\n.md"
        ]),
    )?;
    let f = files(&mut ws);
    let at = |p: &str| f.iter().position(|x| x == p);
    assert!(
        at("src/a.rs") < at("plans/p.md") && at("src/a.rs").is_some(),
        "{f:?}"
    );
    assert!(at("notes/n.md") > at("src/a.rs"), "{f:?}");
    for p in ["tmp/t.md", ".env", ".cache/c.txt"] {
        assert_eq!(at(p), None, "{p}: {f:?}");
    }
    assert!(
        !f.iter()
            .any(|p| p.contains("..") || p.ends_with("out.md") || p.starts_with(['/', '\\'])),
        "{f:?}"
    );
    assert!(!f.iter().any(|p| p.starts_with("Plans/")), "{f:?}");

    include(home.path(), json!(["tmp/plans"]))?;
    let f = files(&mut ws);
    assert!(f.contains(&"tmp/plans/x.md".into()), "{f:?}");
    assert!(!f.contains(&"tmp/t.md".into()), "{f:?}");
    assert_eq!(
        f.iter().filter(|p| *p == "tmp/forced/k.md").count(),
        1,
        "{f:?}"
    );

    include(home.path(), json!([".", "plans"]))?;
    let f = files(&mut ws);
    assert!(f.contains(&"tmp/t.md".into()), "{f:?}");
    assert!(
        !f.iter().any(|p| p == ".env" || p == ".cache/c.txt"),
        "{f:?}"
    );
    assert!(!f.iter().any(|p| p.starts_with("./")), "{f:?}");
    let mut once = f.clone();
    once.sort();
    once.dedup();
    assert_eq!(once.len(), f.len(), "{f:?}");

    include(home.path(), json!(["."]))?;
    let (_child, mut ws) = laura_web_at(&repo.join("src"), home.path())?;
    assert_eq!(files(&mut ws), ["a.rs"]);
    Ok(())
}

/// 50,000 files in git's index that are not on disk leave the whole cap to the files that show:
/// a listed path still lists each of its files.
#[test]
fn the_cap_counts_only_files_on_disk() -> Result<()> {
    use std::process::Stdio;
    let home = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let repo = dir.path();
    self::repo(repo, "plans/\n", &["plans/p.md", "plans/q.md"])?;
    let run = |args: &[&str], input: &str| -> Result<String> {
        let mut child = StdCommand::new("git")
            .arg("-C")
            .arg(repo)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        child
            .stdin
            .take()
            .expect("stdin is piped")
            .write_all(input.as_bytes())?;
        let out = child.wait_with_output()?;
        assert!(out.status.success(), "git {args:?} failed");
        Ok(String::from_utf8(out.stdout)?.trim().to_string())
    };
    let blob = run(&["hash-object", "-w", "--stdin"], "")?;
    let gone: String = (0..50_000)
        .map(|n| format!("100644 {blob}\tgone/{n}.md\n"))
        .collect();
    run(&["update-index", "--index-info"], &gone)?;
    include(home.path(), json!(["plans"]))?;
    let (_child, mut ws) = laura_web_at(repo, home.path())?;
    let f = files(&mut ws);
    assert_eq!(f, [".gitignore", "src/a.rs", "plans/p.md", "plans/q.md"]);
    Ok(())
}

/// An entry through a link lists each file once, under its real path, and a link out of the
/// folder or into a hidden folder adds nothing.
#[cfg(unix)]
#[test]
fn a_link_in_a_setting_lists_files_under_their_own_path() -> Result<()> {
    use std::os::unix::fs::symlink;
    let home = tempfile::tempdir()?;
    let top = tempfile::tempdir()?;
    let repo = top.path().join("repo");
    let ignore = "plans/\nnotes\nalias\nsecret\n.hid/\n";
    self::repo(&repo, ignore, &["plans/sub/p.md", ".hid/sub/h.md"])?;
    write(&top.path().join("elsewhere/sub/out.md"), "x\n")?;
    symlink("../elsewhere", repo.join("notes"))?;
    symlink("plans", repo.join("alias"))?;
    symlink(".hid", repo.join("secret"))?;
    include(
        home.path(),
        json!(["notes", "notes/sub", "alias/sub", "plans", "secret/sub"]),
    )?;
    let (_child, mut ws) = laura_web_at(&repo, home.path())?;
    let f = files(&mut ws);
    assert_eq!(
        f.iter().filter(|p| *p == "plans/sub/p.md").count(),
        1,
        "{f:?}"
    );
    assert!(
        !f.iter()
            .any(|p| ["notes/", "alias/", "secret/", "elsewhere"]
                .iter()
                .any(|n| p.contains(n))),
        "{f:?}"
    );
    Ok(())
}

/// git spells a name as its settings do (NFC on macOS, the index's case for a folder), and the
/// disk as it stores the name: a file still shows once, and a listed folder lists its files.
#[cfg(any(target_os = "macos", windows))]
#[test]
fn a_file_shows_once_under_the_disks_spelling() -> Result<()> {
    let home = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let repo = dir.path();
    let mac = cfg!(target_os = "macos");
    // On macOS, git keeps a name in NFC, and the disk keeps the NFD that the test writes. The
    // `.gitignore` names a folder in NFC.
    let (ignore, names): (&str, &[&str]) = if mac {
        (
            "build/\ntmp/\n*.pdf\nr\u{e9}sum\u{e9}/\n",
            &["README.md", "cafe\u{301}.md"],
        )
    } else {
        ("build/\ntmp/\n", &["README.md"])
    };
    self::repo(repo, ignore, names)?;
    std::fs::rename(repo.join("README.md"), repo.join("Readme.md"))?;
    // A tracked file in `tmp/`, so git lists `tmp/`'s ignored entries one by one. Then its folder
    // changes case on disk only.
    write(&repo.join("tmp/Forced/k.md"), "x\n")?;
    git(repo, &["add", "-f", "tmp/Forced/k.md"]);
    std::fs::rename(repo.join("tmp/Forced"), repo.join("tmp/forced"))?;
    write(&repo.join("tmp/forced/n.md"), "x\n")?;
    if mac {
        write(&repo.join("tmp/cafe\u{301}/t.md"), "x\n")?;
        write(&repo.join("cafe\u{301}.pdf"), "x\n")?;
        git(
            repo,
            &["add", "-f", "tmp/cafe\u{301}/t.md", "cafe\u{301}.pdf"],
        );
        write(&repo.join("tmp/cafe\u{301}/x.md"), "x\n")?;
        write(&repo.join("re\u{301}sume\u{301}/r.md"), "x\n")?;
    }
    let ends = |f: &[String], end: &str| f.iter().filter(|p| p.ends_with(end)).count();
    include(home.path(), json!(["."]))?;
    let (_child, mut ws) = laura_web_at(repo, home.path())?;
    let f = files(&mut ws);
    let readme = f
        .iter()
        .filter(|p| p.eq_ignore_ascii_case("readme.md"))
        .count();
    assert_eq!(readme, 1, "{f:?}");
    if mac {
        let cafe = f
            .iter()
            .filter(|p| ["caf\u{e9}.md", "cafe\u{301}.md"].contains(&p.as_str()));
        assert_eq!(cafe.count(), 1, "{f:?}");
        assert_eq!(ends(&f, "/r.md"), 1, "{f:?}");
        assert_eq!(ends(&f, ".pdf"), 1, "{f:?}");
    }
    include(home.path(), json!(["tmp/forced"]))?;
    let f = files(&mut ws);
    assert_eq!((ends(&f, "/n.md"), ends(&f, "/k.md")), (1, 1), "{f:?}");
    if mac {
        // The setting names the folder in NFC, then in the NFD that the disk keeps.
        for folder in ["tmp/caf\u{e9}", "tmp/cafe\u{301}"] {
            include(home.path(), json!([folder]))?;
            let f = files(&mut ws);
            let tx = (ends(&f, "/t.md"), ends(&f, "/x.md"));
            assert_eq!(tx, (1, 1), "{folder}: {f:?}");
        }
    }
    Ok(())
}
