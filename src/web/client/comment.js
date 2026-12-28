// What a file pane's rows, an HTML page and a browser pane share: the tags, pins and outlines, the place
// of a page's cursor thread, a pin's click, comment mode, and what `c` comments on. A kind of pane
// supplies only what differs (`kindOf`).

import { $, act, draft, layout, pane, root, ui } from "./state.js";
import { focusPane, followFocus } from "./panes.js";
import { emuFit, pointOf } from "./browser-pane.js";
import { paintHint } from "./bottom.js";
import { cursorLine, frameOf, lineAt, lineBox, postPage } from "./pages.js";
import { authors, begin, paintThreads, who } from "./review.js";

const same = b => b;
// `at`: the place under the pointer, as `begin_comment` takes it. `toPane`: a box of the page's in the
// pane's px. `drawn`: the web app draws the outlines. `marks`: the boxes, for a kind that measures its
// own; a page sends its boxes (`onMarks`). `host`: what holds the layer of marks.
const browser = {
  // Read at the call, not from `:hover`: the pane can open, move or change size under a still pointer.
  at(el) {
    const e = ui.mouse, on = e && document.elementFromPoint(e.clientX, e.clientY);
    return on && on === el.querySelector(".view canvas") ? { point: pointOf(el, e) } : null;
  },
  // An emulated page shows scaled, so its boxes scale too.
  toPane(el) {
    const t = emuFit(el);
    return ([top, l, b, r]) => [t.y + top * t.s, t.x + l * t.s, t.y + b * t.s, t.x + r * t.s];
  },
  drawn: true,
};
// The page outlines its own elements (page.js), so an outline never trails a scroll.
const page = {
  at(el) {
    const f = el.querySelector(":scope > iframe");
    // A page that opens under a still pointer reports no move, and the frame's `:hover` can stay off
    // after the pointer comes back, so either one counts.
    return f?.at && (ui.pointed === f || f.matches(":hover")) ? { line: f.at } : null;
  },
  toPane: () => same,
  drawn: false,
};
// A file's lines, outlined in a layer inside the rows, in the rows' px, so an outline scrolls with its
// line. A thread shows as its card below its line, so a line has no pin.
const lines = {
  at(el) {
    const t = lineAt(el);
    return t && { line: +t.dataset.line };
  },
  toPane: () => same,
  drawn: true,
  marks(el) {
    // An editor view or the shell has rows of its own, with no lines.
    if (!el.classList.contains("file")) return null;
    const r = el.querySelector(".rows"), o = r.getBoundingClientRect();
    const box = t => {
      const b = t && lineBox(t);
      return b && [[b.top - o.top + r.scrollTop, b.left - o.left + r.scrollLeft, b.bottom - o.top + r.scrollTop, b.right - o.left + r.scrollLeft], "L" + t.dataset.line];
    };
    return { th: [], hl: null, cur: box(cursorLine(r)), hov: box(lineAt(el)) };
  },
  host: el => el.querySelector(".rows"),
};
// Looked up at the call: a pane can change its kind.
const kindOf = id => pane(id)?.kind === "browser" ? browser : frameOf(id) ? page : lines;

// Whether a page can send `m` as its marks. The page's content shapes the boxes, and an HTML page's
// own script can post a message of its own, so each field is checked.
const isBox = b => Array.isArray(b) && b.length === 4 && b.every(Number.isFinite);
const isTagged = t => t === null || Array.isArray(t) && t.length === 2 && isBox(t[0]) && typeof t[1] === "string";
const isMarks = m => m === null || typeof m === "object" && isTagged(m.cur) && isTagged(m.hov) && (m.hl === null || isBox(m.hl))
  && Array.isArray(m.th) && m.th.every(t => Array.isArray(t) && Number.isInteger(t[0]) && isBox(t.slice(1)));

// The boxes that a page sent (`lauraMarks` in marks.js), or null when its document goes.
export function onMarks(id, m) {
  const el = $("p" + id);
  if (!el || !isMarks(m)) return;
  el.marks = m;
  place(id);
  paintMarks(id);
}

// The end of `onPage` and `onBrowser`: the threads, the cursor's thread and what the pane outlines.
export function paintPage(id, { threads, card, line, outlined }) {
  Object.assign($("p" + id), { threads, card, line, outlined });
  paintThreads(id);
  paintMarks(id);
}

// Whether the pane outlines its cursor's element now: only the pane with the focus does.
export const outlines = id => !!$("p" + id).outlined && layout?.focus === id;

// A pin's authors: each one's initial, and whether it's an agent.
const pinWho = t => [...new Set(authors(t))].map(a => [([...who(a)][0] ?? "?").toUpperCase(), a !== null]);

// The outlines, tags and pins, in a layer over a page or inside a file's rows: a browser pane's page
// holds none of them, so the agent's screenshots and snapshots show the page as the user's browser would.
export function paintMarks(id) {
  const el = $("p" + id);
  if (!el) return;
  postPage(id);
  const kind = kindOf(id), host = kind.host?.(el) ?? el, m = kind.marks?.(el) ?? el.marks;
  // The layer of the kind that the pane showed before goes.
  for (const o of el.querySelectorAll(":scope > .marks, :scope > .rows > .marks")) if (o.parentElement !== host || !m) o.remove();
  const old = host.querySelector(":scope > .marks");
  if (!m) return;
  const layer = document.createElement("div"), to = kind.toPane(el);
  layer.className = "marks";
  const add = (cls, style, text) => {
    const d = document.createElement("div");
    d.className = cls;
    Object.assign(d.style, style);
    // A page's script can send a tag of any length.
    if (text) d.textContent = text.slice(0, 80);
    layer.append(d);
    return d;
  };
  // In Chrome's layout units (1/64 px): a scroll moves a file's boxes by a float that can differ in the
  // last digit, and a mark at the same place must keep its element.
  const unit = v => Math.round(v * 64) / 64;
  const box = (cls, b) => {
    const [top, l, bottom, r] = to(b).map(unit);
    if (kind.drawn) add("mk " + cls, { left: l + "px", top: top + "px", width: r - l + "px", height: bottom - top + "px" });
  };
  const tag = ([b, text]) => {
    const [top, l] = to(b).map(unit);
    add("mk-tag", { left: l - 4 + "px", top: Math.max(0, top - 20) + "px" }, text);
  };
  const picks = ui.commentMode === id;
  const ths = (el.threads ?? []).flatMap(t => (b => (b ? [[t, b.slice(1)]] : []))(m.th.find(([line]) => line === t.line)));
  for (const [, b] of ths) box("th", b);
  if (m.hl) box("hl", m.hl);
  if (m.cur && outlines(id)) box("cur", m.cur[0]), picks || tag(m.cur);
  if (m.hov && picks) box("hov", m.hov[0]), tag(m.hov);
  // Each thread's pin at its element's top-right corner. A click opens its thread.
  for (const [t, b] of ths) {
    const [top, , , r] = to(b);
    const pin = add("mk-pin", { left: Math.max(0, Math.min(r - 8, frameOf(id).clientWidth - 60)) + "px", top: Math.max(0, top - 12) + "px" });
    for (const [initial, agent] of pinWho(t)) {
      pin.append(Object.assign(document.createElement("span"), { className: agent ? "av agent" : "av", textContent: initial }));
    }
    pin.append(String(t.notes.length));
    pin.dataset.th = t.line;
    // An HTML page's pin names its source line, as a file's thread does.
    if (kind === page) pin.title = "L" + t.line;
    pin.addEventListener("click", () => (draft() ? followFocus(true) : pinClick(id, t.line)));
  }
  if (!old) return host.append(layer);
  // A mark that stays keeps its element, so a frame between a press and its release loses no click,
  // and a scroll in a long file makes Chrome compute no row's style again.
  const ds = [...layer.children];
  ds.forEach((d, i) => old.children[i]?.isEqualNode(d) || (old.children[i] ? old.children[i].replaceWith(d) : old.append(d)));
  while (old.children.length > ds.length) old.lastElementChild.remove();
}

// A page's cursor thread or comment box floats below the cursor's element, inside the frame.
export function place(id) {
  const el = $("p" + id), f = frameOf(id), rows = el?.querySelector(".rows");
  if (!f || !rows) return;
  const [, left, bottom] = kindOf(id).toPane(el)(el.marks?.cur?.[0] ?? [0, 0, 0, 0]);
  const x = Math.max(8, Math.min(left, f.clientWidth - rows.offsetWidth - 8));
  const y = Math.max(8, Math.min(bottom + 10, f.clientHeight - rows.offsetHeight - 8));
  rows.style.setProperty("--fx", f.offsetLeft + x + "px");
  rows.style.setProperty("--fy", f.offsetTop + y + "px");
}

// The act of `n`, `N` or a click in the thread list: until the pointer moves, `c` answers the thread
// that Laura finds.
export const jump = (id, to) => ((ui.found = id), { act: "jump_thread", pane: id, to });

// A scroll to a thread moves no pointer, so Chrome sends no `pointermove` for it. A move over an HTML
// page goes to the page, which reports it (`onPointed`).
addEventListener("pointermove", e => {
  ui.found = null;
  if (e.target.tagName !== "IFRAME") (ui.mouse = e), (ui.pointed = null);
}, true);

// The pointer left the window. A move into a page's frame stays in the document.
document.documentElement.addEventListener("pointerleave", () => (ui.mouse = ui.pointed = null));

// An HTML page's report of the element under the pointer, on `line` or null. Only a pointer that
// `moved` ends what `n` found: a scroll puts another element under a still pointer.
export function onPointed(f, { line, moved }) {
  f.at = Number.isInteger(line) ? line : null;
  if (moved === true) (ui.pointed = f), (ui.mouse = ui.found = null);
}

// `c`: the thread that a jump found, else the thread of the card or pin under the pointer, else what
// is under the pointer. Laura knows the found thread, and says why a pane takes no comment. With no
// place, comment mode turns on.
export function commentKey(id) {
  const el = $("p" + id), found = ui.found === id;
  const th = el.querySelector(":is(.card, .mk-pin)[data-th]:hover")?.dataset.th;
  const at = th ? { line: +th } : kindOf(id).at(el);
  if (!at && !found && pane(id)?.takes_comment) return setCommentMode(id);
  begin(id, "comment", { found, at });
}

// Turns comment mode on for pane `id`, a file pane or a page, or off with `null`. Only the web app
// knows the mode: it stays on when the page loads again or another page takes its place, and
// `onLayout` ends it when the pane takes no comment.
export function setCommentMode(id) {
  const old = ui.commentMode;
  ui.commentMode = id;
  for (const i of [old, id]) {
    const el = i !== null && $("p" + i);
    if (!el) continue;
    el.classList.toggle("comment-mode", i === ui.commentMode);
    paintMarks(i);
  }
  paintHint();
}

// A click on a page's pin: it collapses the thread whose card is open, as **–** does, and expands a
// collapsed one. On another thread, it moves the cursor there, which opens the card.
function pinClick(id, line) {
  const el = $("p" + id);
  focusPane(id);
  root.focus({ preventScroll: true });
  const toggles = line === el.line || el.threads.find(t => t.line === line)?.collapsed;
  act({ act: toggles ? "toggle_thread" : "set_cursor", pane: id, line });
}
