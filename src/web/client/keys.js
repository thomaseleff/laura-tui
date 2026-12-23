// The keystrokes that Laura takes: one function for each mode (`mode`) and for each kind of
// focused pane, the keystrokes for a browser pane's page, and the window's paste, copy and resize.

import { $, act, drawerMinimized, focused, layout, mode, MODIFIERS, on, pane, patchModes, root, send, setOverlay, terms, ui } from "./state.js";
import { tooSmall } from "./head.js";
import { fitShell, report } from "./term.js";
import { focusPane, followFocus, pointedAt, saveDrawer, sizeView, splitKey, stepDrawer } from "./panes.js";
import { answer } from "./browser-pane.js";
import { foldSay, paintHint, paintShellButton, sendReply, toggleShell } from "./bottom.js";
import { begin, beginAt, closeDraft, confirmDraft, draftBox, paintPops, paintThreads, units } from "./review.js";
import { frameOf, lineAt, setCommentMode } from "./pages.js";
import { closeSelector, openSelector, paintSelector, pickRow, pq, toggleHelp } from "./selector.js";
import { closeMenu, go, leaving } from "./workspaces.js";
import { ended } from "./main.js";

// An event's modifiers as CDP counts them: Alt 1, Ctrl 2, Meta 4, Shift 8.
export const mods = e => e.altKey | e.ctrlKey << 1 | e.metaKey << 2 | e.shiftKey << 3;
// The keystrokes a browser pane's page scrolls with when no field has the keystrokes.
const SCROLL_KEYS = ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "PageUp", "PageDown", "Home", "End", " "];
// The pane each press went to, by `code`: that pane's page takes the release too, and no other
// page takes a release.
const sent = new Map();
const toPage = (id, e) => (sent.set(e.code, id), send(browserKey(id, "down", e)));
// A keystroke for a browser pane's page. AltGr reads as Ctrl+Alt, and still types its character.
const browserKey = (pane, kind, e) => ({
  act: "browser_key", pane, kind, key: e.key, code: e.code, key_code: e.keyCode, mods: mods(e),
  text: [...e.key].length === 1 && !e.metaKey && e.ctrlKey === e.altKey ? e.key : "",
});

const FILE_KEYS = {
  ArrowLeft: p => ({ act: "scroll_h", pane: p, delta: -1 }),
  ArrowRight: p => ({ act: "scroll_h", pane: p, delta: 1 }),
  d: p => ({ act: "toggle_diff", pane: p }),
  p: p => pause(p),
  r: p => ({ act: "toggle_thread", pane: p }),
  n: p => jump(p, true),
  N: p => jump(p, false),
  x: p => ({ act: "close", pane: p }),
  h: p => ({ act: "clear_highlight", pane: p }),
};

// `n` and `N`. With no thread to find, `c` stays on what the pointer is on.
function jump(pane, next) {
  const el = $("p" + pane);
  ui.found = el.threads?.some(t => !t.lost) ? pane : null;
  // The card that comment mode hid shows again, also when the cursor is on its thread already.
  if (el.shut) (el.shut = null), paintThreads(pane);
  return { act: "jump_thread", pane, next };
}

// A resume moves the cursor to the last line, off the thread that `n` found.
function pause(pane) {
  ui.found = null;
  return { act: "toggle_pause", pane };
}

// Discards the threads, so `c` has none to answer.
function refresh(pane) {
  ui.found = null;
  return { act: "refresh", pane };
}

// The scroll to the thread moves no pointer, so Chrome sends no `pointermove` for it. Chrome can send
// the move into a page here too, on the page's frame. A page can miss the move out of it.
addEventListener("pointermove", e => {
  ui.found = null;
  if (e.target.tagName !== "IFRAME") ui.page = null;
}, true);

// Ends a keystroke that Laura takes: the page and its other listeners don't see it.
function take(e) {
  e.preventDefault();
  e.stopPropagation();
}

// F12 turns the lock on or off, and Laura moves the focus (`Tab::toggle_lock`). The lock's
// keystrokes go to the shell at once; the drawer and the shell button repaint before the reply.
function lockKey(e) {
  take(e);
  const unlock = on("locked");
  act({ act: "lock" }, undefined, [unlock ? null : "locked", "locked"]);
  if (pane(0)?.drawer) $("p0").classList.toggle("open", layout.drawer_open), paintShellButton();
  // The unlock can give the focus back to a pane: until Laura's reply, no terminal takes the keystrokes.
  // shortcut: F12 F12 within one round trip leaves no terminal focused until the next layout frame; follow the focus in the reply if users hit it.
  if (unlock) {
    for (const t of terms.values()) t.blur();
    root.focus({ preventScroll: true });
  } else followFocus(true);
  paintHint();
}

// The workspace switcher's menu takes every keystroke while it is open.
function menuKey(e) {
  take(e);
  const items = [...$("menu").querySelectorAll(".mi[data-url]")], i = items.findIndex(m => m.classList.contains("on"));
  const mark = n => items.forEach((m, j) => m.classList.toggle("on", j === n));
  if (e.key === "ArrowDown") mark(Math.min(i + 1, items.length - 1));
  else if (e.key === "ArrowUp") mark(Math.max(i - 1, 0));
  else if (e.key === "Enter" && items[i]) (closeMenu(), go(items[i].dataset.url, e.ctrlKey || e.metaKey));
  else if (e.key === "Escape" || e.key === "Tab") closeMenu();
}

// A click can open the pane selector under the lock; it still takes its keystrokes.
function selectorKey(e, ctrl, k) {
  // Ctrl+R/L/Q and Tab would reach the browser; every other keystroke goes to the input.
  if (e.key === "Escape" || (ctrl && k === "p")) return take(e), closeSelector();
  if (ctrl && k === "h") return take(e), toggleHelp();
  if (e.key === "ArrowUp" || e.key === "ArrowDown") {
    take(e);
    ui.row += e.key === "ArrowDown" ? 1 : -1;
    return paintSelector();
  }
  if (e.key === "Enter" && !e.isComposing) {
    take(e);
    // The headings are not rows: count only the rows.
    return pickRow($("prows").querySelectorAll(".prow")[ui.row], e.ctrlKey || e.metaKey);
  }
  if ((ctrl && "rlq".includes(k)) || e.key === "Tab") return take(e);
  if (document.activeElement !== pq) pq.focus();
}

// The quit question: `y` quits, and any other keystroke closes the question.
function quitKey(e) {
  take(e);
  setOverlay(null);
  if (e.key === "y") send({ quit: true });
  paintHint();
}

function draftKey(e, ctrl, k) {
  // Enter confirms; Ctrl+Enter submits a comment's thread now, or the review body, and stays on the
  // pane; Shift+Enter falls through as a newline. Ctrl+R/L/P/Q and Tab would reach the browser.
  if (e.key === "Enter" && !e.shiftKey && !e.isComposing) return take(e), confirmDraft(ctrl);
  if (e.key === "Escape") return take(e), closeDraft();
  if ((ctrl && "rlpq".includes(k)) || e.key === "Tab") return take(e);
  const box = draftBox();
  if (box && document.activeElement !== box) box.focus();
}

// The address field: Enter opens the typed URL in its pane, Esc puts the pane's URL back. True when
// the field keeps the keystroke.
function urlKey(e, ctrl, k, url) {
  if (e.key === "Enter" && !e.isComposing) {
    take(e);
    if (url.value.trim()) act({ act: "browser_navigate", pane: +url.closest(".pane").id.slice(1), url: url.value });
    return root.focus({ preventScroll: true }), true;
  }
  if (e.key === "Escape") return take(e), root.focus({ preventScroll: true }), true;
  if (ctrl && "rl".includes(k)) return take(e), true; // the viewing browser's reload and address bar
  return !toLaura(e, ctrl, k);
}

// Ctrl+P, Ctrl+Q, Ctrl+` and Ctrl+. go on to Laura from a field that keeps the other keystrokes.
const toLaura = (e, ctrl, k) => ctrl && ("pq".includes(k) || e.code === "Backquote" || e.code === "Period");

// The Reply field under the say: Enter sends the reply, Ctrl+Enter sends it and stays on the panes,
// Shift+Enter falls through as a newline, Esc folds the say and gives the keystrokes back. True when
// the field keeps the keystroke.
function replyKey(e, ctrl, k) {
  if (e.key === "Enter" && !e.shiftKey && !e.isComposing) return take(e), sendReply(ctrl), true;
  // The blur first: `followFocus` leaves the focus alone while the field has it.
  if (e.key === "Escape") return take(e), $("reply").blur(), foldSay(), followFocus(true), true;
  if (ctrl && "rl".includes(k)) return take(e), true;
  return !toLaura(e, ctrl, k);
}

// A keystroke that no mode takes: the workspace's keystrokes, then the focused pane's.
function paneKey(e, ctrl, k) {
  const f = focused();
  const url = document.activeElement?.matches?.(".head .url") && document.activeElement;
  if (url && urlKey(e, ctrl, k, url)) return;
  if (document.activeElement?.id === "reply" && replyKey(e, ctrl, k)) return;
  if (e.key === "Escape" && (ui.listOpen ?? ui.moreOpen) !== null) {
    take(e);
    ui.listOpen = ui.moreOpen = null;
    return paintPops();
  }
  // As the hint line: `Esc` leaves comment mode from a file or browser pane, after the pane's own dialog or field.
  // The shell and an editor pane's editor view keep `Esc` for their program.
  const b = f?.kind === "browser" && $("p" + f.id);
  if (e.key === "Escape" && ui.commentMode !== null && (f?.kind === "file" || b) && !b?.dialog && !b?.typing) return take(e), setCommentMode(null);
  if (ctrl && k === "p") return take(e), openSelector();
  if (ctrl && e.code === "Backquote") return take(e), toggleShell();
  if (ctrl && e.code === "Period") return take(e), act({ act: "flip_drawer" });
  if (ctrl && e.shiftKey && (e.key === "ArrowUp" || e.key === "ArrowDown") && layout.drawer_open) {
    return take(e), stepDrawer(e.key === "ArrowUp" ? 5 : -5);
  }
  // The focused grip: ↑ ↓ step the drawer's height, and Home resets it.
  if (document.activeElement?.matches?.("#p0 .grip") && !e.ctrlKey && !e.altKey && !e.metaKey) {
    if (e.key === "ArrowUp" || e.key === "ArrowDown") return take(e), stepDrawer(e.key === "ArrowUp" ? 5 : -5);
    if (e.key === "Home") return take(e), saveDrawer();
  }
  if (splitKey(e)) return take(e);
  if (ctrl && k === "q") {
    take(e);
    // Laura opens the quit question; it takes the next keystroke before Laura's layout frame.
    return act({ act: "quit" }, m => m.ok && (patchModes("quit"), paintHint()));
  }
  if (ctrl && k === "l" && f && f.pty && f.id !== 0) {
    take(e);
    return act({ act: "toggle_editor_view", pane: f.id });
  }
  // The History's list has the keystrokes of a minimized drawer, which a keystroke opens.
  if (drawerMinimized() && layout.drawer_view === "history") return act({ act: "focus", pane: 0 });
  if (f?.kind === "browser") return browserPaneKey(e, ctrl, k, f.id);
  if (f?.kind === "file") filePaneKey(e, ctrl, k, f.id);
}

function browserPaneKey(e, ctrl, k, id) {
  const el = $("p" + id);
  // The page's dialog takes Enter and Esc; a prompt's field takes the rest.
  if (el.dialog) {
    if (e.key === "Enter" && !e.isComposing) return take(e), answer(id, true);
    if (e.key === "Escape") return take(e), answer(id, false);
    return;
  }
  // A field in the page has the keystrokes, all but Esc. Ctrl+V (Cmd+V) goes on as a paste.
  if (el.typing) {
    if (e.key === "Escape") return take(e), (el.typing = false), send({ act: "browser_blur", pane: id }), paintHint();
    if ((ctrl || e.metaKey) && e.key.toLowerCase() === "v") return;
    return take(e), toPage(id, e);
  }
  if (e.altKey && !e.ctrlKey && !e.metaKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
    return take(e), act({ act: "browser_history", pane: id, delta: e.key === "ArrowLeft" ? -1 : 1 });
  }
  if (!mods(e) && SCROLL_KEYS.includes(e.key)) return take(e), toPage(id, e);
  if (ctrl && k === "r") return take(e), act(refresh(id));
  if (ctrl && k === "l") return take(e); // the browser's address bar
  const bare = !ctrl && !e.altKey && !e.metaKey;
  // `c` answers a thread first, then comments on the element under the pointer; off the page, it turns
  // on comment mode.
  // Before `laura ready`, the pick returns the notice that asks for it.
  if (bare && e.key === "c") {
    take(e);
    if (layout.agent && answerThread(id)) return;
    // On a pin, `c` comments in the pin's thread.
    const pin = el.querySelector(".mk-pin:hover"), at = pointedAt(el);
    if (pin) return beginAt(id, +pin.dataset.line);
    if (!at && layout.agent) return setCommentMode(id);
    const { x, y } = at ?? { x: -1, y: -1 };
    return begin(id, "comment", { act: "browser_pick", pane: id, x, y });
  }
  if (bare && e.key === "S") return take(e), begin(id, "review");
  if (bare && e.key === "Escape") return take(e), focusPane(0);
  if (bare && ["x", "n", "N", "r", "h"].includes(e.key)) return take(e), act(FILE_KEYS[e.key](id));
}

// `c` answers a thread before it reads the pointer's line or element: the thread that `n` or `N` found,
// else the thread whose card is under the pointer. Laura takes the acts in order, so its cursor is on
// the found thread by then. True when there is such a thread.
function answerThread(id) {
  const el = $("p" + id);
  if (ui.found === id && el.threads?.some(t => !t.lost)) return begin(id, "comment"), true;
  const card = el.querySelector(".card[data-th]:hover");
  if (card) beginAt(id, +card.dataset.th);
  return !!card;
}

// `c` on a file pane or an HTML page: a thread's answer, a comment on the line or element under the
// pointer, or comment mode with neither there.
function commentKey(id) {
  const el = $("p" + id), fr = frameOf(id);
  if (tooSmall(el)) return;
  // Laura's notice says why it takes no comment before `laura ready` and in the diff view.
  if (!layout.agent || pane(id).diff) return begin(id, "comment");
  if (answerThread(id)) return;
  // A page that opens under a still pointer reports no move, and Chrome can keep the frame's `:hover`
  // off after the pointer comes back, so either one counts.
  const inPage = fr && (ui.page === fr || fr.matches(":hover"));
  const line = fr ? inPage && fr.at : lineAt(el)?.dataset.line;
  if (line) beginAt(id, +line);
  else setCommentMode(id);
}

function filePaneKey(e, ctrl, k, id) {
  if (ctrl && k === "r") return take(e), act(refresh(id));
  if (ctrl && k === "l") return take(e); // the browser's address bar
  const bare = !ctrl && !e.altKey && !e.metaKey;
  if (bare && e.key === "Escape") return take(e), focusPane(0);
  if (bare && e.key === "c") return take(e), commentKey(id);
  if (bare && e.key === "S") return take(e), begin(id, "review");
  // A page has no rows for the arrows to scroll.
  if (e.key.startsWith("Arrow") && frameOf(id)) return;
  if (bare && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
    take(e);
    return $("p" + id).querySelector(".rows").scrollBy({ top: e.key === "ArrowDown" ? 48 : -48, behavior: e.repeat ? "instant" : "smooth" });
  }
  const make = bare && FILE_KEYS[e.key];
  if (make) {
    take(e);
    act(make(id));
  }
}

addEventListener("keydown", e => {
  const m = mode();
  if (!layout || ended || m === "overlay" || MODIFIERS.includes(e.key)) return;
  const ctrl = e.ctrlKey && !e.altKey;
  const k = e.key.length === 1 && ctrl ? e.key.toLowerCase() : e.key;
  // The menu closes first: the user sees the shell, and the wait ends, only once the menu is gone.
  if (e.key === "F12") return m === "menu" && closeMenu(), lockKey(e);
  if (m === "menu") return menuKey(e);
  if (m === "help") return take(e), toggleHelp();
  if (m === "selector") return selectorKey(e, ctrl, k);
  if (m === "quit") return quitKey(e);
  if (m === "locked") return;
  if (ctrl && k === "h") return take(e), toggleHelp();
  if (m === "draft") return draftKey(e, ctrl, k);
  paneKey(e, ctrl, k);
});

// A browser pane's page takes a paste while a field has the keystrokes.
const typing = () => {
  const f = focused();
  return mode() === null && f?.kind === "browser" && $("p" + f.id).typing && !$("p" + f.id).dialog && f.id;
};

addEventListener("keyup", e => {
  const id = sent.get(e.code);
  if (sent.delete(e.code)) send(browserKey(id, "up", e));
});

addEventListener("paste", e => {
  const id = typing();
  if (!id || e.target.closest?.("input, textarea")) return;
  e.preventDefault();
  send({ act: "browser_text", pane: id, text: e.clipboardData.getData("text") });
});

// Selecting copies on release, as in the TUI. A file pane copies its text without the gutter,
// joining the wrapped rows of one line with a space, as `mouse::extract_panel` does, and with a blank
// line above a `data-sp` block. A selection in a thread or popover copies as shown.
addEventListener("mouseup", e => {
  const el = e.target.closest?.(".pane");
  if (!el) return;
  const id = +el.id.slice(1);
  setTimeout(() => {
    const t = terms.get(id);
    if (!["file", "browser"].includes(pane(id)?.kind)) {
      if (t?.hasSelection()) navigator.clipboard?.writeText(t.getSelection());
      return;
    }
    const sel = getSelection();
    if (sel.isCollapsed || !sel.rangeCount) return;
    const range = sel.getRangeAt(0);
    const rows = el.querySelector(".rows");
    let out = "", prev = null;
    for (const row of units(rows)) {
      if (!range.intersectsNode(row)) continue;
      const r = document.createRange();
      r.selectNodeContents(row);
      if (row.contains(range.startContainer)) r.setStart(range.startContainer, range.startOffset);
      if (row.contains(range.endContainer)) r.setEnd(range.endContainer, range.endOffset);
      const frag = r.cloneContents();
      frag.querySelectorAll(".g").forEach(g => g.remove());
      frag.querySelectorAll("td + td, th + th").forEach(c => c.prepend("\t"));
      if (prev !== null) out += row.dataset.row === prev ? " " : "sp" in row.dataset ? "\n\n" : "\n";
      // ponytail: strips push_html's leading newline, and with it a code block's leading blank lines
      out += frag.textContent.replace(/^\n+/, "").trimEnd();
      prev = row.dataset.row;
    }
    if (!out && !e.target.closest("textarea")) out = sel.toString();
    if (out) navigator.clipboard?.writeText(out);
  });
});

addEventListener("resize", () => {
  report();
  fitShell();
  paintHint();
  // A zoom changes the pixel ratio, not always the pane's size.
  layout?.panes.forEach(p => sizeView(p.id));
});

// Ask before a stray Ctrl+W closes the tab.
addEventListener("beforeunload", e => ended || leaving || e.preventDefault());
