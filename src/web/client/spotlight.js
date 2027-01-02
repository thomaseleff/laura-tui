// The spotlight below the panes: the bubble while the shell is collapsed, the search field (the pane
// selector's input, `selector.js`), and one tile per pane type, with a tile menu on a tile of two
// panes or more.

import { $, draft, esc, layout, pane } from "./state.js";
import { TYPES, ic } from "./head.js";
import { focusPane, followFocus } from "./panes.js";
import { toggleShell } from "./bottom.js";

const bubble = $("bubble");

// The response line that the screen reader last heard; `undefined` before the first frame, whose
// line is old.
let heard;

// The bubble, while the shell is collapsed: the agent's name and one line of Laura's `bubble`
// (`Turn::bubble`): "Waiting for you", the tool at work or `Working…`, the response's first line,
// or only the name. CSS cuts the line with "…". A screen reader reads each new response line.
function paintBubble() {
  const s = pane(0), { state, text } = layout.bubble;
  const line = state === "waiting" ? "Waiting for you" : state === "name" ? "" : text ?? "";
  const response = state === "response" ? text : null;
  if (heard !== undefined && response && response !== heard) $("bubblelive").textContent = response;
  heard = response;
  bubble.hidden = !s?.collapsed;
  if (bubble.hidden) return;
  bubble.dataset.state = state;
  bubble.querySelector("b").textContent = s.name;
  bubble.querySelector(".wk").hidden = !(state === "working" && !text);
  bubble.querySelector(".ln").textContent = line;
  const t = `Open the shell  Ctrl+\``, read = line || (state === "working" ? "Working" : "");
  bubble.dataset.tip = t;
  bubble.setAttribute("aria-label", read ? `${t} · ${read}` : t);
}

bubble.addEventListener("mousedown", e => e.preventDefault());

bubble.addEventListener("click", () => (draft() ? followFocus(true) : toggleShell()));

// The dot pulses for a second after each of the shell's frames, while no hook tells the agent's turn.
export function shellBusy() {
  if (layout && layout.turn !== "unknown") return;
  bubble.classList.add("busy");
  clearTimeout(bubble.busyTimer);
  bubble.busyTimer = setTimeout(() => bubble.classList.remove("busy"), 1000);
}

const tiles = $("tiles");

// The type whose tile menu the user opened with a click; a hover shows a menu too (style.css).
let open = null;

// One tile per type, in the order of the types' first panes. A tile of one pane names the pane in
// its tooltip; a tile of two panes or more shows its count and a tile menu. The focused pane's tile
// and menu row show `.on`. The same tiles aren't drawn again, so a menu under the pointer stays open
// through the layout frames.
export function paintSpotlight() {
  paintBubble();
  const by = new Map();
  for (const p of layout.panes) if (p.type) by.set(p.type, [...(by.get(p.type) ?? []), p]);
  if (open && !by.get(open)?.[1]) open = null;
  const on = ps => (ps.some(p => p.id === layout.focus) ? " on" : "");
  const html = [...by].map(([type, ps]) => {
    const icon = ic(TYPES[type]);
    if (ps.length === 1) {
      const t = esc(`${ps[0].name}  ${ps[0].id}`);
      return `<button class="tile ${type}${on(ps)} tip-up" data-id="${ps[0].id}" data-tip="${t}" aria-label="${t}">${icon}</button>`;
    }
    const rows = ps.map(p => `<button class="tmi ${type}${p.id === layout.focus ? " on" : ""}" role="menuitem" data-id="${p.id}">`
      + `${icon}<span class="nm">${esc(p.name)}</span><span class="pid">${p.id}</span></button>`).join("");
    return `<div class="tw${open === type ? " open" : ""}" data-type="${type}">`
      + `<button class="tile ${type}${on(ps)}" aria-haspopup="menu" aria-expanded="${open === type}" aria-label="${ps.length} ${type} panes">${icon}<span class="n">${ps.length}</span></button>`
      + `<div class="tmenu" role="menu">${rows}</div></div>`;
  }).join("");
  if (tiles.dataset.html === html) return;
  tiles.dataset.html = html;
  tiles.innerHTML = html;
}

// The focus stays where it is, as on the status bar.
tiles.addEventListener("mousedown", e => e.preventDefault());

// A tile of one pane, or a tile menu's row, focuses its pane; a tile of two panes or more opens or
// closes its menu. An open draft keeps the keystrokes.
tiles.addEventListener("click", e => {
  const b = e.target.closest("[data-id]"), w = e.target.closest(".tw");
  if (!b && !w) return;
  if (draft()) return followFocus(true);
  open = b ? null : open === w.dataset.type ? null : w.dataset.type;
  paintSpotlight();
  if (b) focusPane(+b.dataset.id);
});

// A press outside the tiles and their menus closes the open tile menu. A tile's own click sets the
// menu, so the tile isn't drawn again before the click reaches it. `.tw` holds the pointer's way up.
addEventListener("pointerdown", e => {
  if (open && !e.target.closest?.(".tw, #tiles .tile")) (open = null), paintSpotlight();
}, true);
