//! `LAURA_BROWSER_URL` (#129): Laura serves the agent's browser tools in front of Laura's browser.
//! The proxy relays each message unchanged, so the tools work as with Chrome itself, and reads the
//! method of each command, so the web app shows when the agent captures a browser pane's page.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::net::{IpAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use anyhow::Result;
use serde_json::Value;
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};

use crate::browser;
use crate::http::{IDLE, close, header, idle, nothing_yet, peek_head, poll, respond, sent};

/// The reply before Laura's browser starts, or after it exits.
pub const NOT_RUNNING: &str =
    "Laura's browser is not running. Open a browser pane, then try again.";

/// A capture by the agent's browser tool on Laura's browser's page `target`, from tool
/// connection `conn`.
pub struct Capture {
    pub conn: u64,
    pub target: String,
    pub kind: Kind,
}

pub enum Kind {
    Screenshot,
    /// A recording, such as a screencast or a performance trace, started (`true`) or stopped.
    Recording(bool),
}

/// The target of a trace on the browser's own session, which records every page.
pub const EVERY_PAGE: &str = "";

/// The methods `Watch` parses a command for.
const WATCHED: &[&str] = &[
    "Page.captureScreenshot",
    "Page.startScreencast",
    "Page.stopScreencast",
    "Page.startScreenRecording",
    "Page.stopScreenRecording",
    "Tracing.start",
    "Tracing.end",
];

/// Serve `listener` in front of Laura's browser, which listens on `chrome` (`0` while it doesn't
/// run). The receiver gets each capture.
pub fn serve(listener: TcpListener, chrome: Arc<AtomicU16>) -> Receiver<Capture> {
    let port = listener.local_addr().map_or(0, |a| a.port());
    let (tx, rx) = channel();
    // shortcut: the thread blocks in `accept` and ends with the process, as the tab's socket
    // listener does; a nonblocking listener with a stop flag if tabs come and go in one process.
    crate::log::spawn("cdp-proxy-accept", move || {
        for (n, stream) in (0..).zip(listener.incoming().filter_map(crate::log::accepted_http)) {
            let (chrome, tx) = (chrome.clone(), tx.clone());
            crate::log::spawn("cdp-proxy", move || {
                let _span = tracing::debug_span!("tool", conn = n).entered();
                if let Err(e) = conn(stream, port, &chrome, Watch::new(n, tx)) {
                    tracing::warn!(error = %e, "the tool's connection ended");
                }
            });
        }
    });
    rx
}

/// One connection: Chrome's `/json` list, or a CDP websocket relayed to Chrome.
fn conn(mut stream: TcpStream, port: u16, chrome: &AtomicU16, watch: Watch) -> Result<()> {
    let Some(mut head) = peek_head(&mut stream)? else {
        return Ok(());
    };
    let text = String::from_utf8_lossy(&head).into_owned();
    let mut line = text.split(' ');
    let (method, target) = (line.next().unwrap_or(""), line.next().unwrap_or("/"));
    let path = target.split('?').next().unwrap_or("/");
    let chrome = chrome.load(Ordering::SeqCst);
    let ws = path.starts_with("/devtools/browser/") || path.starts_with("/devtools/page/");
    // Under DNS rebinding a page reaches this port with its own domain as the Host. Chrome checks
    // the same.
    let host = header(&text, "Host").is_some_and(local);
    // tungstenite reads a websocket's head. For any other reply, read the head first, else the
    // close can reset the socket and cut the reply.
    if !(host && method == "GET" && chrome != 0 && ws) {
        stream.read_exact(&mut head)?;
    }
    if !host {
        return respond(&mut stream, "403 Forbidden", None);
    }
    // Chrome answers each method itself, such as `PUT /json/new`.
    if !(method == "GET" || (method == "PUT" && path.starts_with("/json"))) {
        return respond(&mut stream, "405 Method Not Allowed", None);
    }
    if chrome == 0 {
        let body = ("text/plain", NOT_RUNNING.as_bytes());
        return respond(&mut stream, "503 Service Unavailable", Some(body));
    }
    if path.starts_with("/json") {
        return json(&mut stream, chrome, port, method, target);
    }
    if !ws {
        return respond(&mut stream, "404 Not Found", None);
    }
    upgrade(stream, head, chrome, target, &text, watch)
}

/// Chrome's answer to a `/json` request, with Chrome's port in its socket URLs changed to the
/// proxy's `port`, or `502 Bad Gateway` when Chrome doesn't answer within `CALL_TIMEOUT`: a busy
/// Chrome can take more than 1 s (#440).
fn json(stream: &mut TcpStream, chrome: u16, port: u16, method: &str, target: &str) -> Result<()> {
    let Some((status, body)) = browser::http(chrome, method, target) else {
        // No target: `/json/new?<url>` holds a page's URL.
        tracing::warn!(chrome, "Chrome didn't answer a /json request in time");
        return respond(stream, "502 Bad Gateway", None);
    };
    // Chrome answers `/json/activate` and `/json/close` with text.
    let Ok(mut v) = serde_json::from_str::<Value>(&body) else {
        return respond(stream, &status, Some(("text/plain", body.as_bytes())));
    };
    // Chrome names its own port in the socket URLs; a page's `url` or `title` stays as is.
    let (from, to) = (format!("127.0.0.1:{chrome}"), format!("127.0.0.1:{port}"));
    let objects = match &mut v {
        Value::Array(a) => a.iter_mut().collect(),
        o => vec![o],
    };
    for o in objects {
        for k in ["webSocketDebuggerUrl", "devtoolsFrontendUrl"] {
            if let Some(Value::String(s)) = o.get_mut(k) {
                *s = s.replace(&from, &to);
            }
        }
    }
    let body = v.to_string();
    respond(stream, &status, Some(("application/json", body.as_bytes())))
}

/// The tool's websocket at `target`, relayed to Chrome's until one side closes. `head` is the
/// request's head, still unread, its `text` read.
fn upgrade(
    mut stream: TcpStream,
    mut head: Vec<u8>,
    chrome: u16,
    target: &str,
    text: &str,
    mut watch: Watch,
) -> Result<()> {
    let up = match upstream(chrome, target, header(text, "Origin")) {
        Ok(up) => up,
        Err(e) => {
            tracing::debug!(error = %e, "Chrome's websocket didn't open: 502");
            stream.read_exact(&mut head)?;
            return respond(&mut stream, "502 Bad Gateway", None);
        }
    };
    let client = tungstenite::accept_with_config(stream, Some(config()))?;
    let path = target.split('?').next().unwrap_or("/");
    tracing::debug!(path, "the tool's websocket is relayed to Chrome");
    // A page's own socket takes commands with no session.
    watch.own = path.strip_prefix("/devtools/page/").map(str::to_string);
    relay(client, up, &mut watch);
    Ok(())
}

/// A frame at density 3 is several MB of base64, as for `Cdp::connect`.
fn config() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(256 << 20))
        .max_frame_size(Some(256 << 20))
}

/// `host` (`name:port`) names this machine: `localhost` or an IP address.
fn local(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host.rsplit_once(':').map_or(host, |(name, _)| name),
    };
    name.eq_ignore_ascii_case("localhost") || name.parse::<IpAddr>().is_ok()
}

/// Chrome's websocket at `target`, with the client's `Origin`, so Chrome checks the client's
/// origin as it would without the proxy.
fn upstream(chrome: u16, target: &str, origin: Option<&str>) -> Result<WebSocket<TcpStream>> {
    let mut req = format!("ws://127.0.0.1:{chrome}{target}").into_client_request()?;
    if let Some(o) = origin {
        req.headers_mut()
            .insert("Origin", HeaderValue::from_str(o)?);
    }
    let stream = TcpStream::connect(("127.0.0.1", chrome))?;
    let (ws, _) = tungstenite::client::client_with_config(req, stream, Some(config()))?;
    Ok(ws)
}

/// Relay both ways until one side closes, then close the other. One loop, as `browser::io`: a
/// polling read on each side, which drains that side's burst before the other side's read.
fn relay(mut client: WebSocket<TcpStream>, mut chrome: WebSocket<TcpStream>, watch: &mut Watch) {
    if [&client, &chrome]
        .iter()
        .all(|ws| poll(ws.get_ref()).is_ok())
    {
        while let Some(up) = ended(
            pass(&mut client, &mut chrome, watch, true),
            "the tool to Chrome",
        ) {
            let Some(down) = ended(
                pass(&mut chrome, &mut client, watch, false),
                "Chrome to the tool",
            ) else {
                break;
            };
            if up != Pass::Moved && down != Pass::Moved {
                // A side whose `to` is full waits, even with bytes to read: peek only the empty sides.
                let empty: Vec<&TcpStream> = [(up, &client), (down, &chrome)]
                    .into_iter()
                    .filter(|(p, _)| *p == Pass::Empty)
                    .map(|(_, ws)| ws.get_ref())
                    .collect();
                idle(&empty, IDLE);
            }
        }
    }
    close(&mut client);
    close(&mut chrome);
}

/// `pass`'s result; an end of the relay in `direction` leaves an event and `None`. An error can be
/// a read from the sender or a write to the receiver, so the event names the direction, not a side.
fn ended(r: tungstenite::Result<Option<Pass>>, direction: &str) -> Option<Pass> {
    match r {
        Ok(Some(p)) => Some(p),
        Ok(None) => {
            tracing::debug!(direction, "the sender closed its socket: the relay ends");
            None
        }
        Err(e) => {
            tracing::debug!(direction, error = %e, "the relay ends");
            None
        }
    }
}

/// What one `pass` did: relayed a message, found nothing to read, or found `to` full.
#[derive(Clone, Copy, PartialEq)]
enum Pass {
    Moved,
    Empty,
    Full,
}

/// Up to `BURST` messages from `from` to `to`, until `from` has nothing: what it did, or `None`
/// once `from` closes. While `to` is full, `from` waits, so TCP slows the sender. `up`: from
/// the tool to Chrome.
fn pass(
    from: &mut WebSocket<TcpStream>,
    to: &mut WebSocket<TcpStream>,
    watch: &mut Watch,
    up: bool,
) -> tungstenite::Result<Option<Pass>> {
    if !sent(to.flush())? {
        return Ok(Some(Pass::Full));
    }
    let mut n = 0;
    while n < BURST {
        match from.read() {
            Ok(m @ (Message::Text(_) | Message::Binary(_))) => {
                if let Message::Text(t) = &m {
                    tracing::trace!(
                        up,
                        method = browser::method_of(t),
                        bytes = t.len(),
                        "relayed"
                    );
                    watch.read(t, up);
                }
                n += 1;
                if !sent(to.write(m))? {
                    return Ok(Some(Pass::Full));
                }
            }
            Ok(Message::Close(_)) => return Ok(None),
            Ok(_) => {}
            Err(e) if nothing_yet(&e) => break,
            Err(e) => return Err(e),
        }
    }
    sent(to.flush())?;
    Ok(Some(if n == 0 { Pass::Empty } else { Pass::Moved }))
}

/// The most messages one side relays before the other side's turn, so a page that logs without
/// end doesn't hold up the tool's commands.
const BURST: usize = 256;

/// One tool connection's view of its commands: which page each session names, and the captures.
struct Watch {
    conn: u64,
    tx: Sender<Capture>,
    /// The page of a `/devtools/page/<id>` socket.
    own: Option<String>,
    /// Session id to target id, from Chrome's `Target.attachedToTarget` events, which Chrome sends
    /// for both an attach and an auto-attach.
    sessions: HashMap<String, String>,
    /// The pages this connection records, which stop when it closes.
    /// shortcut: a screencast and a trace on one page at once share one mark, so the first to stop
    /// hides it; track by method if a tool does both.
    recording: HashSet<String>,
    /// The page of each start command that Chrome hasn't answered, by the command's session and
    /// id: a tool can number its commands for each session.
    starts: HashMap<(Option<String>, u64), String>,
}

impl Watch {
    fn new(conn: u64, tx: Sender<Capture>) -> Watch {
        Watch {
            conn,
            tx,
            own: None,
            sessions: HashMap::new(),
            recording: HashSet::new(),
            starts: HashMap::new(),
        }
    }

    /// A text message: from Chrome (`up` false), an attach or the reply to a start; from the tool,
    /// a capture. A substring check first, as a screencast frame is MBs of JSON.
    fn read(&mut self, t: &str, up: bool) {
        if !up {
            self.read_chrome(t);
            return;
        }
        if !WATCHED.iter().any(|m| t.contains(m)) {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(t) else {
            return;
        };
        let method = v["method"].as_str();
        let kind = match method {
            Some("Page.captureScreenshot") => Kind::Screenshot,
            // chrome-devtools-mcp's `screencast_start` sends `startScreenRecording`, and
            // Playwright's video and tracing send `startScreencast`.
            Some("Page.startScreencast" | "Page.startScreenRecording" | "Tracing.start") => {
                Kind::Recording(true)
            }
            Some("Page.stopScreencast" | "Page.stopScreenRecording" | "Tracing.end") => {
                Kind::Recording(false)
            }
            _ => return,
        };
        let session = v["sessionId"].as_str();
        // A command on the browser's own session names no page, but a trace there records each.
        let target = match (session, &self.own) {
            (Some(s), _) => self.sessions.get(s).cloned(),
            (None, Some(own)) => Some(own.clone()),
            (None, None) => method
                .filter(|m| m.starts_with("Tracing."))
                .map(|_| EVERY_PAGE.to_string()),
        };
        let Some(target) = target else {
            return;
        };
        match kind {
            // The page shows ● Recording once Chrome accepts the start.
            Kind::Recording(true) => {
                if let Some(id) = v["id"].as_u64() {
                    self.starts
                        .insert((session.map(str::to_string), id), target);
                }
            }
            Kind::Recording(false) => {
                self.recording.remove(&target);
                self.starts.retain(|_, t| *t != target);
                self.send(target, kind);
            }
            Kind::Screenshot => self.send(target, kind),
        }
    }

    /// A message from Chrome: an attach names a session's page; a reply with no error to a start
    /// starts a recording. Chrome's events, such as the screencast's frames, start with `method`.
    fn read_chrome(&mut self, t: &str) {
        if t.contains("\"Target.attachedToTarget\"")
            && let Ok(v) = serde_json::from_str::<Value>(t)
            && let (Some(s), Some(id)) = (
                v["params"]["sessionId"].as_str(),
                v["params"]["targetInfo"]["targetId"].as_str(),
            )
        {
            self.sessions.insert(s.into(), id.into());
            return;
        }
        if self.starts.is_empty() || t.starts_with("{\"method\"") {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(t) else {
            return;
        };
        let Some(id) = v["id"].as_u64() else {
            return;
        };
        let key = (v["sessionId"].as_str().map(str::to_string), id);
        if let Some(target) = self.starts.remove(&key)
            && v.get("error").is_none()
        {
            self.recording.insert(target.clone());
            self.send(target, Kind::Recording(true));
        }
    }

    fn send(&self, target: String, kind: Kind) {
        // An error: the workspace ended.
        let _ = self.tx.send(Capture {
            conn: self.conn,
            target,
            kind,
        });
    }
}

impl Drop for Watch {
    /// The tool disconnected: its recordings stop.
    fn drop(&mut self) {
        for target in std::mem::take(&mut self.recording) {
            self.send(target, Kind::Recording(false));
        }
    }
}
