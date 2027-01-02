// The workspace's bottom line and corner: the notice, the hint line, the status bar and the shell
// button.

import { $, act, acts, draft, focused, layout, mode, modes, pane, send, shellHidden, shellSeen, ui } from "./state.js";
import { ch } from "./term.js";
import { focusPane, followFocus, lastFocus, unseen } from "./panes.js";
import { frameOf } from "./pages.js";
import { latestSay } from "./history.js";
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
  const here = document.activeElement?.id === "reply" ? h.reply : document.activeElement?.matches?.(".head .url") ? h.browser_url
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
  // Whole keystrokes only: drop the last ones that don't fit, such as beside the shell button.
  while (groups.length > 1 && hintEl.scrollWidth > hintEl.clientWidth) groups.pop().forEach(n => n.remove());
  // A repaint after `laura ready` takes away the dimmed keystroke under a shown tooltip.
  if (!hintEl.querySelector(".off")) $("htip").hidden = true;
}

// The shell button, the shell's name and the status bar change the hint line's width.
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
  paintShellButton();
}

// The shell button's say folds to one line on the user's click outside the shell button or keystroke,
// so the card doesn't cover the pane (#275), and only then: the user reads a long say while the
// pointer moves (#293). `sayAt`: the time of the say the user last saw open, so a new say opens in full.
let folded = false, sayAt = null, hoverTimer = 0;
const fold = on => {
  clearTimeout(hoverTimer);
  if (folded !== on) (folded = on), paintShellButton();
};

// The shell button: the shell's name, and `open` while the user sees the shell (`shellSeen`). While
// the user doesn't see the shell, and only while Laura's `said` holds,
// the agent's latest say: it grows upward as a card, with the Reply field, until the user folds it
// to one line. While the shell waits with no say since the user last sent a message, `Waiting for
// you` in its place. The agent's `turn` (`tab/turn.rs`): while it works, the dot pulses and
// the tool at work (`tool`), else `Working…`, follows the name, also beside a say; while it asks,
// or after a turn that ended with no response, `Waiting for you` too. While it asks, a say's card
// hides its Reply field, which keeps its text, so the user answers in the shell. A say's card tops
// itself with the amber `Waiting for you` and `Go to the shell` while the turn asks or ended, or
// while the shell waits and no hook tells the turn: with the hooks, a bell after `Stop` only ends
// the turn (#295). A click goes to the shell while the user doesn't see it, else collapses it.
export function paintShellButton() {
  const b = $("sbtn"), s = pane(0);
  b.hidden = !s;
  // `.sbtn.long` shows the button over `[hidden]`, so a hidden button folds its card too.
  if (b.hidden) {
    b.classList.remove("long");
    $("sayc").querySelector(".reply").hidden = true;
  }
  if (!layout || b.hidden) return;
  const seen = shellSeen(), ask = layout.turn === "asking" && !seen;
  const waits = ask || (layout.turn === "ended" && !seen);
  const say = latestSay();
  if (say && say.at !== sayAt) {
    sayAt = say.at;
    folded = false;
  }
  const html = !seen && layout.said && !layout.unsaid ? say?.html ?? null : null, said = b.querySelector(".said");
  if (said.dataset.html !== (html ?? "")) {
    said.innerHTML = html ?? "";
    said.dataset.html = html ?? "";
  }
  said.hidden = !html;
  const waitSay = !!html && (waits || (layout.waiting && layout.turn === "unknown")), wait = layout.unsaid || (waits && !html);
  // `Ctrl+\`` does the click's action, except on an open shell without the focus, which it collapses.
  const key = seen || s.collapsed;
  const t = (seen ? "Collapse the shell" : "Go to the shell") + (key ? "  Ctrl+`" : "");
  const working = layout.turn === "working", wk = working && !seen && !wait;
  b.classList.toggle("says", !!html);
  b.classList.toggle("long", !!html && !folded);
  b.classList.toggle("ask", waitSay);
  b.classList.toggle("working", working);
  $("sayc").querySelector(".reply").hidden = !html || folded || ask;
  // `Ctrl+Enter` keeps the focus on the panes only while a hook tells the turn (`Tab::can_stay`).
  $("sayc").querySelector(".stay").hidden = !layout.stay;
  $("sayc").querySelector(".nostay").hidden = layout.stay;
  b.classList.toggle("open", seen);
  b.querySelector("kbd").hidden = !key;
  b.classList.toggle("wait", wait);
  b.querySelector(".say").hidden = !wait;
  b.querySelector(".wt").hidden = b.querySelector(".gt").hidden = !waitSay;
  const tool = wk ? layout.tool : null, tl = b.querySelector(".tl");
  b.querySelector(".wk").hidden = !wk || !!tool;
  tl.hidden = !tool;
  tl.textContent = tool ?? "";
  b.querySelector("b").textContent = s.name;
  b.dataset.tip = t;
  const state = wait ? "Waiting for you" : waitSay ? `Waiting for you · ${said.textContent}` : html ? `${wk ? `${tool ?? "Working"} · ` : ""}${said.textContent}` : wk ? tool ?? "Working" : "";
  b.setAttribute("aria-label", state ? `${t} · ${state}` : t);
}

$("sbtn").addEventListener("mousedown", e => e.preventDefault());

// A mouse over the shell button opens the say after a moment, so a mouse that passes over the bottom
// line doesn't flash the card; keyboard focus opens it at once. The say stays open until the user
// dismisses it with `Esc`, clicks outside the shell button or types (WCAG 1.4.13).
$("sbtn").addEventListener("mouseenter", () => (clearTimeout(hoverTimer), (hoverTimer = setTimeout(() => fold(false), 400))));
$("sbtn").addEventListener("mouseleave", () => clearTimeout(hoverTimer));
$("sbtn").addEventListener("focus", () => fold(false));
$("sbtn").addEventListener("keydown", e => {
  if (e.key !== "Escape" || folded) return;
  e.preventDefault();
  e.stopPropagation();
  fold(true);
});
// A click or a keystroke outside the say's card folds the say.
addEventListener("pointerdown", e => !e.target.closest?.("#sayc") && fold(true), true);
// `Esc` on the collapsed shell never reaches the shell, where it interrupts the agent: it folds an
// open say, else opens the shell. Under the lock the shell takes every keystroke.
addEventListener("keydown", e => {
  if (e.target === $("sbtn") || e.target === $("reply")) return;
  if (e.key === "Escape" && shellHidden() && !mode() && (ui.listOpen ?? ui.moreOpen) === null) {
    e.preventDefault();
    e.stopPropagation(); // capture on the window: xterm.js never sees it
    return $("sbtn").classList.contains("long") ? fold(true) : toggleShell();
  }
  fold(true);
}, true);
// A page's frame sends its click as a message, which the window's `pointerdown` doesn't see.
export const foldSay = () => fold(true);

$("sbtn").addEventListener("click", () =>
  draft() ? followFocus(true) : shellSeen() || pane(0)?.collapsed ? toggleShell() : focusPane(0));

// The draft keeps the keystrokes: a click on the Reply field gives the draft's box its focus back.
$("reply").addEventListener("mousedown", e => draft() && (e.preventDefault(), followFocus(true)));
// The hint line names the field's keystrokes while the field has them.
$("reply").addEventListener("focus", () => paintHint());
$("reply").addEventListener("blur", () => paintHint());
// The field grows with its lines; its CSS caps the height.
const fitReply = f => ((f.style.height = "auto"), (f.style.height = `${f.scrollHeight + f.offsetHeight - f.clientHeight}px`));
$("reply").addEventListener("input", e => fitReply(e.target));

// The Reply field's `Enter`: Laura writes the reply into the shell and moves the focus to the open shell;
// `stay` (`Ctrl+Enter`) keeps the focus on the panes. A failed write keeps the text, and an empty
// field sends nothing. Until Laura answers a reply, a second `Enter` sends nothing; a close empties
// `acts`, so a dropped reply doesn't lock the field.
let replying = null;
export function sendReply(stay) {
  const f = $("reply"), text = f.value;
  if (!text.trim() || acts.some(a => a.then === replying)) return;
  replying = r => {
    if (!r.ok) return;
    // Text typed before Laura's answer stays. The CSS height, not `fitReply`: a fold before the answer
    // hides the field, where `scrollHeight` reads 0.
    if (f.value === text) (f.value = ""), (f.style.height = "");
    // A sent reply ends the say, which hides the field: the focus follows Laura's.
    f.blur();
    followFocus(true);
  };
  // The say's `at` names the say the user read, not a newer one that reaches Laura first.
  act({ act: "reply", text, at: latestSay()?.at, after: stay ? "stay" : "shell" }, replying);
}

// The dot pulses for a second after each of the shell's frames, while no hook tells the agent's turn.
export function shellBusy() {
  if (layout && layout.turn !== "unknown") return;
  const b = $("sbtn");
  b.classList.add("busy");
  clearTimeout(b.busyTimer);
  b.busyTimer = setTimeout(() => b.classList.remove("busy"), 1000);
}

// `Ctrl+\``, the shell's collapse button and the shell button on the shell: Laura collapses the
// shell and gives its focus back to the last pane that had it, or opens the shell with the focus
// (`Tab::toggle_shell`).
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
