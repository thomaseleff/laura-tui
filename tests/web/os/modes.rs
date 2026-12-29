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

#[test]
fn a_setting_lists_the_files_that_gitignore_names() -> Result<()> {
    let home = tempfile::tempdir()?;
    let top = tempfile::tempdir()?;
    let repo = top.path().join("repo");
    write(&repo.join("src/a.rs"), "fn main() {}\n")?;
    write(
        &repo.join(".gitignore"),
        "plans/\ntmp/\nnotes/\n.env\n.cache/\n",
    )?;
    for f in [
        "plans/p.md",
        "tmp/t.md",
        "notes/n.md",
        ".env",
        ".cache/c.txt",
    ] {
        write(&repo.join(f), "x\n")?;
    }
    write(&top.path().join("x/out.md"), "x\n")?;
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "."]);
    let settings = |v: Value| write(&home.path().join(".laura/settings.json"), &v.to_string());
    let (_child, mut ws) = laura_web_at(&repo, home.path())?;

    let f = files(&mut ws);
    assert!(f.contains(&"src/a.rs".into()), "{f:?}");
    assert!(!f.contains(&"plans/p.md".into()), "{f:?}");

    // The entries that leave the folder, name a hidden part, or spell a folder in another case add
    // nothing on any OS; `\` splits the parts on each OS.
    settings(json!({"include_ignored": [
        "plans/", "Plans", ".cache/", "../x", "/etc", "C:\\x", "C:x", "\\\\srv\\x", "notes\\n.md"
    ]}))?;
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

    settings(json!({"include_ignored": [".", "plans"]}))?;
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

    settings(json!({"include_ignored": ["."]}))?;
    let (_child, mut ws) = laura_web_at(&repo.join("src"), home.path())?;
    assert_eq!(files(&mut ws), ["a.rs"]);
    Ok(())
}
