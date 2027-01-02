//! The client tests' rig (#228): a page of Laura's in a headless Chrome of the test's, so a test
//! presses the user's keys and reads what the page shows: the web app, which is the workspace's
//! only view (a second view would take the workspace over), or the Laura server's page. Included
//! with `#[path]` by `tests/client.rs` and `tests/serve_page.rs`.
//!
//! The rig's JS reads the client's top-level names: see the note at the end of `state.js`.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use laura::browser::Browser;
use serde_json::{Value, json};

use crate::browser_rig::Keystroke;
use crate::common;
use crate::rig::Rig;

pub const F12: Keystroke = ("F12", "F12", 123, 0, "");
pub const ENTER: Keystroke = ("Enter", "Enter", 13, 0, "\r");
pub const CTRL_ENTER: Keystroke = ("Enter", "Enter", 13, 2, "");
pub const SHIFT_ENTER: Keystroke = ("Enter", "Enter", 13, 8, "\r");
pub const TAB: Keystroke = ("Tab", "Tab", 9, 0, "");
pub const ESCAPE: Keystroke = ("Escape", "Escape", 27, 0, "");
pub const CTRL_H: Keystroke = ("h", "KeyH", 72, 2, "");
pub const CTRL_BACKQUOTE: Keystroke = ("`", "Backquote", 192, 2, "");
pub const CTRL_PERIOD: Keystroke = (".", "Period", 190, 2, "");
pub const CTRL_SHIFT_UP: Keystroke = ("ArrowUp", "ArrowUp", 38, 10, "");
pub const CTRL_SHIFT_DOWN: Keystroke = ("ArrowDown", "ArrowDown", 40, 10, "");
pub const CTRL_R: Keystroke = ("r", "KeyR", 82, 2, "");
pub const CTRL_P: Keystroke = ("p", "KeyP", 80, 2, "");
pub const CTRL_Q: Keystroke = ("q", "KeyQ", 81, 2, "");
pub const SHIFT_S: Keystroke = ("S", "KeyS", 83, 8, "S");
pub const C: Keystroke = ("c", "KeyC", 67, 0, "c");
pub const N: Keystroke = ("n", "KeyN", 78, 0, "n");
pub const R: Keystroke = ("r", "KeyR", 82, 0, "r");
pub const ARROW_RIGHT: Keystroke = ("ArrowRight", "ArrowRight", 39, 0, "");
pub const HOME: Keystroke = ("Home", "Home", 36, 0, "");

/// The rig's init script, run before the page's own scripts:
/// - each error, unhandled rejection and `console.error` of the page, in `window.__errors`;
/// - the page's last 100 events, in `window.__events` as `<ms> <type> <detail>` lines, which
///   a failed test prints (`Client`'s drop): the pointer, the keys, the window's focus, each focus
///   move with the element that had or gets the focus (`focusin`, `focusout`), the frames'
///   messages, the websocket's construction (its path), `open`, `error` and `close` (with the
///   code), its text frames both ways, each `ResizeObserver` callback with its
///   targets' sizes, each `console.log`, `info` and `warn` line, and each error.
const INIT: &str = "(() => {
  const errors = window.__errors = [], error = console.error;
  addEventListener('error', e => errors.push(String(e.message)));
  addEventListener('unhandledrejection', e => errors.push('unhandled rejection: ' + e.reason));
  console.error = (...a) => (errors.push(a.join(' ')), error(...a));
  const events = window.__events = [];
  const log = (type, detail) => {
    events.push(Math.round(performance.now()) + ' ' + type + ' ' + detail);
    if (events.length > 100) events.shift();
  };
  // Laura's browser writes no page's console line to Chrome's log (#296). No query: the page's
  // own holds the token.
  for (const level of ['log', 'info', 'warn']) {
    const f = console[level];
    console[level] = (...a) => (log('console.' + level, a.join(' ').replaceAll(location.search, '')), f(...a));
  }
  const el = t => t instanceof Element
    ? t.tagName.toLowerCase() + (t.id ? '#' + t.id : '') + ' in ' + (t.closest('.pane')?.id ?? '-')
    : String(t);
  for (const type of ['pointerdown', 'pointerup', 'click', 'keydown'])
    addEventListener(type, e => log(type, el(e.target) + (e.key ? ' ' + e.key : '')), true);
  for (const type of ['blur', 'focus'])
    addEventListener(type, e => e.target === window && log(type, el(document.activeElement)));
  // Each focus move inside the page, from what to what (#305).
  for (const type of ['focusin', 'focusout'])
    addEventListener(type, e => log(type, el(e.target) + ' related ' + el(e.relatedTarget)), true);
  addEventListener('message', e => e.data?.laura && log('message', e.data.laura));
  // Each observer's callback, with its targets' sizes, so an error shows which loop it ends.
  const size = t => el(t) + '.' + t.className + ' ' + t.offsetWidth + 'x' + t.offsetHeight;
  window.ResizeObserver = class extends ResizeObserver {
    constructor(f) {
      super((es, o) => (log('resize', es.map(e => size(e.target)).join(', ')), f(es, o)));
    }
  };
  addEventListener('error', e => log('error', e.message));
  // Laura's frames name themselves in `t`; the view's, by their first key (`act`, `size`, `view`).
  const field = d => { try { const m = JSON.parse(d); return m.t ?? (m.act ? 'act ' + m.act : Object.keys(m)[0]); } catch { return '?'; } };
  window.WebSocket = class extends WebSocket {
    constructor(...a) {
      super(...a);
      // The path only: the query holds the token.
      log('ws', 'new ' + new URL(a[0], location).pathname);
      this.addEventListener('open', () => log('ws', 'open'));
      this.addEventListener('error', () => log('ws', 'error'));
      this.addEventListener('close', e => log('ws', 'close ' + e.code + (e.wasClean ? '' : ' unclean')));
      this.addEventListener('message', e => typeof e.data === 'string' && log('ws<', field(e.data)));
    }
    send(d) {
      if (typeof d === 'string') log('ws>', field(d));
      super.send(d);
    }
  };
})()";

/// The web app has its layout and the shell's pane.
const PAINTED: &str = "layout !== null && document.getElementById('p0') !== null";

/// The shell's xterm buffer, one string per line.
pub const SHELL_LINES: &str = "(() => { const b = terms.get(0).buffer.active;
  return Array.from({length: b.length}, (_, i) => b.getLine(i).translateToString(true)); })()";

/// A function of a selector: for each quote it finds, the px between the quote's last child and
/// the quote's inner bottom edge. A quote that ends with its text gives 0.
pub const QUOTE_BANDS: &str = "(sel => [...document.querySelectorAll(sel)].map(q => {
  const s = getComputedStyle(q), last = q.lastElementChild.getBoundingClientRect().bottom;
  return Math.round(q.getBoundingClientRect().bottom - last - parseFloat(s.paddingBottom) - parseFloat(s.borderBottomWidth));
}))";

/// A page of Laura's in a headless Chrome. Drop kills Chrome and deletes its profile.
pub struct Client {
    browser: Browser,
    /// After `browser`, so it drops once Chrome exits: Windows holds the file open until then.
    _net_log: NetLog,
    session: String,
    /// The page's session and target messages from Chrome: what went wrong on the network, which
    /// the page can't read (#296). See `Network`. `network`, and each poll of `until`, drain it.
    net: Receiver<Value>,
    network: RefCell<Network>,
}

/// What Chrome reported about the page's network and its renderer, from `Client::net`. URLs have
/// no query: the page's own URL and its socket's hold the token.
#[derive(Default)]
struct Network {
    /// Request id → URL, for each request and websocket.
    urls: HashMap<String, String>,
    /// Requests sent with no `loadingFinished` or `loadingFailed` yet, by request id.
    unfinished: HashMap<String, String>,
    /// Chrome's id of each connection that brought a response from Laura, with the URLs it brought
    /// in order: on Windows, each closed connection holds a port in `TIME_WAIT` (#296).
    connections: BTreeMap<u64, Vec<String>>,
    /// The URL of each response whose `Connection` header isn't `keep-alive`: Laura closed its
    /// connection after it.
    closed: Vec<String>,
    /// Each problem in Chrome's order: a failed request with Chrome's error, an HTTP status of 400
    /// or more, a websocket's failed handshake, frame error or close, Chrome's own error or
    /// warning (`Log`: CSP, network, security), an error reply to a command the rig sent without
    /// waiting (`Page.navigate`), and the renderer's crash or the session's detach.
    problems: Vec<Value>,
}

impl Network {
    fn add(&mut self, m: &Value) {
        let p = &m["params"];
        let id = p["requestId"].as_str().unwrap_or_default().to_string();
        let url = |u: &Value| {
            u.as_str()
                .unwrap_or_default()
                .split('?')
                .next()
                .map(String::from)
        };
        let problem = match m["method"].as_str() {
            Some("Network.requestWillBeSent") => {
                let u = url(&p["request"]["url"]).unwrap_or_default();
                self.unfinished.insert(id.clone(), u.clone());
                self.urls.insert(id, u);
                None
            }
            Some("Network.webSocketCreated") => {
                self.urls.insert(id, url(&p["url"]).unwrap_or_default());
                None
            }
            Some("Network.loadingFinished") => {
                self.unfinished.remove(&id);
                None
            }
            Some("Network.loadingFailed") => {
                self.unfinished.remove(&id);
                let why = match p["blockedReason"].as_str() {
                    Some(b) => json!(b),
                    None if p["canceled"] == json!(true) => json!("canceled"),
                    None => Value::Null,
                };
                Some(json!({"failed": self.urls.get(&id), "error": p["errorText"], "why": why}))
            }
            Some("Network.responseReceived") => {
                let r = &p["response"];
                if let (Some(u), Some(c)) = (url(&r["url"]), r["connectionId"].as_f64())
                    && u.starts_with("http")
                {
                    let keep = r["headers"].as_object().is_some_and(|h| {
                        h.iter()
                            .any(|(k, v)| k.eq_ignore_ascii_case("connection") && v == "keep-alive")
                    });
                    if !keep {
                        self.closed.push(u.clone());
                    }
                    self.connections.entry(c as u64).or_default().push(u);
                }
                (r["status"].as_u64() >= Some(400))
                    .then(|| json!({"status": r["status"], "url": self.urls.get(&id)}))
            }
            Some("Network.webSocketHandshakeResponseReceived")
                if p["response"]["status"] != json!(101) =>
            {
                Some(json!({"ws": self.urls.get(&id), "status": p["response"]["status"]}))
            }
            Some("Network.webSocketFrameError") => {
                Some(json!({"ws": self.urls.get(&id), "error": p["errorMessage"]}))
            }
            Some("Network.webSocketClosed") => {
                Some(json!({"ws": self.urls.get(&id), "closed": true}))
            }
            Some("Log.entryAdded")
                if p["entry"]["level"] != json!("info")
                    && p["entry"]["level"] != json!("verbose") =>
            {
                let e = &p["entry"];
                Some(
                    json!({"log": e["level"], "source": e["source"], "text": e["text"], "url": url(&e["url"])}),
                )
            }
            Some("Inspector.targetCrashed") => Some(json!({"crashed": true})),
            Some("Inspector.detached") => Some(json!({"detached": p["reason"]})),
            Some("Target.detachedFromTarget") => Some(json!({"detached": "target"})),
            // A reply to a command the rig sent without waiting.
            None if m.get("error").is_some() || m["result"]["errorText"].is_string() => Some(
                json!({"reply": m["id"], "error": m.get("error").unwrap_or(&m["result"]["errorText"])}),
            ),
            _ => None,
        };
        self.problems.extend(problem);
    }
}

impl Drop for Client {
    /// A failed test prints the page's load, its network's problems (`Network`), the page's errors
    /// and last events (see `INIT`), the browser's processes, and on Windows the host's TCP
    /// connections (`sockets`), also for a plain `assert!`. Each read returns a value on an error,
    /// so the drop doesn't panic again.
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!(
                "the page's load: {}\nthe page's network: {}\nthe page's errors: {}\n\
                 the page's last events:\n{}\nthe browser's processes:{}{}",
                self.load(),
                self.network(),
                self.errors(),
                self.events(),
                self.processes(),
                sockets()
            );
        }
    }
}

/// Chrome's network log (`--log-net-log`) in `log_dir()/net/`, kept only for a failed test: it
/// holds each socket and request of Chrome's, which CDP's `Network` misses (#296). CI keeps the
/// folder; `print_logs` skips it.
struct NetLog(PathBuf);

impl NetLog {
    fn new() -> NetLog {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = common::log_dir().join("net");
        std::fs::create_dir_all(&dir).expect("the target dir is writable");
        NetLog(dir.join(format!(
            "chrome-net-{}-{}.json",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        )))
    }

    fn arg(&self) -> String {
        format!("--log-net-log={}", self.0.display())
    }
}

impl Drop for NetLog {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        // Windows keeps the file locked until Chrome's network process exits, as `Proc`'s profile.
        for _ in 0..50 {
            if std::fs::remove_file(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }
}

/// On Windows, the host's TCP connections on 127.0.0.1, counted by state and owning process, and
/// the host's dynamic port range: #296's `net::ERR_NO_BUFFER_SPACE` points at a host that ran out
/// of sockets. The error's text
/// when PowerShell fails; nothing on another OS. `Client`'s drop and each "Chrome didn't start"
/// in `Client::launch` print it.
fn sockets() -> String {
    if !cfg!(windows) {
        return String::new();
    }
    const SCRIPT: &str = "Get-NetTCPConnection \
        | Where-Object { $_.LocalAddress -eq '127.0.0.1' -or $_.RemoteAddress -eq '127.0.0.1' } \
        | Group-Object State, OwningProcess | Sort-Object Count -Descending \
        | Format-Table Count, Name, @{n='Process'; e={(Get-Process -Id $_.Group[0].OwningProcess -ErrorAction SilentlyContinue).ProcessName}} -AutoSize \
        | Out-String -Width 200; \
        netsh int ipv4 show dynamicport tcp";
    match std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", SCRIPT])
        .output()
    {
        Ok(o) => format!(
            "\nthe host's TCP connections on 127.0.0.1:\n{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
        Err(e) => format!("\nthe host's TCP connections on 127.0.0.1: PowerShell didn't run: {e}"),
    }
}

impl Client {
    /// `r`'s web app in a new headless Chrome at 1280×800, once the client paints its layout.
    #[track_caller]
    pub fn open(r: &mut Rig, chrome: &Path) -> Client {
        let url = r.web.url().to_string();
        let c = Client::launch(chrome, &url, || {
            r.pump();
        });
        c.until(r, "the layout", PAINTED);
        c
    }

    /// A new headless Chrome at 1280×800 that loads `url`; `pump` runs while Chrome starts, since
    /// a page that Laura serves loads only while the test pumps.
    #[track_caller]
    pub fn launch(chrome: &Path, url: &str, mut pump: impl FnMut()) -> Client {
        // Chrome can route a fast press and its release to different processes when an HTML
        // page's sandboxed frame runs in its own; the user's own browser runs the web app, and
        // Laura relies only on `postMessage` across the frame.
        let net_log = NetLog::new();
        let start = Browser::launch(chrome, &["IsolateSandboxedIframes"], &[net_log.arg()]);
        let t0 = Instant::now();
        let browser = loop {
            if let Some(res) = start.poll() {
                break res.unwrap_or_else(|e| {
                    panic!(
                        "Chrome didn't start: {:#}\n{}{}",
                        e.reason,
                        e.output,
                        sockets()
                    )
                });
            }
            // Past Laura's own 60 s limit, so a failed start reports its cause and Chrome's output.
            assert!(
                t0.elapsed() < Duration::from_secs(75),
                "Chrome didn't start{}",
                sockets()
            );
            pump();
        };
        let cdp = &browser.cdp;
        let target = cdp
            .call(
                "Target.createTarget",
                json!({"url": "about:blank", "newWindow": true, "width": 1280, "height": 800}),
                None,
            )
            .expect("a page");
        let attached = cdp
            .call(
                "Target.attachToTarget",
                json!({"targetId": target["targetId"], "flatten": true}),
                None,
            )
            .expect("a session");
        let session: String = attached["sessionId"].as_str().expect("a session id").into();
        let (tx, net) = channel();
        cdp.route(&session, tx.clone());
        // The browser's own messages about the page, such as `Target.detachedFromTarget`.
        cdp.route(target["targetId"].as_str().expect("a target id"), tx);
        let c = Client {
            browser,
            _net_log: net_log,
            session,
            net,
            network: RefCell::default(),
        };
        // A background page has no focused element for the keys to reach.
        c.call(
            "Emulation.setFocusEmulationEnabled",
            json!({"enabled": true}),
        );
        // Chrome takes the OS's motion setting, which reduces motion on the macOS and Windows runners.
        c.call(
            "Emulation.setEmulatedMedia",
            json!({"features": [{"name": "prefers-reduced-motion", "value": "no-preference"}]}),
        );
        c.call("Page.enable", json!({}));
        for domain in ["Network", "Log", "Inspector"] {
            c.call(&format!("{domain}.enable"), json!({}));
        }
        c.call(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({"source": INIT}),
        );
        // No wait for the reply: a workspace serves its page only while the rig pumps.
        c.browser
            .cdp
            .send("Page.navigate", json!({"url": url}), Some(&c.session));
        c
    }

    /// `method` on the page's session: its result. Only for a call that doesn't wait on Laura.
    #[track_caller]
    pub fn call(&self, method: &str, params: Value) -> Value {
        self.browser
            .cdp
            .call(method, params, Some(&self.session))
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// Each of the browser's processes, as `<type> <id> <cpu s>` lines, from the browser process,
    /// which answers while a page hangs; CDP's error when it doesn't.
    fn processes(&self) -> String {
        match self
            .browser
            .cdp
            .call("SystemInfo.getProcessInfo", json!({}), None)
        {
            Ok(v) => v["processInfo"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| {
                    format!(
                        "\n  {} {} {}",
                        p["type"].as_str().unwrap_or("?"),
                        p["id"],
                        p["cpuTime"]
                    )
                })
                .collect::<String>(),
            Err(e) => format!(" {e:#}"),
        }
    }

    /// `js`'s value, awaited if `js` is a promise; the exception's text when `js` throws, or CDP's
    /// error while the page loads.
    pub fn eval(&self, js: &str) -> Result<Value, String> {
        let v = self
            .browser
            .cdp
            .call(
                "Runtime.evaluate",
                json!({"expression": js, "returnByValue": true, "awaitPromise": true}),
                Some(&self.session),
            )
            .map_err(|e| e.to_string())?;
        if let Some(x) = v.get("exceptionDetails") {
            let text = x["exception"]["description"]
                .as_str()
                .or(x["text"].as_str());
            return Err(text.unwrap_or("an exception").into());
        }
        Ok(v["result"]["value"].clone())
    }

    /// `eval` in the page's child frame whose URL starts with `prefix`, in a world of its own: `js`
    /// reads the frame's DOM, not its page's names. A frame on another port of 127.0.0.1 is the same
    /// site, so it runs in the page's process and the page's session reaches it. Chrome puts a frame
    /// from another site in its own process, as an `iframe` target: the call attaches to it.
    pub fn eval_in_frame(&self, prefix: &str, js: &str) -> Result<Value, String> {
        let cdp = &self.browser.cdp;
        let targets = cdp
            .call("Target.getTargets", json!({}), None)
            .map_err(|e| e.to_string())?;
        let oopif = targets["targetInfos"].as_array().and_then(|ts| {
            ts.iter().find(|t| {
                t["type"] == "iframe" && t["url"].as_str().is_some_and(|u| u.starts_with(prefix))
            })
        });
        if let Some(t) = oopif {
            let attached = cdp
                .call(
                    "Target.attachToTarget",
                    json!({"targetId": t["targetId"], "flatten": true}),
                    None,
                )
                .map_err(|e| e.to_string())?;
            let session = attached["sessionId"].as_str().unwrap_or_default();
            let v = self.eval_in_world(session, &t["targetId"], js);
            // A detach that fails leaves one more session on a frame the test ends with.
            let _ = cdp.call(
                "Target.detachFromTarget",
                json!({"sessionId": session}),
                None,
            );
            return v;
        }
        let tree = cdp
            .call("Page.getFrameTree", json!({}), Some(&self.session))
            .map_err(|e| e.to_string())?;
        let children = tree["frameTree"]["childFrames"].as_array().cloned();
        let frame = children
            .unwrap_or_default()
            .into_iter()
            .find(|f| {
                f["frame"]["url"]
                    .as_str()
                    .is_some_and(|u| u.starts_with(prefix))
            })
            .ok_or_else(|| format!("no frame at {prefix}"))?;
        self.eval_in_world(&self.session, &frame["frame"]["id"], js)
    }

    /// `js` in a new isolated world of the frame `frame`, on the session `session`.
    fn eval_in_world(&self, session: &str, frame: &Value, js: &str) -> Result<Value, String> {
        let cdp = &self.browser.cdp;
        let world = cdp
            .call(
                "Page.createIsolatedWorld",
                json!({"frameId": frame}),
                Some(session),
            )
            .map_err(|e| e.to_string())?;
        let v = cdp
            .call(
                "Runtime.evaluate",
                json!({"expression": js, "returnByValue": true, "awaitPromise": true,
                       "contextId": world["executionContextId"]}),
                Some(session),
            )
            .map_err(|e| e.to_string())?;
        match v.get("exceptionDetails") {
            Some(x) => Err(x["text"].as_str().unwrap_or("an exception").into()),
            None => Ok(v["result"]["value"].clone()),
        }
    }

    /// Pump `r` until `js` is truthy, and return its value; fail after `common::DEADLINE` with
    /// `what` and `js`'s last value or error.
    #[track_caller]
    pub fn until(&self, r: &mut Rig, what: &str, js: &str) -> Value {
        self.wait(what, js, || {
            r.pump();
        })
    }

    /// `until` with `pump` in place of the rig's pump.
    #[track_caller]
    pub fn wait(&self, what: &str, js: &str, mut pump: impl FnMut()) -> Value {
        let t0 = Instant::now();
        loop {
            pump();
            // Drain `net`, so that Chrome's frame events don't pile up while a test passes.
            self.network();
            let last = match self.eval(js) {
                Ok(v)
                    if !matches!(&v, Value::Null | Value::Bool(false))
                        && v != json!(0)
                        && v != json!("") =>
                {
                    return v;
                }
                Ok(v) => v.to_string(),
                Err(e) => e,
            };
            // A failed wait prints the page's records (`Drop`).
            assert!(
                t0.elapsed() < common::DEADLINE,
                "timed out: {what}; the last result: {last}"
            );
        }
    }

    /// The page's URL, its `readyState`, and each resource's URL, status and ms: `about:blank`
    /// shows a navigation that never committed (#296). Read only after a failure, as `events`.
    pub fn load(&self) -> Value {
        self.eval(
            "({href: location.href, state: document.readyState, resources: \
             performance.getEntriesByType('resource').map(e => \
             [e.name, e.responseStatus, Math.round(e.duration)])})",
        )
        .unwrap_or_else(Value::String)
    }

    /// The page's network problems so far, and the requests that haven't finished (`Network`):
    /// `{"problems": [...], "unfinished": [url, ...], "connections": {id: [url, ...]},
    /// "closed": [url, ...]}`, with the URLs that each of Chrome's connections brought, and the
    /// responses after which Laura closed the connection.
    pub fn network(&self) -> Value {
        let mut n = self.network.borrow_mut();
        for m in self.net.try_iter() {
            n.add(&m);
        }
        json!({
            "problems": n.problems,
            "unfinished": n.unfinished.values().collect::<Vec<_>>(),
            "connections": n.connections,
            "closed": n.closed,
        })
    }

    /// The page's errors so far (see `INIT`).
    pub fn errors(&self) -> Value {
        self.eval("window.__errors").unwrap_or(Value::Null)
    }

    /// The page's last events, one per line (see `INIT`); read only after a failure, such as in an
    /// `assert`'s message, since each eval changes the timing.
    pub fn events(&self) -> String {
        self.eval("window.__events.join('\\n')")
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default()
    }

    /// `k`'s press and release: `key`, `code`, the virtual key code, CDP's modifiers and the text.
    pub fn press(&self, (key, code, key_code, mods, text): Keystroke) {
        let down = if text.is_empty() {
            "rawKeyDown"
        } else {
            "keyDown"
        };
        for kind in [down, "keyUp"] {
            self.call(
                "Input.dispatchKeyEvent",
                json!({"type": kind, "key": key, "code": code, "windowsVirtualKeyCode": key_code,
                       "modifiers": mods, "text": if kind == "keyUp" { "" } else { text }}),
            );
        }
    }

    /// A left click at `x`, `y` CSS px from the viewport's top left: press and release, so the
    /// click moves the DOM focus as the user's click does.
    pub fn click(&self, x: f64, y: f64) {
        self.mouse("mousePressed", (x, y), 1, 1);
        self.mouse("mouseReleased", (x, y), 0, 1);
    }

    /// A left drag from `from` to `to`, in CSS px from the viewport's top left, in one move: a
    /// resize the client sends during the drag can't land after the release's.
    pub fn drag(&self, from: (f64, f64), to: (f64, f64)) {
        self.drag_hold(from, to);
        self.release(to);
    }

    /// `drag` without the release: the user still holds the button at `to`.
    pub fn drag_hold(&self, from: (f64, f64), to: (f64, f64)) {
        // The pointer comes to the point first, as the user's does.
        self.mouse("mouseMoved", from, 0, 1);
        self.mouse("mousePressed", from, 1, 1);
        self.hold_to(to);
    }

    /// The pointer moves to `to` with the left button held, as during a drag.
    pub fn hold_to(&self, to: (f64, f64)) {
        self.mouse("mouseMoved", to, 1, 1);
    }

    /// The pointer moves to `x`, `y` CSS px from the viewport's top left, with no button held.
    pub fn hover(&self, x: f64, y: f64) {
        self.mouse("mouseMoved", (x, y), 0, 1);
    }

    /// The release of a [`Client::drag_hold`] at `to`.
    pub fn release(&self, to: (f64, f64)) {
        self.mouse("mouseReleased", to, 0, 1);
    }

    /// The rig's one pointer sender, as a mouse sends: `buttons` holds the left button from the
    /// press to the release.
    fn mouse(&self, kind: &str, (x, y): (f64, f64), buttons: u8, count: u8) {
        self.call(
            "Input.dispatchMouseEvent",
            json!({"type": kind, "x": x, "y": y, "button": "left", "buttons": buttons, "clickCount": count}),
        );
    }

    /// A left double-click at `x`, `y` CSS px from the viewport's top left.
    pub fn double_click(&self, x: f64, y: f64) {
        self.clicks(x, y, 2);
    }

    /// A left triple-click at `x`, `y` CSS px from the viewport's top left.
    pub fn triple_click(&self, x: f64, y: f64) {
        self.clicks(x, y, 3);
    }

    fn clicks(&self, x: f64, y: f64, clicks: u8) {
        self.hover(x, y);
        for count in 1..=clicks {
            self.mouse("mousePressed", (x, y), 1, count);
            self.mouse("mouseReleased", (x, y), 0, count);
        }
    }

    /// The page's viewport at `width`×`height` CSS px, as a window of that size shows it.
    pub fn resize(&self, width: u32, height: u32) {
        self.call(
            "Emulation.setDeviceMetricsOverride",
            json!({"width": width, "height": height, "deviceScaleFactor": 0, "mobile": false}),
        );
        // Chrome fires `resize` at its next rendering step, which can come after the test's next
        // check under load; that step runs before the second frame's callbacks.
        let frames = "new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))";
        self.eval(frames).expect("the page's resize");
    }

    /// The page's locale, as the user's system sets it: the clock and the date formats follow it.
    pub fn set_locale(&self, locale: &str) {
        self.call("Emulation.setLocaleOverride", json!({ "locale": locale }));
    }

    /// `s`, typed into the focused element as an input method types it.
    pub fn type_text(&self, s: &str) {
        self.call("Input.insertText", json!({"text": s}));
    }

    /// `Ctrl+P`, then pane `id`: the pane selector focuses the pane, in Laura and in the web app.
    #[track_caller]
    pub fn focus(&self, r: &mut Rig, id: u64) {
        self.press(CTRL_P);
        self.until(
            r,
            "the pane selector",
            "!document.getElementById('popup').hidden",
        );
        self.type_text(&id.to_string());
        self.until(
            r,
            "the focus",
            &format!(
                "document.getElementById('popup').hidden && layout.focus === {id} && !acts.length"
            ),
        );
        assert_eq!(r.tab.focus, id, "Laura's focus");
    }
}
