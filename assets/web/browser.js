// Laura's script in a browser pane's page (#107), in an isolated world that the page's scripts can't
// see. Laura sends the pane's threads and cursor through `__laura.set`, and this script finds each
// thread's element: the element that its CSS selector finds, else the element that its quote starts.
// `__laura.pick` names the element at a point, and `__laura.find` the element that the agent's
// selector finds. Through the `laura` binding, the script tells Laura the boxes of the elements that
// the web app outlines, and the threads whose element is not on the page.
const reply = m => typeof laura === "function" && laura(JSON.stringify(m));
// A mobile page with no meta viewport lays out wider than the device and shows zoomed out. The
// frame, and so the web app, is in the visual viewport's px. A point in a frame goes through each
// frame's box up to the top page; a cross-origin frame has no `frameElement`, and no point.
const toFrame = (x, y) => {
  for (let w = window; w !== top; w = w.parent) {
    const f = w.frameElement;
    if (!f) return null;
    const r = f.getBoundingClientRect();
    [x, y] = [x + r.left + f.clientLeft, y + r.top + f.clientTop];
  }
  const v = top.visualViewport;
  return [(x - v.offsetLeft) * v.scale, (y - v.offsetTop) * v.scale];
};
if (window === top) {
  const flat = s => (s ?? "").replace(/\s+/g, " ").trim();
  const cut = (s, n) => (s.length > n ? "…" + s.slice(s.length - n + 1) : s);
  const real = el => (el && !el.matches("html, body, head") ? el : null);
  // A unique `#id`, else `tag:nth-of-type(n)` steps up to `body`, with `nth` only among same-tag
  // siblings. `body > ` pins a path that a deeper element also matches.
  const selectorOf = el => {
    const steps = [];
    for (let e = el; e && e !== document.body && e !== document.documentElement; e = e.parentElement) {
      const id = e.id && "#" + CSS.escape(e.id);
      if (id && document.querySelectorAll(id).length === 1) {
        steps.unshift(id);
        break;
      }
      const same = [...(e.parentElement?.children ?? [])].filter(s => s.localName === e.localName);
      steps.unshift(same.length > 1 ? `${e.localName}:nth-of-type(${same.indexOf(e) + 1})` : e.localName);
    }
    const sel = steps.join(" > ");
    return document.querySelector(sel) === el ? sel : "body > " + sel;
  };
  const quoteOf = el => Array.from(flat(el.textContent)).slice(0, 60).join("");
  // The selector's element when its text still starts with the quote, else the deepest element whose
  // text does, else the selector's element (a hot update changed its text).
  // ponytail: the quote search reads every element's text, O(n²) on a large page; index the text if
  // a large page lags.
  const find = t => {
    let el = null;
    try { el = document.querySelector(t.selector); } catch {}
    if (el && quoteOf(el) === t.quote) return el;
    let best = null;
    if (t.quote) {
      for (const e of document.body.querySelectorAll("*")) {
        if ((!best || best.contains(e)) && flat(e.textContent).startsWith(t.quote)) best = e;
      }
    }
    return best ?? el;
  };
  // A hash-routed app's route, such as `#/settings`, is a page of its own.
  const here = () => /^#!?\//.test(location.hash) ? location.href : location.href.split("#")[0];
  const vv = visualViewport;
  let state = null, apply = null, lastLost = null, timer = 0;
  // The lines of the threads whose element this document has shown.
  const seen = new Set();
  // Draws the threads on this page; returns the lines of those whose element is not on the page.
  const draw = () => {
    if (!apply || !state) return [];
    const threads = [], lost = [];
    for (const t of state.threads) {
      if (t.url !== here()) continue;
      const el = real(find(t));
      if (el) {
        threads.push([el, t.line]);
        seen.add(t.line);
      } else lost.push(t.line);
    }
    const c = state.cursor?.url === here() ? real(find(state.cursor)) : null;
    const hl = state.highlight?.url === here() ? real(find(state.highlight)) : null;
    apply({ threads, cur: c, hl });
    // Chrome restores the scroll of a page that loads, so the page shows the cursor's element only for
    // a thread (#418).
    const th = state.threads.some(t => t.line === state.cursor?.line);
    lauraShow(state.show.to === "highlight" ? hl : th ? c : null, state.show, draw);
    return lost;
  };
  // 500 ms after the page stops changing, once it has loaded: a hot update or a script's render
  // replaces elements, which then show again.
  // ponytail: a page that changes its DOM more often than every 500 ms (a clock) never runs the
  // check; check on a timer too if a page needs it.
  // An element that this document hasn't shown yet gets 5 s from the start of the load, for a page
  // that shows it after it gets its data. An element that the page showed and then lost doesn't wait.
  // ponytail: data that arrives more than 5 s after the page starts to load still gives the notice;
  // wait on the page's requests if users hit it.
  const check = () => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      if (document.readyState !== "complete" || !state) return;
      const lost = draw();
      if (performance.now() < 5000 && lost.some(l => !seen.has(l))) {
        timer = setTimeout(check, 5000 - performance.now());
        return;
      }
      const key = here() + " " + lost;
      if (key !== lastLost) reply({ lost, url: here() });
      lastLost = key;
    }, 500);
  };
  // A thread's element keeps the thread's selector and quote after the page changes its text, so a
  // pick or the agent's selector on it names the thread.
  const name = (el, selector) => {
    const on = state?.threads.find(t => t.url === here() && real(find(t)) === el);
    return on ? { selector: on.selector, quote: on.quote, url: on.url } : { selector, quote: quoteOf(el), url: here() };
  };
  globalThis.__laura = {
    set(s) {
      state = s;
      draw();
      check();
    },
    pick(x, y) {
      [x, y] = [x / vv.scale + vv.offsetLeft, y / vv.scale + vv.offsetTop];
      // ponytail: no selector reaches into a shadow root or a frame, so the element is the web
      // component or the frame; add piercing selectors when users comment inside web components.
      const el = document.elementsFromPoint(x, y).find(e => e.matches("body *"));
      if (!el) return null;
      return name(el, selectorOf(el));
    },
    // The agent's selector, as the agent wrote it.
    find(sel) {
      let el;
      try { el = real(document.querySelector(sel)); } catch { return { error: "invalid" }; }
      return el && name(el, sel);
    },
  };
  // The script runs before the page has a `body`. A document with no `body` (an SVG file) gets no
  // threads.
  const start = () => {
    if (!document.body) return;
    apply = lauraMarks({
      send: marks => reply({ marks }),
      at: toFrame,
      pick: t => real(t?.closest?.("body *") ?? null),
      name: el => cut(selectorOf(el), 40),
    });
    new MutationObserver(check)
      .observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
    addEventListener("load", check);
    draw();
    check();
  };
  if (document.readyState === "loading") addEventListener("DOMContentLoaded", start, { once: true });
  else start();
}
// Each click and input in any frame, for the web app's marks of the agent's clicks and typing. Laura
// drops the user's own. A click with no pointer (a script's `click()`, a key) marks the element's
// center.
// ponytail: a page's own script click() or input event, while no input of the user's waits for
// Chrome's reply, also shows a mark; it can't be told from the agent's script click. This includes
// a page that clicks or types some time after the user's input (a `setTimeout` after the user's
// click or `Enter`). Tag the page's own events if users see these marks.
// ponytail: a cross-origin frame runs in its own process, which Laura's script doesn't reach; no
// mark there.
{
  const box = e => e.target instanceof Element ? e.target.getBoundingClientRect() : null;
  addEventListener("click", e => {
    const r = box(e);
    const at = e.detail ? toFrame(e.clientX, e.clientY) : r && toFrame(r.left + r.width / 2, r.top + r.height / 2);
    at && reply({ click: at });
  }, true);
  addEventListener("input", e => {
    const r = box(e), at = r && toFrame(r.left, r.top);
    at && reply({ type: [...at, r.width * top.visualViewport.scale, r.height * top.visualViewport.scale] });
  }, true);
}
