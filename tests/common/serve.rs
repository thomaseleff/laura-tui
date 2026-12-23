//! The Laura server's test rig: a `laura --serve` with its own home folder, and a view of a
//! workspace. Included with `#[path]` by the test crates that drive the Laura server.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tungstenite::Message;

use crate::common::{self, Result};
use crate::rig::*;

/// One request; the raw response. `headers`: each line ends in `\r\n`.
pub fn http(port: u16, method: &str, path: &str, headers: &str, body: &str) -> Result<String> {
    let mut s = TcpStream::connect(("127.0.0.1", port))?;
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{headers}Content-Length: {}\r\n\r\n{body}",
        body.len()
    )?;
    let mut resp = vec![];
    s.read_to_end(&mut resp)?;
    Ok(String::from_utf8_lossy(&resp).into_owned())
}

pub fn status(resp: &str) -> &str {
    resp.lines().next().unwrap_or("")
}

pub fn body(resp: &str) -> &str {
    resp.split_once("\r\n\r\n").map_or("", |(_, b)| b)
}

/// A fresh folder below the tests' own temp folder.
pub fn temp() -> Result<tempfile::TempDir> {
    Ok(tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?)
}

/// A `laura --serve` with its own home folder.
pub struct Server {
    pub child: Kill,
    pub port: u16,
    pub token: String,
    pub home: tempfile::TempDir,
}

impl Server {
    pub fn start() -> Result<Server> {
        let home = temp()?;
        Server::start_in(home)
    }

    pub fn start_in(home: tempfile::TempDir) -> Result<Server> {
        let args = ["--serve", "--port", "0"];
        let (child, url) = laura_start(home.path(), &args, Some(home.path()))?;
        let (port, token) = port_token(&url);
        Ok(Server {
            child,
            port,
            token,
            home,
        })
    }

    /// The headers of the Laura server's own page: the key and the page's origin.
    pub fn headers(&self) -> String {
        format!(
            "X-Laura-Key: {}\r\nOrigin: http://127.0.0.1:{}\r\n",
            self.token, self.port
        )
    }

    pub fn get(&self, path: &str) -> Result<String> {
        http(self.port, "GET", path, &self.headers(), "")
    }

    pub fn post(&self, path: &str, body: Value) -> Result<String> {
        http(self.port, "POST", path, &self.headers(), &body.to_string())
    }

    pub fn workspaces(&self) -> Result<Vec<Value>> {
        let resp = self.get("/workspaces")?;
        assert_eq!(status(&resp), "HTTP/1.1 200 OK", "{resp}");
        Ok(serde_json::from_str(body(&resp))?)
    }

    /// A workspace with the shell in `dir`, in the Laura server's home folder.
    pub fn workspace(&self, dir: &Path) -> Result<(Kill, String)> {
        Ok(laura_start(
            dir,
            &["--web", "--", PROGRAM],
            Some(self.home.path()),
        )?)
    }

    /// Start a workspace with the shell in `dir` through `POST /new`: its URL.
    pub fn new_workspace(&self, dir: &Path) -> Result<(Stop, String)> {
        let resp = self.post("/new", json!({"folder": dir, "program": PROGRAM}))?;
        assert_eq!(status(&resp), "HTTP/1.1 200 OK", "{resp}");
        let url = serde_json::from_str::<Value>(body(&resp))?["url"]
            .as_str()
            .expect("a URL")
            .to_string();
        let record = self.record(&url)?.expect("the workspace's record");
        Ok((Stop(record["pid"].as_u64().expect("a pid")), url))
    }

    /// The row of the workspace at `url`.
    pub fn record(&self, url: &str) -> Result<Option<Value>> {
        Ok(self.workspaces()?.into_iter().find(|w| w["url"] == url))
    }
}

/// Ends the workspace that the Laura server started, also when an assert fails.
pub struct Stop(pub u64);

impl Drop for Stop {
    fn drop(&mut self) {
        let pid = self.0.to_string();
        let mut kill = if cfg!(windows) {
            let mut c = std::process::Command::new("taskkill");
            c.args(["/F", "/T", "/PID", &pid]);
            c
        } else {
            let mut c = std::process::Command::new("kill");
            c.args(["-9", &pid]);
            c
        };
        let _ = kill.output();
    }
}

/// Wait until `done` holds; fail after [`common::DEADLINE`].
pub fn until(what: &str, mut done: impl FnMut() -> Result<bool>) -> Result<()> {
    let start = Instant::now();
    while !done()? {
        assert!(start.elapsed() < common::DEADLINE, "timed out: {what}");
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// Type `bytes` into the shell of the workspace that `view` shows.
pub fn type_in(view: &mut Ws, bytes: &[u8]) {
    let mut frame = 0u64.to_be_bytes().to_vec();
    frame.extend(bytes);
    send_msg(view, Message::binary(frame));
}

/// A view of the workspace at `url`, as a browser tab opens it.
pub fn view(url: &str) -> Result<Ws> {
    let (port, token) = port_token(url);
    let origin = format!("http://127.0.0.1:{port}");
    Ok(connect_to(port, Some(&token), Some(&origin))?)
}
