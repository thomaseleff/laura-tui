// The workspace's bottom row and corner: the notice, the hint line and the status bar.

import { $, act, draft, focused, layout, mode, modes, send, shellHidden, ui } from "./state.js";
import { ch } from "./term.js";
import { focusPane, followFocus, lastFocus, unseen } from "./panes.js";
import { frameOf } from "./pages.js";
import { shown } from "./workspaces.js";

const hintEl = $("hint"), noticeEl = $("notice");
let notice = "", noticeTimer = 0, noticePane;

// The notice shows a failed submit, which closing the draft takes down.
let noticeRetry = false;

// `retry`: the notice shows a failed submit.
export function showNotice(text, secs, pane, retry = false) {
  noticeRetry = retry;
  notice = text;
  noticePane = pane;
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => ((notice = ""), paintNotice()), secs * 1000);
  paintNotice();
}

// The notice keeps its text while it fades out. A notice for a pane shows in that pane, and any
// other in the workspace's corner, as does one whose pane closed or is too small.
export function paintNotice() {
  noticeEl.classList.toggle("on", !!notice);
  if (notice) noticeEl.textContent = notice;
  const el = noticePane !== undefined && $("p" + noticePane);
  // A collapsed shell hides its notice, so the notice goes to the corner.
  const wide = el && el.offsetWidth >= 300 && !el.matches(".collapsed");
  if (wide && noticeEl.parentNode !== el) el.appendChild(noticeEl);
  // The card fits below the pane header, else it goes to the workspace's corner.
  const fits = wide && noticeEl.offsetHeight <= el.offsetHeight - 3 * ch - 20;
  if (!fits && noticeEl.parentNode !== $("grid")) $("grid").appendChild(noticeEl);
}
// Closing the draft takes down the notice of a failed submit.
export function clearRetryNotice() {
  if (noticeRetry) (notice = ""), (noticeRetry = false), paintNotice();
}

// The pane selector's hint follows the selected row's kind: a workspace, a file or a pane.
function rowHint(h) {
  const r = $("prows").querySelector(".prow.on")?.dataset;
  return r?.url ? h.workspace : r?.path ? h.file : h.mode;
}

export function paintHint() {
  const h = layout?.hints;
  if (!h) return;
  const f = focused(), b = f?.kind === "browser" && $("p" + f.id);
  // A page's frame with the keyboard is a field that has the keystrokes, as in a browser pane.
  const typing = b?.typing || (f && document.activeElement === frameOf(f.id));
  const here = document.activeElement?.matches?.(".head .url") ? h.browser_url
    : b?.dialog ? (b.dialog.type === "beforeunload" ? h.browser_leave : h.browser_dialog) : typing ? h.browser_typing : h.pane;
  // As the keydown listener: comment mode's hint only over a file or browser pane's own plain hint.
  const own = ui.commentMode !== null && (f?.kind === "file" || b) && here === h.pane ? h.comment_mode : here;
  // The first mode with a hint shows it, so under the help and the overlay the hint line shows the
  // mode below them; with no such mode, the hint line shows the pane's.
  // Laura's `mode` hint is its first mode's with a hint; until Laura's reply to a new mode, the pane's.
  const by = {
    quit: h.mode, locked: h.mode, draft: h.mode, menu: h.workspace,
    selector: rowHint(h),
  };
  const m = modes().find(k => k in by), pairs = (m && by[m]) ?? own;
  const groups = (pairs ?? []).map(([k, label], i) => {
    const s = document.createElement("span");
    s.textContent = label;
    const sep = document.createElement("i");
    sep.className = "sep";
    // Before `laura ready`, `c` and `Shift+S` show dimmed; a hover gives the reason.
    if (!layout.agent && (k === "c" || k === "Shift+S")) {
      const o = document.createElement("span");
      o.className = "off";
      o.append(...kbds(k), s);
      return [...(i ? [sep] : []), o];
    }
    return [...(i ? [sep] : []), ...kbds(k), s];
  });
  hintEl.replaceChildren(...groups.flat());
  // Whole keystrokes only: drop the last ones that don't fit, such as beside the status bar.
  while (groups.length > 1 && hintEl.scrollWidth > hintEl.clientWidth) groups.pop().forEach(n => n.remove());
  // A repaint after `laura ready` takes away the dimmed keystroke under a shown tooltip.
  if (!hintEl.querySelector(".off")) $("htip").hidden = true;
}

// The status bar and the window's width change the hint line's width.
new ResizeObserver(() => paintHint()).observe(hintEl);

// A dimmed keystroke's reason. Not a `data-tip`: `#hint` clips its children, and `laura ready` shows as code.
hintEl.addEventListener("mouseover", e => {
  const o = e.target.closest?.(".off"), t = $("htip");
  t.hidden = !o;
  if (o) t.style.left = `${o.offsetLeft}px`;
});

hintEl.addEventListener("mouseleave", () => ($("htip").hidden = true));

// Focus back from a page's frame, such as a click on its pane header: the typing hint goes.
addEventListener("focus", () => {
  paintHint();
  visit();
});

// A visit to this workspace, which the workspace switcher and the Laura server list first. A frame
// that the Laura server's page hides stays visible to the browser, so `shown` counts too.
export const visit = () => document.visibilityState === "visible" && shown && send({ visit: true });

document.addEventListener("visibilitychange", visit);

// A keystroke's keys, split on spaces, as `<kbd>` chips.
export const kbds = k => k.split(" ").filter(Boolean).map(x => {
  const c = document.createElement("kbd");
  c.textContent = x;
  return c;
});

// The status bar: what waits on the user, in any pane. Names are the frame's, so text only.
export function paintStatus() {
  const item = (p, text, dot, tipText) => {
    const b = document.createElement("button");
    b.className = `si tip-up ${dot}`;
    b.dataset.id = p.id;
    b.dataset.tip = `${p.name} · ${tipText}`;
    const d = document.createElement("span");
    d.className = `d ${dot}`;
    const t = document.createElement("span");
    t.className = "t";
    t.textContent = `${p.name} · ${text}`;
    b.setAttribute("aria-label", `${p.name} · ${tipText}`);
    b.append(d, t);
    return b;
  };
  const review = p => {
    const d = draft()?.pane === p.id && draft().kind === "review" ? ui.box : null;
    const state = d?.busy ? "submitting" : d?.failed ? "submission failed" : d ? "review body open" : "in progress";
    return item(p, "unsubmitted inline review", d?.failed ? "bad" : "acc", `Unsubmitted inline review: ${state}`);
  };
  const items = [
    ...layout.panes.filter(p => p.threads).map(review),
    ...layout.panes.filter(p => p.unsaved).map(p => item(p, "unsaved Neovim edits", "warn", "Unsaved Neovim edits")),
  ];
  $("sbar").replaceChildren(...items);
}

// `Esc` on the collapsed shell never reaches the shell, where it interrupts the agent: it opens the
// shell. Under the lock the shell takes every keystroke.
addEventListener("keydown", e => {
  if (e.key !== "Escape" || !shellHidden() || mode() || (ui.listOpen ?? ui.moreOpen) !== null) return;
  e.preventDefault();
  e.stopPropagation(); // capture on the window: xterm.js never sees it
  toggleShell();
}, true);

// `Ctrl+\``, the shell's collapse button and the bubble: Laura collapses the shell and gives its
// focus back to the last pane that had it, or opens the shell with the focus (`Tab::toggle_shell`).
export function toggleShell() {
  act({ act: "toggle_shell", to: lastFocus });
}

$("sbar").addEventListener("mousedown", e => e.preventDefault());

$("sbar").addEventListener("click", e => {
  const b = e.target.closest("[data-id]");
  if (!b) return;
  if (draft()) return followFocus(true);
  focusPane(+b.dataset.id);
});

// Laura reloaded the pane's file: **Reloaded** for a few seconds, and the unseen marker unless
// the user is looking at the pane.
export function reloaded(id) {
  const el = $("p" + id), chip = el?.querySelector(".head .reloaded");
  if (!chip) return;
  chip.hidden = false;
  clearTimeout(el.reloadTimer);
  el.reloadTimer = setTimeout(() => (chip.hidden = true), 4000);
  if (id === layout.focus) return;
  unseen.add(id);
  el.classList.add("unseen");
}
