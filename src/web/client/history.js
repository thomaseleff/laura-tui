// The session's says from the `history` frame, for the shell button, until #456 gives the say its
// own place. A say is Laura's HTML of the agent's markdown.

import { $ } from "./state.js";
import { paintShellButton } from "./bottom.js";

// The says: a `history` frame's rows from its `from` on, after the rows before it.
let rows = [];
// A frame came before: the says of the page's first frame are old, and a screen reader doesn't read them.
let heard = false;

export function onHistory(m) {
  const before = latestSay()?.at;
  rows = m.from ? rows.slice(0, m.from).concat(m.rows) : m.rows;
  const say = latestSay();
  if (heard && say && say.at !== before) {
    const text = document.createElement("div");
    text.innerHTML = say.html;
    $("saylive").textContent = text.textContent;
  }
  heard = true;
  paintShellButton();
}

// The session's latest say, `{at, html}` with Laura's HTML, for the shell button; null before a say.
export const latestSay = () => rows.at(-1) ?? null;
