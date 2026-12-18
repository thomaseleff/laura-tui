//! The web server's file route, with its path checks and symlinks, and its connections
//! (`http.rs`, which has a Windows branch).

use super::*;

#[test]
fn an_image_name_with_a_percent_sign_loads() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (dir, path) = image_doc("![p](../img/100%.png)\n")?;
    std::fs::write(dir.path().join("img/100%.png"), "PCTBYTES")?;
    rig.drive(&["open", &path]);
    let (html, src) = img_src(&mut rig, &mut ws, 1);
    let resp = get(rig.port, &src.replace("/docs/../", "/"))?;
    assert!(resp.starts_with("HTTP/1.1 200"), "{html}\n{resp}");
    assert!(resp.ends_with("\r\n\r\nPCTBYTES"), "{resp}");
    Ok(())
}

#[test]
fn the_file_route_serves_only_images_in_the_root() -> Result<()> {
    let mut rig = Rig::new()?;
    let mut ws = rig.connect();
    let (dir, path) = image_doc("![shot](../img/s.png)\n")?;
    std::fs::create_dir_all(dir.path().join(".git"))?;
    for f in ["x.png", ".x.png", ".git/x.png", "notes.txt", "x.css"] {
        std::fs::write(dir.path().join(f), "x")?;
    }
    rig.drive(&["open", &path]);
    let (html, src) = img_src(&mut rig, &mut ws, 1);
    // `/f/<nonce>/<the dir below the root>/`
    let base = src
        .strip_suffix("docs/../img/s.png")
        .expect(&html)
        .to_string();
    let port = rig.port;
    let status = |p: &str| get(port, &format!("{base}{p}")).map(|r| r[..12].to_string());
    assert_eq!(status("x.png")?, "HTTP/1.1 200");
    // Without the checks, each of these would reach a file.
    for p in [
        ".x.png",
        ".git/x.png",
        "docs/%2e%2e/x.png",
        "docs/..%2fx.png",
        "notes.txt",
        // A markdown pane's folder serves images only; a page's serves its stylesheets too.
        "x.css",
    ] {
        assert_eq!(status(p)?, "HTTP/1.1 404", "{p}");
    }
    let n = base.split('/').nth(2).expect("a nonce");
    let other = base.replacen(n, &"0".repeat(n.len()), 1);
    assert!(get(rig.port, &format!("{other}x.png"))?.starts_with("HTTP/1.1 404"));
    #[cfg(unix)]
    {
        let out = tempfile::NamedTempFile::with_suffix(".png")?;
        std::os::unix::fs::symlink(out.path(), dir.path().join("link.png"))?;
        assert_eq!(status("link.png")?, "HTTP/1.1 404");
        std::os::unix::fs::symlink(".git/x.png", dir.path().join("hid.png"))?;
        std::os::unix::fs::symlink("notes.txt", dir.path().join("txt.png"))?;
        for p in ["hid.png", "txt.png"] {
            assert_eq!(status(p)?, "HTTP/1.1 404", "{p}");
        }
    }
    rig.drive(&["close", "1"]);
    rig.idle(&mut ws, 2);
    assert_eq!(status("x.png")?, "HTTP/1.1 404");
    Ok(())
}

/// Laura keeps a connection open between a page's files, so a page load leaves few ports in
/// `TIME_WAIT` on Windows (#296), and closes it after a request with `Connection: close`.
#[test]
fn a_connection_carries_more_than_one_request() -> Result<()> {
    let rig = Rig::new()?;
    let mut s = std::io::BufReader::new(TcpStream::connect(("127.0.0.1", rig.port))?);
    s.get_ref().set_read_timeout(Some(common::DEADLINE))?;
    for path in ["/style.css", "/main.js", "/missing"] {
        write!(
            s.get_mut(),
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
        )?;
        let head = response(&mut s)?;
        assert!(head.contains("Connection: keep-alive\r\n"), "{head}");
    }
    write!(
        s.get_mut(),
        "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
    )?;
    let head = response(&mut s)?;
    assert!(
        head.starts_with("HTTP/1.1 200") && head.contains("Connection: close\r\n"),
        "{head}"
    );
    assert_eq!(s.read(&mut [0])?, 0, "Laura keeps the connection open");
    Ok(())
}

/// The head of the next response on `s`; its body is read and dropped.
fn response(s: &mut std::io::BufReader<TcpStream>) -> Result<String> {
    use std::io::BufRead;
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        if s.read_line(&mut head)? == 0 {
            Err(anyhow!("the connection closed: {head}"))?;
        }
    }
    let len = head
        .lines()
        .find_map(|l| l.strip_prefix("Content-Length: "))
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| anyhow!("no Content-Length: {head}"))?;
    s.read_exact(&mut vec![0; len])?;
    Ok(head)
}

#[test]
fn a_silent_socket_does_not_block_a_second_connection() -> Result<()> {
    let mut rig = Rig::new()?;
    let _silent = TcpStream::connect(("127.0.0.1", rig.port))?;
    let mut ws = rig.connect();
    rig.until(&mut ws, "layout", |f| f.is("layout"));
    Ok(())
}
