//! HTTP for Laura's two local servers (the web app, the Laura server) and the CDP proxy:
//! request heads, responses, tokens, origin checks and URL encoding. Also the polling websockets of
//! the web app's views, Laura's browser and the CDP proxy: a non-blocking read, the send queue and
//! the close.

use std::io::{ErrorKind, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::LazyLock;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use tungstenite::{Message, WebSocket};

pub(crate) const REFERRER_POLICY: &str = "no-referrer";

/// `'unsafe-inline'` styles: pane rows carry inline `style`. Script only from Laura's own files,
/// so an escaping bug in pane HTML can't run code that holds the shell's websocket. `data:`
/// images: the tab icon with the wait's dot, which the page makes from `favicon.svg`.
/// `frame_src`: the pages that the response may frame. `frame_ancestors`: the pages that may frame
/// the response.
pub(crate) fn csp(frame_src: &str, frame_ancestors: &str) -> String {
    format!(
        "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; \
         frame-src {frame_src}; frame-ancestors {frame_ancestors}"
    )
}

/// The policy of a response that no page frames.
pub(crate) static CSP: LazyLock<String> = LazyLock::new(|| csp("'self'", "'none'"));

/// Browsers send every `localhost` cookie to every port, so headers easily pass 8 KB.
const MAX_HEAD: usize = 64 * 1024;
const HEAD_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a kept connection waits for its next request (`next_head`).
const KEEP_ALIVE: Duration = Duration::from_secs(60);

/// A read or write on a polling socket that found nothing to do: no frame yet, or a full socket.
/// A polling socket is non-blocking (`poll`), so both are `WouldBlock`. A signal ends a read with
/// `Interrupted` (EINTR) on Unix, even under `SA_RESTART`: the read is retried. `TimedOut`, and
/// Windows' `ERROR_IO_PENDING` (997), are only a guard: no polling socket has a timeout, and
/// Windows reported 997 for a timed read, which ended Laura's CDP connection (#206).
pub fn nothing_yet(e: &tungstenite::Error) -> bool {
    let tungstenite::Error::Io(e) = e else {
        return false;
    };
    matches!(
        e.kind(),
        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
    ) || (cfg!(windows) && e.raw_os_error() == Some(997))
}

/// The sleep after a pass where a polling socket had nothing (`idle`).
pub(crate) const IDLE: Duration = Duration::from_millis(2);

/// Sleep `d` after a pass that found nothing, unless one of `socks` has bytes waiting: a large
/// frame comes in parts, and the next part reads at once. A peer that closed doesn't sleep either:
/// the next read returns the end.
pub fn idle(socks: &[&TcpStream], d: Duration) {
    if socks.iter().all(|s| s.peek(&mut [0]).is_err()) {
        std::thread::sleep(d);
    }
}

/// Make `s` a polling socket: non-blocking, with no read timeout (`peek_head` sets one).
pub(crate) fn poll(s: &TcpStream) -> std::io::Result<()> {
    s.set_read_timeout(None)?;
    s.set_nonblocking(true)
}

/// A write or flush on a polling socket: `false` while the socket is full. tungstenite keeps the
/// bytes for the next flush.
pub(crate) fn sent(r: tungstenite::Result<()>) -> tungstenite::Result<bool> {
    match r {
        Ok(()) => Ok(true),
        Err(e) if nothing_yet(&e) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Write `out`'s queued messages on a polling socket; `false` once every sender dropped. While
/// the socket holds the last pass's bytes, the queue waits, so a bounded queue fills.
pub(crate) fn send_queue<T: Into<Message>>(
    ws: &mut WebSocket<TcpStream>,
    out: &Receiver<T>,
) -> tungstenite::Result<bool> {
    if !sent(ws.flush())? {
        return Ok(true);
    }
    loop {
        match out.try_recv() {
            Ok(m) => {
                let m: Message = m.into();
                tracing::trace!(bytes = m.len(), "frame out");
                if !sent(ws.write(m))? {
                    return Ok(true);
                }
            }
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                tracing::debug!("the queue's senders dropped: closing the socket");
                close(ws);
                return Ok(false);
            }
        }
    }
    sent(ws.flush())?;
    Ok(true)
}

/// The longest the last frames and the close frame wait for a peer that stopped reading.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

/// Close a polling socket: blocking, so the last frames and the close frame go out. `ws.close`
/// flushes, so the close waits at most `CLOSE_TIMEOUT` for a peer that stopped reading. On Windows
/// a write that times out leaves the socket indeterminate; the socket closes next, so that is
/// harmless.
pub(crate) fn close(ws: &mut WebSocket<TcpStream>) {
    // An error on either setting: `ws.close` below fails on the same socket, and logs it.
    let _ = ws.get_ref().set_nonblocking(false);
    let _ = ws.get_ref().set_write_timeout(Some(CLOSE_TIMEOUT));
    if let Err(e) = ws.close(None) {
        tracing::debug!(error = %e, "the close frame didn't go out");
    }
}

/// Listen on `127.0.0.1:port`; `0` picks a free port.
pub(crate) fn listen(port: u16) -> Result<TcpListener> {
    TcpListener::bind(("127.0.0.1", port)).map_err(|e| match e.kind() {
        ErrorKind::AddrInUse => anyhow!("port {port} is in use: pass --port"),
        _ => e.into(),
    })
}

/// The head that `answers` sends, so a listener tells the check from a real connection: a browser
/// always sends `Host`, so no real request matches it.
const CHECK: &[u8] = b"HEAD /laura-check HTTP/1.1\r\n\r\n";

/// Whether a process listens on `127.0.0.1:port`.
pub(crate) fn answers(port: u16) -> bool {
    let to = Duration::from_millis(200);
    let Ok(mut s) = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), to) else {
        return false;
    };
    // The port answered whether or not the listener took the bytes.
    let _ = s.write_all(CHECK);
    true
}

/// `n` random bytes as hex.
pub(crate) fn nonce(n: usize) -> Result<String> {
    let mut bytes = vec![0u8; n];
    getrandom::fill(&mut bytes).map_err(|e| anyhow!("no randomness: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// `s` with every byte but `A-Za-z0-9-._~` percent-encoded.
pub(crate) fn pct_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// `s` percent-decoded; a `%` without two hex digits stays as is, as in a browser. `None` on bytes
/// that aren't UTF-8.
pub(crate) fn pct_decode(s: &str) -> Option<String> {
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        let hex = b
            .get(i + 1..i + 3)
            .filter(|h| b[i] == b'%' && h.iter().all(u8::is_ascii_hexdigit));
        if let Some(hex) = hex {
            out.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Constant-time, so the token can't be guessed a byte at a time.
pub(crate) fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Peek a request's head, so tungstenite can still read it for a websocket: the head, or `None`
/// when the client closes or stalls, sends a head over `MAX_HEAD` (answered 431), or is `answers`'s
/// check.
pub(crate) fn peek_head(stream: &mut TcpStream) -> Result<Option<Vec<u8>>> {
    let head = peek_head_bytes(stream)?;
    match &head {
        Some(h) if h == CHECK => {
            tracing::trace!("a port check");
            return Ok(None);
        }
        Some(h) => tracing::debug!(request = %request_line(h), "request"),
        None => {}
    }
    Ok(head)
}

/// A head's method and path, with no query: the query can hold a token.
pub(crate) fn request_line(head: &[u8]) -> String {
    let line = String::from_utf8_lossy(head.split(|b| *b == b'\r').next().unwrap_or_default())
        .into_owned();
    let mut words = line.split(' ');
    let method = words.next().unwrap_or("");
    let path = words.next().unwrap_or("").split('?').next().unwrap_or("");
    format!("{method} {path}")
}

/// The next request's head on a kept connection (see `peek_head`): `None` when the client closes
/// the connection, or sends nothing for `KEEP_ALIVE`.
pub(crate) fn next_head(stream: &mut TcpStream) -> Result<Option<Vec<u8>>> {
    stream.set_read_timeout(Some(KEEP_ALIVE))?;
    match stream.peek(&mut [0]) {
        Ok(0) => {
            tracing::debug!("the client closed the connection");
            return Ok(None);
        }
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            tracing::debug!("the connection idled for 60 s");
            return Ok(None);
        }
        Err(e) if reset(&e) => {
            tracing::debug!("the client reset the connection");
            return Ok(None);
        }
        r => r?,
    };
    peek_head(stream)
}

/// The client ended the connection with a reset: a normal end, as a close.
fn reset(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
    )
}

fn peek_head_bytes(stream: &mut TcpStream) -> Result<Option<Vec<u8>>> {
    stream.set_read_timeout(Some(HEAD_TIMEOUT))?;
    let deadline = Instant::now() + HEAD_TIMEOUT;
    let mut buf = vec![0u8; MAX_HEAD];
    loop {
        let n = match stream.peek(&mut buf) {
            // The read timeout: no byte within `HEAD_TIMEOUT`.
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                tracing::debug!(bytes = 0, "no full head within 5 s");
                return Ok(None);
            }
            Err(e) if reset(&e) => {
                tracing::debug!("the client reset the connection");
                return Ok(None);
            }
            r => r?,
        };
        if n == 0 {
            tracing::debug!("the connection closed before its head");
            return Ok(None);
        }
        if let Some(i) = buf[..n].windows(4).position(|w| w == b"\r\n\r\n") {
            buf.truncate(i + 4);
            return Ok(Some(buf));
        }
        if n == buf.len() {
            respond(stream, "431 Request Header Fields Too Large", None)?;
            return Ok(None);
        }
        if Instant::now() >= deadline {
            tracing::debug!(bytes = n, "no full head within 5 s");
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Header `name`'s value in a request head.
pub(crate) fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

/// A request from another site's page that isn't a navigation: a subresource or a `fetch`.
pub(crate) fn foreign_subresource(head: &str) -> bool {
    let site = header(head, "Sec-Fetch-Site").unwrap_or("");
    (site.eq_ignore_ascii_case("cross-site") || site.eq_ignore_ascii_case("same-site"))
        && !header(head, "Sec-Fetch-Mode").is_some_and(|m| m.eq_ignore_ascii_case("navigate"))
}

/// The hosts a page of Laura's servers loads at; #163 adds its hosts here.
pub(crate) const PAGE_HOSTS: [&str; 2] = ["127.0.0.1", "localhost"];

/// Whether `origin` is the page that the server on `port` serves. Checked against our own address:
/// under DNS rebinding, Host carries the attacker's domain.
pub(crate) fn our_origin(origin: Option<&str>, port: u16) -> bool {
    origin.is_some_and(|o| PAGE_HOSTS.iter().any(|h| o == format!("http://{h}:{port}")))
}

/// Whether a response leaves its connection open for the client's next request.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Connection {
    Close,
    KeepAlive,
}

impl Connection {
    /// The `Connection` header's value.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Connection::Close => "close",
            Connection::KeepAlive => "keep-alive",
        }
    }
}

/// `KeepAlive` only for an HTTP/1.1 `GET` with no body and no `Connection: close`. Laura reads no
/// request body, so the body's bytes would read as the next head; Laura answers `HEAD` with a body,
/// which the client would read as the next response.
pub(crate) fn connection(head: &str) -> Connection {
    let line = head.lines().next().unwrap_or_default();
    let close = header(head, "Connection")
        .is_some_and(|c| c.split(',').any(|t| t.trim().eq_ignore_ascii_case("close")));
    let keep = line.starts_with("GET ")
        && line.ends_with(" HTTP/1.1")
        && header(head, "Content-Length").is_none()
        && header(head, "Transfer-Encoding").is_none()
        && !close;
    if keep {
        Connection::KeepAlive
    } else {
        Connection::Close
    }
}

/// A response that closes the connection: the Laura server and the CDP proxy answer one request on
/// each connection.
pub(crate) fn respond(
    stream: &mut TcpStream,
    status: &str,
    body: Option<(&str, &[u8])>,
) -> Result<()> {
    respond_as(stream, status, body, Connection::Close)
}

pub(crate) fn respond_as(
    stream: &mut TcpStream,
    status: &str,
    body: Option<(&str, &[u8])>,
    conn: Connection,
) -> Result<()> {
    respond_framed(stream, status, body, conn, &CSP)
}

/// `respond_as` with the policy `csp`, for a page that another page may frame.
pub(crate) fn respond_framed(
    stream: &mut TcpStream,
    status: &str,
    body: Option<(&str, &[u8])>,
    conn: Connection,
    csp: &str,
) -> Result<()> {
    let (mime, body) = body.unwrap_or(("text/plain", b""));
    tracing::debug!(status, bytes = body.len(), "reply");
    let charset = if mime.starts_with("text/") {
        "; charset=utf-8"
    } else {
        ""
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {mime}{charset}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: {REFERRER_POLICY}\r\n\
         Content-Security-Policy: {csp}\r\nConnection: {}\r\n\r\n",
        body.len(),
        conn.as_str()
    )?;
    stream.write_all(body)?;
    Ok(())
}
