// A file pane's rows and pages: the rows from Laura, a line's box and the outlines over the rows, an
// HTML file's page in its frame, the highlight's scroll, comment mode, the place of the cursor's
// thread on a page, and a page's pins.

import { $, act, draft, layout, pane, root, send, ui } from "./state.js";
import { tooSmall } from "./head.js";
import { focusPane, followFocus } from "./panes.js";
import { addMark, emuFit, pinWho } from "./browser-pane.js";
import { foldSay, paintHint, reloaded } from "./bottom.js";
import { beginAt, goThread, keepDraft, paintThreads, units } from "./review.js";

// A row's or block's text, without its gutter.
function unitText(u) {
  const c = u.cloneNode(true);
  c.querySelectorAll(".g").forEach(g => g.remove());
  return c.textContent;
}

// The cursor's line, never its thread: the line inside the block that the cursor is on, else its row
// or block. A block's first line has no `.cur`; its element carries the block's `data-line`.
function cursorLine(rows) {
  const u = units(rows)[rows.dataset.cursor];
  return u?.querySelector(".md .cur") ?? u?.querySelector(`.md [data-line="${u.dataset.line}"]`) ?? u;
}

// The boxes of `el`'s own text, past the indentation and the trailing spaces, without the gutter
// and the text of a line inside `el`. A code block inside a list item or a quote counts whole.
function textRects(el) {
  const rs = [], walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
  for (let n = walk.nextNode(); n; n = walk.nextNode()) {
    const at = n.nodeType === 1 ? n : n.parentElement;
    if (at.closest(".g") || at.closest("[data-line]") !== el) continue;
    if (n.nodeType === 1) {
      if (n.matches("img, input, hr, pre")) rs.push(n.getBoundingClientRect());
      continue;
    }
    const from = n.data.search(/\S/);
    if (from < 0 || (at.closest("pre") && el.contains(at.closest("pre")))) continue;
    const r = document.createRange();
    r.setStart(n, from);
    r.setEnd(n, n.data.trimEnd().length);
    rs.push(...r.getClientRects());
  }
  return rs;
}

// The rows of wrapped line `t`. The diff view's `-` rows carry the `data-row` of the line below them.
const rowsOf = t => [...t.parentElement.querySelectorAll(`:scope > .row:not(.gap)[data-row="${t.dataset.row}"]`)]
  .filter(r => r.dataset.change === t.dataset.change);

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

// The box around the text of line `t` (a `data-line` element) in the window's px: every row of a
// wrapped line, a code block whole, a table's rows. `null` for a line that shows no text, and for a
// removed-lines row, which is not a line of the file.
function lineBox(t) {
  if (t.matches(".gap")) return null;
  const md = t.querySelector(":scope > .md"), c = md?.childElementCount === 1 ? md.firstElementChild : t;
  let rs;
  if (c.matches("table")) rs = [...c.rows].map(r => r.getBoundingClientRect());
  else if (c.matches("pre, tr")) rs = [c.getBoundingClientRect()];
  else if (t.matches(".row")) rs = rowsOf(t).flatMap(textRects);
  else rs = textRects(t);
  if (!rs.length) return null;
  // A code block and a table scroll sideways, so a long line shows up to their edges.
  const clip = c.closest("pre, table")?.getBoundingClientRect() ?? { left: -Infinity, right: Infinity };
  const left = Math.max(clip.left, Math.min(...rs.map(r => r.left))), right = Math.min(clip.right, Math.max(...rs.map(r => r.right)));
  const top = Math.min(...rs.map(r => r.top)), bottom = Math.max(...rs.map(r => r.bottom));
  return right > left ? new DOMRect(left, top, right - left, bottom - top) : null;
}

// The innermost line of pane `el` under the pointer, or `null` off the lines and on a blank one. Read
// when needed: a reload or a scroll can put another line under a still pointer.
export function lineAt(el) {
  const t = [...el.querySelectorAll(".rows [data-line]:hover")].at(-1);
  return t && lineBox(t) ? t : null;
}

// The outlines over a file pane's rows, as on a page: the cursor's line while the pane has the
// focus and Laura outlines it (`Panel::outlined`), and in comment mode the line under the pointer. It
// reuses the layer's elements: a new one makes Chrome compute the styles of every row again, at each
// scroll (the `:has()` rules in style.css).
export function paintLines(id) {
  const el = $("p" + id), layer = el?.querySelector(":scope > .marks"), rows = el?.querySelector(".rows");
  if (!layer) return;
  if (pane(id)?.kind !== "file" || frameOf(id)) return layer.replaceChildren();
  layer.spare = [...layer.children];
  const o = layer.getBoundingClientRect(), on = ui.commentMode === id;
  const mark = (cls, t, tag) => {
    const b = t && lineBox(t);
    if (!b) return;
    const l = addMark(layer, cls, new DOMRect(b.left - o.left, b.top - o.top, b.width, b.height), tag && "L" + t.dataset.line);
    // No room above or after a line that fills the width: a tag would hide the line's text.
    const r = l?.getBoundingClientRect();
    // Stripped, not removed, so the next scroll has an element to reuse.
    if (r && r.bottom > b.top && r.left < b.right) l.className = l.style.cssText = l.textContent = "";
  };
  if (layout.focus === id && el.outlined) mark("cur", cursorLine(rows), !on);
  if (on) mark("hov", lineAt(el), true);
  for (const d of layer.spare.splice(0)) d.remove();
}

export function onPane(m) {
  const el = $("p" + m.id), rows = el?.querySelector(".rows");
  if (!rows) return;
  const f = el.querySelector(":scope > iframe");
  // The hint line names what comment mode picks: a line, or an element of a page.
  if (f) f.remove(), paintHint();
  // ponytail: compares text, so a reload that only changes a color doesn't flash
  let before = m.reloaded && m.t === "pane" && new Set([...units(rows)].map(unitText));
  // A too-small pane shows no lines to keep: it shows the cursor's line once it grows (`toHighlight`).
  const at = m.recenter === "view" && !tooSmall(el) && placeOf(el, rows);
  el.threads = m.threads;
  el.card = m.card;
  el.outlined = m.outlined;
  keepDraft(() => {
    if (m.t === "rows") {
      // Only the changed rows, by index: a cursor move swaps none, and a tail's new line appends one
      // row. The new rows past the old end are in order.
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
  // Only Laura asks a pane to scroll. A pane drawn for the first time has no scroll to keep yet.
  const first = rows.dataset.cursor === undefined;
  rows.dataset.cursor = String(m.cursor);
  if (at) putBack(rows, at);
  else if (m.recenter || first) toHighlight(m.id, m.recenter !== "highlight");
  const t = m.recenter === "link" && cursorLine(rows);
  if (t) (t.matches(".row") ? rowsOf(t) : [t]).forEach(flash);
  goThread(m.id);
  paintLines(m.id);
}

// A page's frame: an HTML file pane's iframe, or a browser pane's view.
export const frameOf = id => $("p" + id)?.querySelector(pane(id)?.kind === "browser" ? ":scope > .view" : ":scope > iframe");

// Scrolls the pane to its highlight; a page's frame scrolls itself. A `jump` (a frame's other
// `recenter`, from `Panel::show_cursor`, or the pane's first frame) centers the cursor's line, also
// the line inside a markdown block, only when that line is off screen. A page gets the jump in
// `page`'s `jump`, and `again` with the frame that brings the jump, or when its pane grows after a
// jump.
export function toHighlight(id, jump) {
  // Page input gets no `acted` reply (`web.rs`), so `send`, not `act`.
  if (pane(id)?.kind === "browser") return send({ act: "browser_reveal", pane: id });
  const el = $("p" + id);
  // A too-small pane hides its rows and page, which can't scroll; the `.narrow` observer scrolls again.
  if (!el || (el.hlLater = tooSmall(el) && { jump })) return;
  const f = frameOf(id);
  if (f) return f.contentWindow?.postMessage({ ...f.state, ...(jump ? { again: true, jump } : { scroll: true }) }, "*");
  const rows = el.querySelector(".rows");
  if (!rows) return;
  if (jump) {
    const t = cursorLine(rows);
    if (!t) return;
    // Its text's box: an `<li>`'s own box holds its nested list, which can be taller than the pane.
    const r = lineBox(t) ?? t.getBoundingClientRect();
    const b = rows.getBoundingClientRect();
    // A target taller than the pane shows its top, as the TUI and an HTML page do.
    if (r.top < b.top || r.bottom > b.bottom) rows.scrollTop += r.top - b.top - Math.max(0, (rows.clientHeight - r.height) / 2);
    // The cursor's thread, open or collapsed, comes into view as far as its line stays. In a markdown
    // file, the cursor on a block isn't on the card below it (`card_line` in cursor.rs).
    const card = rows.querySelector(`.card[data-th="${el.card ?? t.dataset.line}"]`)?.getBoundingClientRect();
    const top = (lineBox(t) ?? t.getBoundingClientRect()).top;
    if (card?.bottom > b.bottom) rows.scrollTop += Math.min(card.bottom - b.bottom, Math.max(0, top - b.top));
    return;
  }
  const h = rows.querySelector(".hl");
  // ponytail: row-proportional, exact for code, approximate for wrapped prose
  if (h) rows.scrollTop = h.offsetTop + h.offsetHeight * +(h.dataset.at ?? .5) - rows.clientHeight / 2;
}

// The scroll that pane `id` missed while it was too small.
export function showLater(id) {
  const el = $("p" + id);
  if (el?.hlLater && !tooSmall(el)) toHighlight(id, el.hlLater.jump);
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
    f.addEventListener("load", () => {
      f.contentWindow?.postMessage(f.state, "*");
      // A page that loads in a too-small pane shows Laura's position once the pane grows. A new frame
      // loads once with no page.
      if (f.state && tooSmall(el)) el.hlLater ||= { jump: !f.state.highlight && "line" };
    });
    el.insertBefore(f, rows);
    paintHint();
  }
  // Setting `src` reloads the page, so only when the page changed.
  if (f.getAttribute("src") !== m.page) {
    // The URL's query changes only with the content; its path changes with `open --panel`.
    if (f.getAttribute("src")?.split("?")[0] === m.page.split("?")[0]) reloaded(m.id);
    f.src = m.page;
    f.at = null;
    // The page flashed the link's line: it doesn't again after a reload.
    if (f.state?.jump === "link") f.state.jump = "line";
  }
  // Target "*": the frame's origin is opaque, and line numbers aren't secret.
  const threads = m.threads.map(t => ({ line: t.line, n: t.notes.length, who: pinWho(t) }));
  // A new frame loads after later frames came, so the jump stays until the cursor moves. A highlight is
  // no jump to the cursor.
  const hl = m.jump === "highlight", now = !hl && m.jump;
  const jump = now || (f.state?.line === m.line && f.state.jump);
  f.state = { cursor: m.cursor, line: m.line, focus: m.focus, threads, highlight: m.highlight, comment: ui.commentMode === m.id, jump };
  f.contentWindow?.postMessage({ ...f.state, again: !!now, scroll: hl }, "*");
  // A too-small pane hides its page, which can't scroll; the `.narrow` observer scrolls again.
  if (m.jump && tooSmall(el)) el.hlLater = { jump: now };
  // The diff view's rows, if the page was in it.
  for (const u of units(rows)) u.remove();
  rows.dataset.cursor = "";
  // A cursor move, or `r` on the cursor's thread, shows the card comment mode hid.
  const folded = ts => ts?.find(t => t.line === m.line)?.collapsed;
  if (el.line !== m.line || folded(el.threads) !== folded(m.threads)) el.shut = null;
  el.threads = m.threads;
  el.card = m.card;
  el.line = m.line;
  paintThreads(m.id);
}

// Turns comment mode on for pane `id`, or off with `null`. Leaving it hides the cursor's thread on a
// page until the cursor moves, so the user can click what the card covered.
export function setCommentMode(id) {
  const old = ui.commentMode;
  ui.commentMode = id;
  // A file pane takes no click while text is selected.
  if (id !== null) getSelection().removeAllRanges();
  for (const i of [old, id]) {
    if (i === null) continue;
    const el = $("p" + i);
    el?.classList.toggle("comment-mode", i === ui.commentMode);
    if (el) {
      el.shut = i === ui.commentMode ? null : el.line;
      paintThreads(i);
    }
    // For each kind of pane: a file can take the place of a page whose comment mode Laura holds.
    send({ act: "browser_comment_mode", pane: i, on: i === ui.commentMode });
    const f = frameOf(i);
    if (!f?.state) continue;
    f.state.comment = i === ui.commentMode;
    f.contentWindow?.postMessage(f.state, "*");
  }
  paintHint();
}

// A page's cursor thread or comment box floats below the cursor's element (`f.rect`, from the
// page), inside the frame.
export function place(id) {
  const el = $("p" + id), f = frameOf(id), rows = el?.querySelector(".rows");
  if (!f || !rows) return;
  const [, l, b] = f.rect ?? [0, 0, 0], t = emuFit(el);
  const [left, bottom] = [t.x + l * t.s, t.y + b * t.s];
  const x = Math.max(8, Math.min(left, f.clientWidth - rows.offsetWidth - 8));
  const y = Math.max(8, Math.min(bottom + 10, f.clientHeight - rows.offsetHeight - 8));
  rows.style.setProperty("--fx", f.offsetLeft + x + "px");
  rows.style.setProperty("--fy", f.offsetTop + y + "px");
}

// A page's click, link, Esc, cursor element's rect or line under the pointer. Only from a frame Laura
// made; the page's own script can post these too, which only does what a click on the page could.
addEventListener("message", e => {
  const f = [...root.querySelectorAll(".pane iframe")].find(f => f.contentWindow === e.source);
  const m = e.data;
  if (!f || !layout || typeof m !== "object" || !m) return;
  const id = +f.parentElement.id.slice(1);
  if (pane(id)?.kind !== "file") return;
  // The comment box follows its element while the user types.
  if (m.laura === "rect") {
    const r = [m.top, m.left, m.bottom, m.right];
    f.rect = r.every(Number.isFinite) ? r : null;
    return place(id);
  }
  // The line under the pointer, for `c` (`commentKey`). It opens no box, so a page's script can't.
  if (m.laura === "at") {
    f.at = Number.isInteger(m.line) ? m.line : null;
    if (m.moved === true) {
      ui.found = null;
      ui.page = f;
    }
    return;
  }
  if (m.laura === "line" || m.laura === "esc") foldSay();
  if (draft()) return followFocus(true);
  if (m.laura === "line") {
    if (m.pin === true) return pinClick(id, m.line);
    focusPane(id);
    // Only in comment mode, so a page's script can't open a comment box.
    const pick = m.pick === true && ui.commentMode === id;
    if (Number.isInteger(m.line)) pick ? beginAt(id, m.line) : act({ act: "set_cursor", pane: id, line: m.line });
    // A text field or a selection keeps the keystrokes; anything else gives them back to Laura.
    if (!m.editable) root.focus({ preventScroll: true });
    paintHint();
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

// A click on a page's pin: on the cursor's thread, it shows or hides the thread's card; on another
// thread, it moves the cursor there. A collapsed thread expands.
export function pinClick(id, line) {
  const el = $("p" + id);
  if (!el || !Number.isInteger(line)) return;
  focusPane(id);
  root.focus({ preventScroll: true });
  if (el.threads?.find(t => t.line === line)?.collapsed) return act({ act: "set_cursor", pane: id, line, show: true });
  if (line === el.line) {
    el.shut = el.shut === line ? null : line;
    return paintThreads(id);
  }
  act({ act: "set_cursor", pane: id, line });
}
