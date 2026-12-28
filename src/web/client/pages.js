// A file pane's rows and pages: the rows from Laura, an HTML file's page in its frame, and what a
// pane scrolls to.

import { $, act, draft, layout, pane, root, ui } from "./state.js";
import { tooSmall } from "./head.js";
import { focusPane, followFocus } from "./panes.js";
import { onMarks, onPointed, outlines, paintMarks, paintPage } from "./comment.js";
import { foldSay, paintHint, reloaded } from "./bottom.js";
import { begin, goThread, keepDraft, paintThreads, units } from "./review.js";
import { cw } from "./term.js";

// A row's or block's text, without its gutter.
function unitText(u) {
  const c = u.cloneNode(true);
  c.querySelectorAll(".g").forEach(g => g.remove());
  return c.textContent;
}

// The cursor's line: its row, or its line inside a markdown block. A block's first line has no `.cur`;
// its element carries the block's `data-line`.
export function cursorLine(rows) {
  const u = units(rows)[rows.dataset.cursor];
  return u?.querySelector(".md .cur") ?? u?.querySelector(`.md [data-line="${u.dataset.line}"]`) ?? u;
}

// What a walk of a block found, by element: a walk of a long code block on each pointermove takes
// milliseconds. A `rows` frame puts in new elements, and `onPane` drops it all after a morph.
let walked = new WeakMap();
const once = (e, k, f) => ((walked.get(e) ?? walked.set(e, {}).get(e))[k] ??= f());

// What line `el` holds outside the gutter and the lines inside it, also of block `from` outside its
// lines: its text, and its images, checkboxes and rules, and its code blocks, tables and table rows
// with no line inside them, which count whole: their text scrolls sideways inside them.
const held = (el, from = el) => once(el, "held", () => {
  const ns = [], walk = document.createTreeWalker(from, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT, n => {
    if (n.nodeType === 3 || n === el) return NodeFilter.FILTER_ACCEPT;
    if (n.matches(".g, [data-line]")) return NodeFilter.FILTER_REJECT;
    if (!n.matches("img, input, hr, pre, table, tr") || n.querySelector("[data-line]")) return NodeFilter.FILTER_SKIP;
    ns.push(n);
    return NodeFilter.FILTER_REJECT;
  });
  for (let n = walk.nextNode(); n; n = walk.nextNode()) if (n.nodeType === 3 && /\S/.test(n.data)) ns.push(n);
  return ns;
});

// The boxes of what line `el` holds (`held`), a text past its indentation and its trailing spaces.
function textRects(el, from) {
  return held(el, from).flatMap(n => {
    if (n.nodeType === 1) return [n.getBoundingClientRect()];
    const r = document.createRange();
    r.setStart(n, n.data.search(/\S/));
    r.setEnd(n, n.data.trimEnd().length);
    return [...r.getClientRects()];
  });
}

// The rows of wrapped line `t`. The diff view's `-` rows carry the `data-row` of the line below them.
const rowsOf = t => [...t.parentElement.querySelectorAll(`:scope > .row:not(.gap)[data-row="${t.dataset.row}"]`)]
  .filter(r => r.dataset.change === t.dataset.change);

// The boxes of line `t`'s text, before its block's view cuts them: every row of a wrapped line, a
// code block whole, a table header's rows, or one cell where a line with no text starts.
function lineRects(t) {
  const c = t.querySelector(":scope > .md > :only-child") ?? t;
  if (c.matches("pre, tr")) return [c.getBoundingClientRect()];
  // A block's text outside its lines has no source line of its own: its first line holds it.
  const u = t.closest(".rows > [data-line]"), first = t !== u && t.dataset.line === u.dataset.line;
  const rs = t.matches(".row") ? rowsOf(t).flatMap(r => textRects(r)) : textRects(t, first ? u : t);
  if (rs.length) return rs;
  // A line with no text is a cell where its text would start, so it takes a comment and an outline.
  const b = t.getBoundingClientRect(), g = t.querySelector(":scope > .g");
  return [new DOMRect(g ? g.getBoundingClientRect().right : b.left, b.top, cw, b.height)];
}

// The box around the text of line `t` (a `data-line` element) in the window's px (`lineRects`), or
// one cell at the edge of its block's view nearest the text when the text is out of the view.
// `null` only for a removed-lines row, which is not a line of the file.
export function lineBox(t) {
  if (t.matches(".gap")) return null;
  const rs = lineRects(t), c = t.querySelector(":scope > .md > :only-child") ?? t;
  // A code block and a table scroll sideways, so a long line shows up to their edges, and a line
  // scrolled out of view, or indented past it, keeps one cell at the edge nearest its text.
  const clip = c.closest("pre, table")?.getBoundingClientRect() ?? { left: -Infinity, right: Infinity };
  const left = Math.min(clip.right - cw, Math.max(clip.left, Math.min(...rs.map(r => r.left))));
  const right = Math.max(left + cw, Math.min(clip.right, Math.max(...rs.map(r => r.right))));
  const top = Math.min(...rs.map(r => r.top)), bottom = Math.max(...rs.map(r => r.bottom));
  return new DOMRect(left, top, right - left, bottom - top);
}

// The line of pane `el` beside the pointer `at` (a pointer event), or `null` off the lines: of the
// lines of the block under the pointer, the innermost one whose own text is at the pointer's
// height, else the nearest one by height. So a block's padding, a code block's gutter and a nested
// item's bullet go to the line beside them. Read at the call, as `browser.at` does: a reload or a
// scroll can put another line under a still pointer.
export function lineAt(el, at = ui.mouse) {
  const u = at && document.elementFromPoint(at.clientX, at.clientY)?.closest(".rows > [data-line]");
  if (!u || !el.contains(u) || u.matches(".gap")) return null;
  // Indexed, not copied: a code block can hold thousands of lines. A block's first line with no
  // element of its own (front matter's, a table's header) is a line too, for the rows above the
  // block's other lines.
  const y = at.clientY, inner = once(u, "lines", () => u.querySelectorAll("[data-line]")), own = inner[0]?.dataset.line !== u.dataset.line;
  const line = i => (own ? (i ? inner[i - 1] : u) : inner[i]), cut = own && inner[0] ? inner[0].getBoundingClientRect().top : Infinity;
  // The lines start in order down the block, so the line beside the pointer is the last that starts
  // above it, the one before or after it, or a line around one of them (an item around its list).
  let lo = 0, hi = inner.length + own;
  while (lo < hi) {
    const m = (lo + hi) >> 1;
    if (line(m).getBoundingClientRect().top <= y) lo = m + 1;
    else hi = m;
  }
  const near = new Set([line(0)]);
  for (const l of [line(lo - 2), line(lo - 1), line(lo)]) {
    for (let a = l; a && (own || a !== u); a = a.parentElement.closest("[data-line]")) near.add(a);
  }
  // The block's first line holds all the rows above `cut`, and its text below.
  const far = new Map([...near].map(l => [l, Math.min(l === u ? Math.max(0, y - cut) : Infinity,
    ...lineRects(l).filter(r => l !== u || r.top >= cut).map(r => Math.max(0, r.top - y, y - r.bottom)))]));
  // Of two lines at the pointer's height, the inner one.
  return [...near].reduce((a, l) => (far.get(l) < far.get(a) || (far.get(l) === far.get(a) && a.contains(l)) ? l : a));
}

// Flashes `el` once, in green: a reload changed it, or a link went to it.
function flash(el) {
  el.classList.remove("flash");
  void el.offsetWidth; // restarts the animation
  el.classList.add("flash");
}

// The line that keeps its place when the diff view turns on or off, and its distance from the top of
// the rows: the outlined line in view, else the highlight's, else the first line that starts in view,
// else the line that fills the view. At the top the pane stays at the top. No line in an empty pane.
function placeOf(el, rows) {
  const b = rows.getBoundingClientRect(), all = [...rows.querySelectorAll("[data-line]")];
  const top = t => t.getBoundingClientRect().top - b.top;
  const seen = t => top(t) >= -1 && top(t) < b.height;
  const t = [el.outlined && cursorLine(rows), ...rows.querySelectorAll(".hl")].find(t => t && seen(t));
  if (!t && all.length && rows.scrollTop < 1) return { line: 0, top: top(all[0]) };
  const u = t ?? all.find(seen) ?? all.findLast(t => top(t) < b.height);
  return u && { line: +u.dataset.line, gone: u.dataset.change === "removed", top: Math.max(0, top(u)) };
}

// Puts the last line at or above `at.line` where `placeOf` found that line. A removed line carries the
// `data-line` of the line below it, so only a removed line goes back to one.
function putBack(rows, at) {
  const all = [...rows.querySelectorAll("[data-line]")];
  const line = all.findLast(t => +t.dataset.line <= at.line)?.dataset.line;
  const t = all.find(t => t.dataset.line === line && (at.gone || t.dataset.change !== "removed")) ?? all[0];
  if (t) rows.scrollTop += t.getBoundingClientRect().top - rows.getBoundingClientRect().top - at.top;
}

export function onPane(m) {
  const el = $("p" + m.id), rows = el?.querySelector(".rows");
  if (!rows) return;
  dropPage(el);
  // ponytail: compares text, so a reload that only changes a color doesn't flash
  let before = m.reloaded && m.t === "pane" && new Set([...units(rows)].map(unitText));
  // `d` keeps the lines that the user sees, unless Laura asks for a place (`open --diff --highlight`). A
  // too-small pane shows no lines to keep: it does the last request once it grows.
  const diff = !!pane(m.id)?.diff, at = el.diff !== undefined && el.diff !== diff && m.show.n === el.show?.n
    && !tooSmall(el) && placeOf(el, rows);
  el.diff = diff;
  el.threads = m.threads;
  el.card = m.card;
  el.outlined = m.outlined;
  keepDraft(() => {
    if (m.t === "rows") {
      // Only the changed rows, by index: a cursor move swaps two rows instead of morphing them all,
      // and a tail's new line appends one row. The new rows past the old end are in order.
      const us = units(rows);
      if (m.reloaded) before = new Set(m.rows.filter(([i]) => us[i]).map(([i]) => unitText(us[i])));
      for (let i = m.len; i < us.length; i++) us[i].remove();
      for (const [i, html] of m.rows) {
        if (us[i] && i < m.len) us[i].outerHTML = html;
        else rows.insertAdjacentHTML("beforeend", html);
      }
    } else {
      // Idiomorph could morph a thread into a row; `paintThreads` puts the threads back.
      for (const inl of rows.querySelectorAll(":scope > .inl")) inl.remove();
      Idiomorph.morph(rows, m.html, { morphStyle: "innerHTML" });
      walked = new WeakMap(); // a morphed block keeps its element, with other lines in it
    }
    paintThreads(m.id);
    // New rows go at the end: the layer of outlines moves after them, so the row after a row is a row (#407).
    const layer = rows.querySelector(":scope > .marks");
    if (layer) rows.append(layer);
  });
  if (before) {
    // Not by index: a line inserted mid-file moves every row below it, and a moved row doesn't flash.
    const us = units(rows);
    for (const u of m.t === "rows" ? m.rows.map(([i]) => us[i]).filter(Boolean) : us) {
      if (!before.has(unitText(u))) flash(u);
    }
    reloaded(m.id);
  }
  rows.dataset.cursor = String(m.cursor);
  el.show = m.show;
  if (at) putBack(rows, at);
  else if (m.show.to !== "nothing" && m.show.n !== el.shown) show(m.id);
  goThread(m.id);
  paintMarks(m.id);
}

// A page's frame: an HTML file pane's iframe, or a browser pane's view.
export const frameOf = id => $("p" + id)?.querySelector(pane(id)?.kind === "browser" ? ":scope > .view" : ":scope > iframe");

// Does the pane's last request to scroll (`Show` in panel/scroll.rs) once: to the top, to the highlight, or
// to the cursor's line, also the line inside a markdown block, and its thread's card, only when they are
// off screen. A link's line flashes. A page does its requests itself (`lauraShow`). A too-small pane hides its rows, which can't
// scroll, so the `.narrow` observer calls this again.
export function show(id) {
  const el = $("p" + id), rows = el?.querySelector(".rows");
  if (!rows || tooSmall(el) || frameOf(id)) return;
  if (!el.show || el.show.n === el.shown) return;
  el.shown = el.show.n;
  if (el.show.to === "top") return void (rows.scrollTop = 0);
  if (["cursor", "link"].includes(el.show.to) || el.show.to.thread) {
    const u = units(rows)[rows.dataset.cursor], t = cursorLine(rows);
    if (!t) return;
    if (el.show.to === "link") (t.matches(".row") ? rowsOf(t) : [t]).forEach(flash);
    let r = lineBox(t);
    // With the card of the thread that Laura asks for, or that holds the cursor. A block can put its
    // card far below the line: the card shows alone when the pane can't show both.
    const c = rows.querySelector(`.card[data-th="${el.show.to.thread ?? el.card}"]`)?.getBoundingClientRect();
    const both = c && new DOMRect(r.x, r.y, r.width, c.bottom - r.top);
    if (c) r = u.classList.contains("row") || both.height <= rows.clientHeight ? both : c;
    const b = rows.getBoundingClientRect();
    // A target taller than the pane shows its top, as the TUI and an HTML page do.
    if (r.top < b.top || r.bottom > b.bottom) rows.scrollTop += r.top - b.top - Math.max(0, (rows.clientHeight - r.height) / 2);
    return;
  }
  const h = el.show.to === "highlight" && rows.querySelector(".hl");
  // ponytail: row-proportional, exact for code, approximate for wrapped prose
  if (h) rows.scrollTop = h.offsetTop + h.offsetHeight * +(h.dataset.at ?? .5) - rows.clientHeight / 2;
}

// Tells an HTML page what to outline and scroll to, when that changed or `again`. Target "*": the
// frame's origin is opaque, and line numbers aren't secret.
export function postPage(id, again) {
  const f = frameOf(id);
  if (!f?.state) return;
  Object.assign(f.state, { outlined: outlines(id), comment: ui.commentMode === id });
  const key = JSON.stringify(f.state);
  if (key === f.sent && !again) return;
  f.sent = key;
  f.contentWindow?.postMessage(f.state, "*");
}

// The pane shows another kind of content: the page goes with its marks.
export function dropPage(el) {
  el.querySelector(":scope > iframe")?.remove();
  el.querySelector(":scope > .marks")?.remove();
  el.marks = null;
}

// An HTML file's page in a sandboxed frame over the pane's body, and the cursor's thread over it.
export function onPage(m) {
  const el = $("p" + m.id), rows = el?.querySelector(".rows");
  if (!rows) return;
  let f = frameOf(m.id);
  if (!f) {
    f = document.createElement("iframe");
    f.setAttribute("sandbox", "allow-scripts allow-forms");
    // The first post can come before the page's script listens.
    f.addEventListener("load", () => postPage(m.id, true));
    el.insertBefore(f, rows);
  }
  // Setting `src` reloads the page, so only when the page changed.
  if (f.getAttribute("src") !== m.page) {
    // The request that an earlier document of this frame got.
    if (f.state) f.got = f.state.show.n;
    // The URL's query changes only with the content; its path changes with `open --panel`.
    if (f.getAttribute("src")?.split("?")[0] === m.page.split("?")[0]) reloaded(m.id);
    f.src = m.page;
    // The new document sends its own.
    el.marks = f.at = null;
  }
  // A page that loads again shows the link's element, and doesn't flash it again.
  const show = m.show.to === "link" && f.got === m.show.n ? { ...m.show, to: "cursor" } : m.show;
  f.state = { cursor: m.cursor, threads: m.threads.map(t => t.line), highlight: m.highlight, show };
  // `d` shows the diff view's rows without this request.
  el.shown = m.show.n;
  // The diff view's rows, if the page was in it.
  for (const u of units(rows)) u.remove();
  rows.dataset.cursor = "";
  paintPage(m.id, { ...m, line: m.cursor });
}

// A page's click, link, Esc, marks or pointer. Only from a frame Laura made; the page's own
// script can post these too, which only does what a click on the page could.
addEventListener("message", e => {
  const f = [...root.querySelectorAll(".pane iframe")].find(f => f.contentWindow === e.source);
  const m = e.data;
  if (!f || !layout || typeof m !== "object" || !m) return;
  const id = +f.parentElement.id.slice(1);
  if (pane(id)?.kind !== "file") return;
  // The comment box follows its element while the user types.
  if (m.laura === "marks") return onMarks(id, m.marks);
  if (m.laura === "at") return onPointed(f, m);
  if (m.laura === "line" || m.laura === "esc") foldSay();
  if (draft()) return followFocus(true);
  if (m.laura === "line") {
    focusPane(id);
    // Only in comment mode, so a page's script can't open a comment box.
    const picks = m.pick === true && ui.commentMode === id;
    if (Number.isInteger(m.line) && !picks) act({ act: "set_cursor", pane: id, line: m.line });
    // A text field or a selection keeps the keystrokes; anything else gives them back to Laura.
    if (!m.editable) root.focus({ preventScroll: true });
    paintHint();
    if (Number.isInteger(m.line) && picks) begin(id, "comment", { at: { line: m.line } });
  } else if (m.laura === "esc") {
    // The field takes `Esc` first: comment mode stays on until the next `Esc`.
    root.focus({ preventScroll: true });
    paintHint();
  }
  else if (m.laura === "link" && typeof m.href === "string") {
    // The workspace's policy lets a frame load only the workspace's own URLs.
    if (/^https?:/i.test(m.href)) open(m.href, "_blank", "noopener");
    else act({ act: "open_link", pane: id, href: m.href });
  }
});
