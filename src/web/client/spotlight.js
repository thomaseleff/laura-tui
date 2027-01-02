// The spotlight below the panes: the search field (the pane selector's input, `selector.js`) and one
// tile per pane type, with a tile menu on a tile of two panes or more.

import { $, draft, esc, layout } from "./state.js";
import { TYPES, ic } from "./head.js";
import { focusPane, followFocus } from "./panes.js";

const tiles = $("tiles");

// The type whose tile menu the user opened with a click; a hover shows a menu too (style.css).
let open = null;

// One tile per type, in the order of the types' first panes. A tile of one pane names the pane in
// its tooltip; a tile of two panes or more shows its count and a tile menu. The focused pane's tile
// and menu row show `.on`. The same tiles aren't drawn again, so a menu under the pointer stays open
// through the layout frames.
export function paintSpotlight() {
  const by = new Map();
  for (const p of layout.panes) if (p.type) by.set(p.type, [...(by.get(p.type) ?? []), p]);
  if (open && !by.get(open)?.[1]) open = null;
  const on = ps => (ps.some(p => p.id === layout.focus) ? " on" : "");
  const html = [...by].map(([type, ps]) => {
    const icon = ic(TYPES[type]);
    if (ps.length === 1) {
      const t = esc(`${ps[0].name}  ${ps[0].id}`);
      return `<button class="tile ${type}${on(ps)} tip-up tip-c" data-id="${ps[0].id}" data-tip="${t}" aria-label="${t}">${icon}</button>`;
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

// A press outside the open tile menu's tile closes the menu.
addEventListener("pointerdown", e => {
  if (open && !e.target.closest?.(".tw.open")) (open = null), paintSpotlight();
}, true);
