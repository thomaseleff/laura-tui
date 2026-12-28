// A file pane's rows and pages: the rows from Laura, an HTML file's page in its frame, and what a
// pane scrolls to.

import { $, act, draft, layout, pane, root, ui } from "./state.js";
import { tooSmall } from "./head.js";
import { focusPane, followFocus, placePlus } from "./panes.js";
import { onMarks, onPointed, outlines, paintPage, setCommentMode } from "./comment.js";
import { foldSay, paintHint, reloaded } from "./bottom.js";
import { begin, goThread, keepDraft, paintThreads, reveal, units } from "./review.js";

// A row's or block's text, without its gutter.
function unitText(u) {
  const c = u.cloneNode(true);
  c.querySelectorAll(".g").forEach(g => g.remove());
  return c.textContent;
}

// The cursor's line: its row, or its line inside a markdown block. A block's first line has no `.cur`;
// its element carries the block's `data-line`.
function cursorLine(rows) {
  const u = units(rows)[rows.dataset.cursor];
  return u?.querySelector(".md .cur") ?? u?.querySelector(`.md [data-line="${u.dataset.line}"]`) ?? u;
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

// The cursor's open thread, row or block, or the line inside the block that the cursor is on.
function cursorEl(rows) {
  const unit = units(rows)[rows.dataset.cursor];
  return rows.querySelector(".card.on:not(.draft)") ?? unit?.querySelector(".md .cur") ?? unit;
}

export function onPane(m) {
  const el = $("p" + m.id), rows = el?.querySelector(".rows");
  if (!rows) return;
  // A file with no page to comment on took the page's place.
  if (ui.commentMode === m.id) setCommentMode(null);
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
    }
    paintThreads(m.id);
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
  // A step inside a block, or onto its thread, keeps the block's index, so the key adds the line.
  const cur = cursorEl(rows), key = `${m.cursor}:${cur?.dataset.line ?? "L" + cur?.dataset.th}`;
  el.show = m.show;
  if (at) putBack(rows, at);
  else if (m.show.to !== "nothing" && m.show.n !== el.shown) show(m.id);
  else if (key !== rows.dataset.key) {
    reveal(cur, "nearest");
    // The cursor's row stays in view above its tall thread.
    const u = units(rows)[rows.dataset.cursor];
    if (u?.classList.contains("row")) reveal(u, "nearest");
  }
  rows.dataset.key = key;
  goThread(m.id);
  placePlus(m.id);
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
    // The bounding box, since a `.cur`'s `offsetTop` can be relative to its block. An `<li>`'s box
    // holds its nested list, which can be taller than the pane, so measure the item's own text.
    const g = document.createRange(), sub = t.tagName === "LI" && t.querySelector(":scope > ul, :scope > ol");
    // A wrapped line is one unit per row, all with the line's `data-row`.
    let end = t;
    if (t === u) while (end.nextElementSibling?.matches(`[data-row="${u.dataset.row}"]`)) end = end.nextElementSibling;
    if (el.show.to === "link") for (let e = t; e; e = e === end ? null : e.nextElementSibling) flash(e);
    g.selectNodeContents(t);
    if (sub) g.setEndBefore(sub);
    else if (end !== t) g.setEndAfter(end);
    let r = g.getBoundingClientRect();
    if (!r.height) r = t.getBoundingClientRect(); // an item with no text before its list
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
