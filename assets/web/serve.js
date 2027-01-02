// The Laura server's page: the rail, the side nav, the list of the running workspaces, the form
// that starts one, each workspace that the user shows, in its own frame, and Sessions, the past
// sessions that Laura's journals hold.
// Every text from Laura (a session label, a folder, an error) goes in as text, never as HTML.
const $ = id => document.getElementById(id);
// A browser can block storage; the page then starts at `~` and Shell.
const store = {
  get: k => { try { return localStorage.getItem(k); } catch { return null; } },
  set: (k, v) => { try { localStorage.setItem(k, v); return true; } catch { return false; } },
};
// The key comes in the printed address once; the page keeps it for this address only.
const given = new URLSearchParams(location.search).get("t");
// Blocked storage: the key stays in the address, so a reload still has the key.
if (given && store.set("laura-key", given)) history.replaceState(null, "", "/");
const key = given ?? store.get("laura-key") ?? "";
const api = (url, opts = {}) => fetch(url, { ...opts, headers: { "X-Laura-Key": key } });
const el = (tag, cls, text) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
};
const label = r => r.title ?? r.root.split(/[\\/]/).filter(Boolean).at(-1) ?? r.root;

let list = [], sent = "", known = null, events = null;
// Sessions: whether the page shows it, the sessions of the last search, the folder filter (null for
// All folders), the chosen session's id, and the session that the page shows.
let sview = false, slist = [], sfolder = null, scur = null, sshown = null;
// The side nav: pinned beside the page, condensed to the rail, or floating over the page from the
// condensed rail. The browser keeps the pin for the Laura server's address.
let sideNav = store.get("laura-pin") === "pin" ? "pinned" : "condensed";

// One of the three screens: the list, how to start Laura (no key), or the stopped card. The gate
// and the stopped card show over the page, so a shown workspace goes behind them.
function show(screen) {
  if (screen !== "signed") (hideStage(), (sview = false));
  $("rail").hidden = $("navp").hidden = screen !== "signed";
  $("gate").hidden = screen !== "gate";
  $("stopped").hidden = screen !== "stopped";
  paintView();
}

// Sessions or the list of the workspaces, beside the rail.
function paintView() {
  const signed = !$("rail").hidden;
  $("signed").hidden = $("footline").hidden = !signed || sview;
  $("snav").hidden = $("sessions").hidden = !signed || !sview;
  // The folder popover sits in the top layer, outside `#snav`, so it hides with Sessions here.
  if ($("snav").hidden) $("sfpop").hidePopover();
  document.body.classList.toggle("sessions", sview);
  $("sstab").classList.toggle("on", sview);
  $("wstab").classList.toggle("on", !sview);
  paintRail();
}

async function load() {
  let res;
  try {
    res = await api("/workspaces");
  } catch {
    return show("stopped");
  }
  if (!res.ok) return show("gate");
  $("version").textContent = `Laura ${res.headers.get("X-Laura-Version") ?? ""}`;
  show("signed");
  const text = await res.text();
  // The stream sends the whole list when it connects: an open stream has a newer list than this
  // reply, and a stream opened after this paint sends one too.
  if (events) return;
  apply(text);
  if (!document.hidden) events = listen();
}

// Laura pushes each change of the list. `EventSource` sends no header, so the key goes in the
// query; `EventSource` reconnects by itself, and an error shows the stopped card or the gate.
function listen() {
  const es = new EventSource(`/events?t=${encodeURIComponent(key)}`);
  es.onmessage = e => apply(e.data);
  es.onerror = load;
  // A list read that failed while the stream was down showed the stopped card; the stream that
  // connects again shows that the Laura server runs.
  es.onopen = () => $("stopped").hidden || show("signed");
  return es;
}

// A browser opens at most 6 connections to one address, and a stream holds one until it closes: a
// hidden page closes its stream, and gets the list again when it shows.
document.addEventListener("visibilitychange", () => {
  if (!document.hidden) return load();
  events?.close();
  events = null;
});

// The list as Laura sent it: the frames of the workspaces that ended go, and the rows paint.
function apply(text) {
  if (text === sent) return;
  sent = text;
  list = JSON.parse(text);
  // Only a workspace that left the list: a workspace that started after this list was read is not
  // in it yet.
  for (const [url, f] of frames) {
    if (known?.has(url) && !list.some(r => r.url === url)) (f.remove(), frames.delete(url));
  }
  if (![...frames.values()].some(f => !f.classList.contains("off"))) {
    $("stage").hidden = true;
    paintTab(null);
  }
  paintList();
  paintChrome();
}

// Each workspace that the page showed, in its own frame. A hidden frame stays live, so the user
// comes back to the workspace as they left it.
const frames = new Map();

function showWorkspace(url) {
  leaveSessions();
  let f = frames.get(url);
  if (!f) {
    f = el("iframe");
    const src = new URL(url);
    src.searchParams.set("framed", "1");
    f.src = src.href;
    f.allow = "clipboard-read; clipboard-write";
    frames.set(url, f);
    $("stage").append(f);
  }
  for (const g of frames.values()) g.classList.toggle("off", g !== f);
  $("stage").hidden = false;
  frames.forEach(tell);
  paintTab(f);
  paintChrome();
  f.focus();
}

// Each frame stays live behind the list.
function hideStage() {
  for (const f of frames.values()) f.classList.add("off");
  $("stage").hidden = true;
  frames.forEach(tell);
  paintTab(null);
}

function showList() {
  leaveSessions();
  hideStage();
  paintChrome();
  load();
}

// A request to start a workspace (`+`, or New workspace… in a frame): the start form, ready for
// a folder, with no error or folder browser of the last start.
function showStart() {
  showList();
  $("err").hidden = true;
  browse(false);
  $("folder").focus();
  $("folder").select();
}

const isShown = f => !f.classList.contains("off") && !$("stage").hidden;

// Tell a framed workspace whether the user sees it: only the shown one counts as a visit. A frame
// that has not loaded yet drops the message, and learns at its first tab title.
const tell = f => f.contentWindow?.postMessage({ shown: isShown(f) }, new URL(f.src).origin);

// The browser tab: the shown workspace's title and icon, as the workspace sent them, or the list's.
const tabIcon = document.querySelector("link[rel=icon]");
function paintTab(f) {
  document.title = f?.tab?.title ?? (sview ? "Laura · Sessions" : "Laura · Workspaces");
  const href = f?.tab?.icon ?? "favicon.svg";
  if (tabIcon.getAttribute("href") !== href) tabIcon.href = href;
}

// From a framed workspace: its tab's title and icon, or a move to another workspace or to this
// page's own URL for the list.
addEventListener("message", e => {
  const f = [...frames.values()].find(f => f.contentWindow === e.source);
  if (!f) return;
  if (typeof e.data?.title === "string") onTitle(f, e.data);
  else onOpen(f, e.data?.open);
});

function onTitle(f, { title, icon }) {
  // A frame from another site, as from the page at localhost (#360), drops the focus that
  // `showWorkspace` gave it before it loaded: its first message gives it again. `focus` alone does
  // nothing on the iframe that the page still counts as focused.
  const sameSite = new URL(f.src).hostname === location.hostname;
  if (!sameSite && !f.tab && isShown(f) && document.activeElement === f) {
    f.blur();
    f.focus();
  }
  f.tab = { title, icon: typeof icon === "string" && icon.startsWith("data:image/svg+xml,") ? icon : undefined };
  if (isShown(f)) paintTab(f);
  // The frame now knows the Laura server, so it takes the answer.
  tell(f);
}

function onOpen(f, open) {
  // A hidden frame moves nothing, such as its workspace's end: the list's refresh removes its frame.
  if (!isShown(f)) return;
  let url = null;
  try {
    url = new URL(open);
  } catch {}
  if (url?.protocol !== "http:" || url.hostname !== "127.0.0.1") return;
  // This page's own URL, at 127.0.0.1 or at localhost (#360): workspaces are on other ports.
  if (url.port === location.port) showStart();
  else showWorkspace(open);
}

// A repaint keeps the keyboard focus on the same button of the same workspace.
function keepFocus(box, children) {
  const key = box.contains(document.activeElement) ? document.activeElement.dataset.key : undefined;
  box.replaceChildren(...children);
  if (key) [...box.querySelectorAll("[data-key]")].find(b => b.dataset.key === key)?.focus();
}

function paintList() {
  const rows = list.map(r => {
    const li = el("li", known && !known.has(r.url) ? "sv-new" : "");
    const names = el("div", "sv-names");
    names.append(el("div", r.title ? "sv-t" : "sv-t sv-fallback", label(r)), el("div", "sv-p", `${r.root} · ${r.program}`));
    const open = el("span", "sv-open");
    const here = el("button", "btn", "Open"), tab = el("button", "btn", "↗");
    tab.ariaLabel = tab.dataset.tip = "Open in a new tab";
    here.dataset.key = `${r.url} open`;
    tab.dataset.key = `${r.url} tab`;
    here.onclick = () => showWorkspace(r.url);
    tab.onclick = () => window.open(r.url, "_blank", "noopener");
    open.append(here, tab);
    const waiting = r.status === "waiting";
    li.append(el("span", waiting ? "sv-dot w" : "sv-dot"), names);
    if (waiting) li.append(el("span", "sv-wait", "Waiting for you"));
    li.append(open);
    return li;
  });
  known = new Set(list.map(r => r.url));
  keepFocus($("rows"), rows.length ? rows : [el("li", "sv-empty", "No workspaces are running. Start one above.")]);
  $("count").textContent = list.length ? `(${list.length})` : "";
}

// The rail and the side nav, which show while the page shows a workspace too.
function paintChrome() {
  document.body.classList.toggle("pinned", sideNav === "pinned");
  document.body.classList.toggle("float", sideNav === "floating");
  paintRail();
  paintNav();
}

// The Workspaces tab's dot: a workspace waits, and the side nav that would show it is condensed,
// or Sessions hides it.
const railWait = () => (sview || sideNav !== "pinned") && list.some(r => r.status === "waiting");

function paintRail() {
  const p = $("pin"), pinned = sideNav === "pinned";
  p.classList.toggle("on", pinned);
  p.setAttribute("aria-pressed", String(pinned));
  $("wstab").querySelector(".wd").hidden = !railWait();
  $("wstab").setAttribute("aria-expanded", String(sideNav !== "condensed"));
}

// The side nav's folders and rows by start, not by visit, so a click leaves the row under the
// pointer.
const groups = rows => Map.groupBy([...rows].sort((a, b) => (a.started ?? 0) - (b.started ?? 0)), r => r.root);

function paintNav() {
  const cur = [...frames].find(([, f]) => isShown(f))?.[0];
  const head = el("div", "nh", "Workspaces ");
  head.append(el("span", "mute", `${list.length} running`));
  const folders = [...groups(list)].map(([root, rows]) => {
    const g = el("div", "ng"), ul = el("ul", "nl");
    ul.append(...rows.map(r => {
      const li = el("li"), b = el("button", r.url === cur ? "nr cur" : "nr");
      b.dataset.key = r.url;
      if (r.url === cur) b.setAttribute("aria-current", "true");
      const waiting = r.status === "waiting";
      b.title = waiting ? `${label(r)} · Waiting for you` : label(r);
      const dot = el("span", { waiting: "wdot w", working: "wdot wk" }[r.status] ?? "wdot");
      // `keepFocus` rebuilds the rows on each change: the clock's phase keeps the pulse smooth.
      if (r.status === "working") dot.style.animationDelay = `-${Date.now() % 1200}ms`;
      b.append(dot, el("span", r.title ? "t" : "t none", label(r)));
      b.onclick = () => {
        if (sideNav === "floating") sideNav = "condensed";
        showWorkspace(r.url);
      };
      li.append(b);
      return li;
    }));
    g.append(el("div", "gh", root), ul);
    return g;
  });
  keepFocus($("navp"), [head, ...folders]);
}

$("home").onclick = showList;
$("new").onclick = showStart;
$("sstab").onclick = showSessions;
$("wstab").onclick = e => {
  if (sview) return showList();
  if (sideNav === "pinned") return;
  // A mouse click comes after the rail's hover showed the side nav, so the click keeps it; `Enter`
  // or `Space` (`detail` 0) shows or hides it.
  sideNav = e.detail > 0 || sideNav === "condensed" ? "floating" : "condensed";
  paintChrome();
};
$("pin").onclick = () => {
  // An unpin under the pointer keeps the side nav floating, as the rail's hover shows it.
  sideNav = sideNav !== "pinned" ? "pinned" : $("rail").matches(":hover") ? "floating" : "condensed";
  store.set("laura-pin", sideNav === "pinned" ? "pin" : "condensed");
  paintChrome();
};
$("rail").onmouseenter = () => {
  if (sideNav !== "condensed") return;
  sideNav = "floating";
  paintChrome();
};
const unfloat = () => {
  if (sideNav !== "floating") return;
  sideNav = "condensed";
  paintChrome();
};
$("rail").onmouseleave = $("navp").onmouseleave = e => e.relatedTarget?.closest?.("#rail, #navp") || unfloat();
// A side nav that `Enter` on Workspaces showed has no pointer to leave it: `Esc`, a focus outside
// the rail and the side nav, or a click in the shown workspace (the page's window blurs) hides it.
$("rail").onkeydown = $("navp").onkeydown = e => {
  if (e.key !== "Escape" || sideNav !== "floating") return;
  // The focus stays on a button that shows.
  if ($("navp").contains(document.activeElement)) $("wstab").focus();
  unfloat();
};
addEventListener("focusin", e => e.target.closest?.("#rail, #navp") || unfloat());
addEventListener("blur", unfloat);

// Sessions: the side nav's search, folder filter and sessions by folder, and the chosen session's
// records, each run of one actor's records under one avatar.
// shortcut: the shown session doesn't refresh while its agent works; a click on its row reads it again.
function showSessions() {
  sview = true;
  hideStage();
  paintView();
  searchSessions();
  $("sq").focus();
}

function leaveSessions() {
  if (!sview) return;
  sview = false;
  paintView();
}

// The page paints a reply only while its query is the one in **Search sessions**: an older reply comes late.
async function searchSessions() {
  const q = $("sq").value.trim();
  let res;
  try {
    res = await api(`/sessions?q=${encodeURIComponent(q)}`);
  } catch {
    return load();
  }
  if (!res.ok) return load();
  const found = await res.json();
  if (!sview || q !== $("sq").value.trim()) return;
  slist = found;
  paintSessions();
}

const sessionLabel = s => s.label ?? s.root?.split(/[\\/]/).filter(Boolean).at(-1) ?? s.id.slice(0, 8);
const day = at => new Date(at).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
const hm = at => new Date(at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

function paintSessions() {
  // The chosen folder stays when a search or a new list holds none of its sessions.
  const rows = slist.filter(s => sfolder === null || s.root === sfolder);
  if (!rows.some(s => s.id === scur)) scur = rows[0]?.id ?? null;
  const q = $("sq").value.trim();
  $("scount").textContent = q ? `${rows.length} found` : String(rows.length);
  const filter = sfolder === null ? "Filter by folder" : `Filter by folder: ${sfolder}`;
  $("sfbtn").classList.toggle("on", sfolder !== null);
  $("sfbtn").title = filter;
  $("sfbtn").setAttribute("aria-label", filter);
  const groups = [...Map.groupBy(rows, s => s.root ?? "")].map(([root, ss]) => {
    const g = el("div", "ng"), ul = el("ul", "nl");
    ul.append(...ss.map(s => {
      const li = el("li"), b = el("button", s.id === scur ? "srow cur" : "srow");
      b.dataset.key = s.id;
      if (s.id === scur) b.setAttribute("aria-current", "true");
      b.append(el("span", "t", sessionLabel(s)), el("span", "m", day(s.end)));
      if (s.snippet) b.append(el("span", "s", s.snippet));
      b.onclick = () => openSession(s.id);
      li.append(b);
      return li;
    }));
    g.append(el("div", "gh", root || "No folder"), ul);
    return g;
  });
  const none = el("div", "gh", q ? "No session matches." : "No sessions yet.");
  keepFocus($("slist"), groups.length ? groups : [none]);
  if (scur !== (sshown?.id ?? null)) openSession(scur);
}

// The folder filter's list, painted when the popover opens and when the user types in it, so a
// new list keeps the marked folder: All folders, then each folder, newest session first, with the chosen
// folder also at 0. A session with no folder shows only in All folders. The search keeps the
// folders whose path holds its text, in ASCII case as the sessions' search.
function paintFolders() {
  const folders = [...Map.groupBy(slist.filter(s => s.root), s => s.root)];
  if (sfolder !== null && !folders.some(([f]) => f === sfolder)) folders.push([sfolder, []]);
  const ascii = t => t.replace(/[A-Z]/g, c => c.toLowerCase());
  const q = ascii($("sfq").value.trim());
  const option = (root, name, parent, n) => {
    const li = el("li");
    li.setAttribute("role", "option");
    li.dataset.root = root;
    if (root === (sfolder ?? "")) li.setAttribute("aria-selected", "true");
    li.append(el("span", "t", name));
    if (parent) li.append(el("span", "p", parent));
    li.append(el("span", "n", String(n)));
    return li;
  };
  const opts = folders.filter(([f]) => ascii(f).includes(q)).map(([f, ss]) => {
    const name = f.split(/[\\/]/).filter(Boolean).at(-1) ?? f;
    return option(f, name, f.slice(0, f.lastIndexOf(name)).replace(/[\\/]$/, ""), ss.length);
  });
  if (!q) opts.unshift(option("", "All folders", "", slist.length));
  opts.forEach((li, i) => (li.id = `sfo${i}`));
  $("sfq").removeAttribute("aria-activedescendant");
  $("sfolders").replaceChildren(...(opts.length ? opts : [el("li", "none", "No folder matches.")]));
}

// The option that `Enter` chooses, marked as `$("dirs")` marks a row.
function markFolder(li) {
  if (!li) return;
  $("sfolders").querySelector(".sel")?.classList.remove("sel");
  li.classList.add("sel");
  li.scrollIntoView({ block: "nearest" });
  $("sfq").setAttribute("aria-activedescendant", li.id);
}

function chooseFolder(li) {
  if (!li) return;
  sfolder = li.dataset.root || null;
  $("sfpop").hidePopover();
  paintSessions();
  $("sfbtn").focus();
}

// Read session `id` and show it; a reply for a session that is no longer chosen comes late.
async function openSession(id) {
  scur = id;
  $("slist").querySelectorAll(".srow").forEach(b => {
    const cur = b.dataset.key === id;
    b.classList.toggle("cur", cur);
    cur ? b.setAttribute("aria-current", "true") : b.removeAttribute("aria-current");
  });
  if (id === null) {
    sshown = null;
    return $("sessions").replaceChildren();
  }
  let res;
  try {
    res = await api(`/session?id=${encodeURIComponent(id)}`);
  } catch {
    return load();
  }
  if (res.status === 401) return load();
  const s = res.ok ? await res.json() : { id };
  if (!sview || id !== scur) return;
  sshown = s;
  if (!res.ok) return $("sessions").replaceChildren(el("p", "mute", "This session is gone."));
  paintSession(s);
}

function paintSession(s) {
  const mins = Math.max(1, Math.round((s.end - s.start) / 60000));
  const length = mins > 90 ? `${Math.round(mins / 6) / 10} h` : `${mins} min`;
  const meta = [s.root ?? "No folder", s.agent, day(s.start), length, `${s.records.length} ${s.records.length === 1 ? "record" : "records"}`];
  const page = [el("h1", "", sessionLabel(s)), el("div", "smeta", meta.filter(Boolean).join(" · "))];
  let run = null;
  for (const r of s.records) {
    if (run?.by !== r.by) {
      const user = r.by === "user";
      const g = el("div", "sgrp"), pin = el("div", "pin");
      const av = el("span", user ? "av" : "av agent", user ? "Y" : (s.agent || "a")[0].toUpperCase());
      av.title = user ? "You" : s.agent || "agent";
      run = { by: r.by, box: el("div") };
      pin.append(av);
      g.append(pin, run.box);
      page.push(g);
    }
    run.box.append(card(r));
  }
  $("sessions").replaceChildren(...page);
  scrollTo(0, 0);
}

// One record: what the agent ran or who wrote, the time, and Laura's HTML of its text.
function card(r) {
  const c = el("div", "scard"), hd = el("div", "hd");
  const verb = (v, rest) => {
    const code = el("code", "sc");
    code.append(el("b", "", v));
    if (rest) code.append(` ${rest}`);
    return code;
  };
  if (r.kind === "command") hd.append(verb(r.verb, r.target));
  else if (r.kind === "review") hd.append(el("span", "s", `Inline review on ${r.path}`), el("span", "f", `${r.comments} thread${r.comments === 1 ? "" : "s"}`));
  else hd.append(verb(r.kind));
  hd.append(el("span", "grow"), el("span", "at", hm(r.at)));
  c.append(hd);
  if (r.html) {
    const body = el("div", "md sbody");
    // Laura's HTML, which escapes the journal's text (`journal.rs`).
    body.innerHTML = r.html;
    c.append(body);
  }
  return c;
}

$("sq").oninput = searchSessions;
// The popover opens under the filter button, at its right edge, with an empty search.
$("sfpop").ontoggle = e => {
  if (e.newState !== "open") return;
  $("sfq").value = "";
  paintFolders();
  const r = $("sfbtn").getBoundingClientRect(), pop = $("sfpop");
  pop.style.top = `${r.bottom + 4}px`;
  pop.style.left = `${Math.max(8, r.right - pop.offsetWidth)}px`;
  $("sfq").focus();
};
$("sfq").oninput = paintFolders;
$("sfq").onkeydown = e => {
  const opts = [...$("sfolders").querySelectorAll("li[data-root]")], i = opts.findIndex(li => li.classList.contains("sel"));
  if (e.key === "Enter") chooseFolder(opts[i] ?? opts[0]);
  else if (e.key === "ArrowDown") markFolder(opts[Math.min(i + 1, opts.length - 1)]);
  else if (e.key === "ArrowUp") markFolder(opts[Math.max(i - 1, 0)]);
  else return;
  e.preventDefault();
};
$("sfolders").onclick = e => chooseFolder(e.target.closest("li[data-root]"));
// The Laura server serves no files: a link opens a web page in a new tab, and another link does nothing.
$("sessions").onclick = e => {
  const a = e.target.closest("a");
  if (!a) return;
  e.preventDefault();
  const href = a.getAttribute("href") ?? "";
  if (/^https?:/i.test(href)) window.open(href, "_blank", "noopener");
};

// The folder browser: `cwd` is the folder it lists, and `sel` is the selected row's folder.
// `loading` is the last `nav`: Use this folder waits for it and uses the folder that shows.
let cwd = null, sel = null, loading = null;
const FOLDER = '<svg class="ic" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"><path d="M3 6.5A1.5 1.5 0 0 1 4.5 5H9l2 2.5h8.5A1.5 1.5 0 0 1 21 9v9.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18.5z"/></svg>';
const nav = path => (loading = listDirs(path));
async function listDirs(path) {
  let res = await api(`/dirs?path=${encodeURIComponent(path)}`);
  if (!res.ok) res = await api("/dirs?path=");
  if (!res.ok) return;
  cwd = await res.json();
  sel = null;
  $("crumbs").replaceChildren(...cwd.crumbs.flatMap((c, i) => {
    const a = el("a", "", c.name);
    a.href = "#";
    a.onclick = e => (e.preventDefault(), nav(c.path));
    return i ? [" / ", a] : [a];
  }));
  $("dirs").replaceChildren(...(cwd.dirs.length ? cwd.dirs.map(d => {
    // An SVG, not 📁: Laura's browser and some systems have no emoji font.
    const li = el("li");
    li.innerHTML = FOLDER;
    li.append(d.name);
    li.setAttribute("role", "option");
    li.dataset.path = d.path;
    if (d.git) li.append(el("span", "sv-git", "git"));
    return li;
  }) : [el("li", "sv-none mute", "No folders here.")]));
}
function select(li) {
  if (!li) return;
  const old = $("dirs").querySelector(".sel");
  old?.classList.remove("sel");
  old?.removeAttribute("aria-selected");
  li.classList.add("sel");
  li.setAttribute("aria-selected", "true");
  li.scrollIntoView({ block: "nearest" });
  sel = li.dataset.path;
}
function browse(open) {
  $("fb").hidden = !open;
  $("browse").setAttribute("aria-expanded", String(open));
  if (open) nav($("folder").value.trim());
}
$("browse").onclick = () => browse($("fb").hidden);
$("fbCancel").onclick = () => browse(false);
$("fbUse").onclick = async () => {
  // The path as Laura shows it (`~/…`).
  await loading;
  if (sel) await nav(sel);
  if (cwd) $("folder").value = cwd.shown;
  browse(false);
};
$("dirs").onclick = e => select(e.target.closest("li[data-path]"));
$("dirs").ondblclick = e => {
  const li = e.target.closest("li[data-path]");
  if (li) nav(li.dataset.path);
};
$("dirs").onkeydown = e => {
  const rows = [...$("dirs").querySelectorAll("li[data-path]")], i = rows.findIndex(li => li.classList.contains("sel"));
  if (e.key === "Enter" && sel) nav(sel);
  else if (e.key === "ArrowDown") select(rows[Math.min(i + 1, rows.length - 1)]);
  else if (e.key === "ArrowUp") select(rows[Math.max(i - 1, 0)]);
  else return;
  e.preventDefault();
};

// Shell or Command: the page keeps the last choice.
const radios = [...document.querySelectorAll("[name=prog]")];
const program = () => (radios[0].checked ? "" : $("cmd").value.trim());
radios.forEach(r => r.onchange = () => { $("cmd").disabled = radios[0].checked; });

// A click on Start workspace and `Enter` in Folder or Command both submit the form.
$("start").onsubmit = async e => {
  e.preventDefault();
  const folder = $("folder").value.trim();
  $("err").hidden = true;
  $("go").disabled = true;
  $("go").replaceChildren(el("span", "sv-spin"), "Starting…");
  let res;
  try {
    res = await api("/new", { method: "POST", body: JSON.stringify({ folder, program: program() }) });
  } catch {
    res = null;
  }
  $("go").disabled = false;
  $("go").textContent = "Start workspace";
  if (res?.ok) {
    store.set("laura-folder", folder);
    store.set("laura-program", program() || "shell");
    return showWorkspace((await res.json()).url);
  }
  if (!res || res.status === 401) return load();
  // The headline, then Laura's error (paths, program output) behind Show the error.
  const [head, ...rest] = (await res.text()).split("\n");
  $("err").replaceChildren(head);
  if (rest.length) {
    const more = el("details");
    more.append(el("summary", "", "Show the error"), el("pre", "", rest.join("\n")));
    $("err").append(more);
  }
  $("err").hidden = false;
};

const ask = on => { $("stopSrv").hidden = on; $("stopAsk").hidden = !on; };
$("stopSrv").onclick = () => ask(true);
$("stopNo").onclick = () => ask(false);
$("stopYes").onclick = async () => {
  ask(false);
  let res = null;
  try { res = await api("/quit", { method: "POST" }); } catch {}
  // An error reply: the Laura server still runs. No reply: it stopped before it answered.
  if (res && !res.ok) return load();
  show("stopped");
};

$("folder").value = store.get("laura-folder") || "~";
const last = store.get("laura-program");
if (last && last !== "shell") {
  radios[1].checked = true;
  $("cmd").value = last;
  $("cmd").disabled = false;
}
load();
