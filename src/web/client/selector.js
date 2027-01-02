// The pane selector (`Ctrl+P`) and the help (`Ctrl+H`).

import { $, act, draft, layout, on, setOverlay, ui } from "./state.js";
import { ic, paneIcon } from "./head.js";
import { focusPane, followFocus, steps, unseen } from "./panes.js";
import { kbds, paintHint } from "./bottom.js";
import { authors, avs } from "./review.js";
import { go, spaceLabel } from "./workspaces.js";
import { server, spaces } from "./main.js";

// The pane selector: panes whose name or path holds the query, or whose id starts with it. The id
// that equals the query comes first so that `Enter` picks it.
export const pq = $("pq"), veil = $("veil");

function matches() {
  const q = pq.value.trim().toLowerCase(), id = p => String(p.id) === q;
  return layout.panes.filter(p => p.name.toLowerCase().includes(q) || (p.path ?? "").toLowerCase().includes(q) || String(p.id).startsWith(q))
    .sort((a, b) => id(b) - id(a));
}

// The files in the workspace's folder, from Laura's `files` frame, which comes each time the pane
// selector opens.
let files = [];

export function onFiles(f) {
  files = f;
  if (on("selector")) paintSelector(true);
}

// The most file rows the pane selector shows: the user types more of the name to find the rest.
const FILE_ROWS = 50;

// The files whose path holds the query, but a file that a pane shows: its pane's row finds it.
// An empty query lists no file, so the panes and the workspaces show as before.
function fileMatches(q) {
  if (!q) return [];
  const shown = new Set(layout.panes.map(p => (p.path ?? "").replaceAll("\\", "/")));
  const hits = [];
  for (const f of files) {
    if (f.toLowerCase().includes(q) && !shown.has(f)) hits.push(f);
    if (hits.length === FILE_ROWS) break;
  }
  return hits;
}

// A row of the pane selector's Files section: a file in the folder that no pane shows.
function fileRow(path) {
  const b = document.createElement("button");
  b.className = "prow";
  b.dataset.path = path;
  b.innerHTML = `<span class="pid"></span>${ic("file")}<span class="name"></span><span class="mute"></span>`;
  b.querySelector(".name").textContent = path.slice(path.lastIndexOf("/") + 1);
  b.querySelector(".mute").textContent = path;
  return b;
}

// A row of the pane selector's Panes section, with the pane header's chips.
function paneRow(p) {
  const b = document.createElement("button");
  b.className = "prow";
  b.dataset.id = p.id;
  b.innerHTML = `<span class="pid"></span>${ic(paneIcon(p))}`
    + '<span class="name"></span><span class="mute"></span><span class="grow"></span>';
  b.querySelector(".pid").textContent = p.id;
  b.querySelector(".name").textContent = p.name;
  b.querySelector(".mute").textContent = p.path ?? "";
  const chip = (kind, text) => {
    const c = document.createElement("span");
    c.className = `chip ${kind}`;
    c.textContent = text;
    b.append(c);
    return c;
  };
  if (unseen.has(p.id)) chip("new", "New");
  if (p.paused) chip("", "Paused");
  if (p.frozen) chip("warn", "Frozen");
  if (p.unsaved) chip("warn", "Unsaved");
  if (p.highlight) chip("hlc", "Highlight");
  if (p.threads) {
    chip("", `${p.threads} unsubmitted`)
      .insertAdjacentHTML("afterbegin", avs(($("p" + p.id)?.threads ?? []).flatMap(authors)));
  }
  return b;
}

// A row of the pane selector's Workspaces section: another workspace, or the Laura server's page.
function spaceRow(w) {
  const b = document.createElement("button");
  b.className = "prow";
  b.dataset.url = w ? w.url : server;
  b.innerHTML = w ? '<span class="wdot"></span><span class="name"></span><span class="mute"></span>' : '<span class="pid">+</span><span class="name">New workspace…</span>';
  if (w?.status === "waiting") {
    b.querySelector(".wdot").classList.add("w");
    b.insertAdjacentHTML("beforeend", '<span class="wait">Waiting for you</span>');
  }
  if (w) {
    b.querySelector(".name").textContent = spaceLabel(w);
    b.querySelector(".name").classList.toggle("fallback", !w.title);
    b.querySelector(".mute").textContent = w.root;
  }
  return b;
}

// Each row shows the header's chips. Static markup; the frame's strings go in as text. The panes
// come first, so `Ctrl+P` then `Enter` focuses a pane; then the folder's files; then the other
// workspaces whose session label or folder holds the query, then **New workspace…** with a Laura
// server.
export function paintSelector(keep = false) {
  const ps = matches(), q = pq.value.trim().toLowerCase();
  const fs = fileMatches(q).map(fileRow);
  const others = spaces.filter(w => !w.current && `${spaceLabel(w)} ${w.root}`.toLowerCase().includes(q)).map(spaceRow);
  if (server && "new workspace".includes(q)) others.push(spaceRow());
  const rows = ps.map(paneRow), all = [...rows, ...fs, ...others];
  // Laura's frames add and remove rows: keep the selected row by what it opens, not by its index.
  const was = keep && $("prows").querySelector(".prow.on")?.dataset;
  const same = was ? all.findIndex(r => ["id", "path", "url"].every(k => r.dataset[k] === was[k])) : -1;
  if (same >= 0) ui.row = same;
  ui.row = Math.max(0, Math.min(ui.row, all.length - 1));
  const head = text => {
    const h = document.createElement("div");
    h.className = "ph";
    h.textContent = text;
    return h;
  };
  const empty = document.createElement("div");
  empty.className = "empty";
  empty.textContent = "Nothing matches.";
  all[ui.row]?.classList.add("on");
  // The headings show only with a Files or Workspaces section, so the panes alone look as before.
  const section = (name, rs) => (rs.length ? [head(name), ...rs] : []);
  const parts = fs.length || others.length
    ? [...section("Panes", rows), ...section("Files", fs), ...section("Workspaces", others)] : rows;
  $("prows").replaceChildren(...(all.length ? parts : [empty]));
  all[ui.row]?.scrollIntoView({ block: "nearest" });
  paintHint();
}

export function openSelector() {
  pq.value = "";
  ui.row = 0;
  setOverlay("selector");
  paintSelector();
  paintOverlays();
  pq.focus();
  paintHint();
}

// Closes the pane selector, focusing pane `id` if given.
export function closeSelector(id) {
  // The focus moves first, so Laura closes the overlay on the new focus (`Tab::seen_if_shell`), as in the TUI.
  if (id !== undefined) focusPane(id);
  setOverlay(null);
  paintOverlays();
  followFocus(true);
  paintHint();
}

// As in the TUI, typed digits focus their pane at once when no other pane's id or name could follow. The folder's files do not count.
pq.addEventListener("input", () => {
  const q = pq.value.trim();
  if (/^\d+$/.test(q)) {
    const hit = layout.panes.find(p => String(p.id) === q);
    const more = layout.panes.some(p => (String(p.id) !== q && String(p.id).startsWith(q)) || p.name.startsWith(q));
    if (hit && !more) return closeSelector(hit.id);
  }
  ui.row = 0;
  paintSelector();
});

// A pane's row focuses the pane. A file's row opens the file, as `laura open` does. A workspace's row
// loads the workspace, in a new tab with `tab`.
export function pickRow(b, tab) {
  if (!b) return;
  if (b.dataset.path) {
    // The act goes first, so Laura closes the overlay on the new focus, as `closeSelector` does.
    act({ act: "open_path", pane: 0, path: b.dataset.path });
    return closeSelector();
  }
  if (!b.dataset.url) return closeSelector(+b.dataset.id);
  closeSelector();
  go(b.dataset.url, tab);
}

$("prows").addEventListener("click", e => pickRow(e.target.closest(".prow"), e.ctrlKey || e.metaKey));

// The spotlight's search field is the pane selector's input. While the selector is closed, a press on
// the field opens it, as `Ctrl+P` does; an open draft keeps the keystrokes. While it is open, the
// press places the caret.
$("spot").querySelector(".find").addEventListener("mousedown", e => {
  if (on("selector")) return;
  e.preventDefault();
  draft() ? followFocus(true) : openSelector();
});

// `Tab` into the closed field opens the selector too, so the field never holds the keystrokes alone.
pq.addEventListener("focus", () => on("selector") || (draft() ? followFocus(true) : openSelector()));

// The spotlight sits over the veil, so a press on it outside the field closes the list as the veil's does.
$("spot").addEventListener("mousedown", e => on("selector") && !e.target.closest(".find") && closeSelector());

export function toggleHelp() {
  setOverlay(on("help") ? null : "help");
  paintOverlays();
  // The help in place of the pane selector hides the selector's input, which had the focus.
  followFocus(true);
}

// The help and the pane selector's list show while Laura holds them open. A closed selector leaves
// the search field empty, and without the focus.
export function paintOverlays() {
  $("help").hidden = !on("help");
  $("popup").hidden = !on("selector");
  veil.hidden = $("help").hidden && $("popup").hidden;
  if (!$("popup").hidden) {
    // A `layout` frame that Laura sent before it read `Ctrl+P` closes the selector for a frame
    // (#272), which takes the field's focus.
    if (document.activeElement !== pq) pq.focus();
    return;
  }
  pq.value = "";
  if (document.activeElement === pq) followFocus(true);
}

$("helpbtn").addEventListener("mousedown", e => e.preventDefault());

$("helpbtn").addEventListener("click", toggleHelp);

// The calm canvas's `?`, as the top bar's; the shell keeps the focus.
const canvasHelp = $("canvas").querySelector("[data-act=help]");
canvasHelp.addEventListener("mousedown", e => e.preventDefault());
canvasHelp.addEventListener("click", toggleHelp);

// A click outside the help sheet or the pane selector closes it.
veil.addEventListener("mousedown", e => {
  if (e.target !== veil) return;
  e.preventDefault();
  if (on("help")) toggleHelp();
  if (on("selector")) closeSelector();
});

// The help sheet: *Get started*'s steps, then a table of keystrokes per group.
export function paintHelp(groups, note) {
  const p = document.createElement("p");
  p.className = "mute sm note";
  p.textContent = note;
  const start = document.createElement("h3");
  start.textContent = "Get started";
  $("help").replaceChildren(start, steps(), ...groups.flatMap(([group, keys]) => {
    const h = document.createElement("h3");
    h.textContent = group;
    const t = document.createElement("table");
    for (const [key, desc] of keys) {
      const r = t.insertRow();
      r.insertCell().append(...kbds(key));
      r.insertCell().textContent = desc;
    }
    return [h, t];
  }), p);
}
