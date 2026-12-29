// What an HTML file pane's page (page.js) and a browser pane's page (browser.js) share. Laura includes
// this file before theirs.

// The last request to scroll that this document did, its first one, and the observer that waits for the
// page to show, then measures how much of the element is in view.
let lauraDone, lauraFirst, lauraWait;

// Scrolls to `el`, the element of Laura's request `show` (`Show` in panel/scroll.rs), once for each
// `show.n`. Laura sends the request in each message. `draw` finds the element of Laura's last message and
// calls this again: the page can replace `el` during a wait.
// shortcut: a page that replaces the element in every frame never scrolls to it; measure in the message's
// own step if users hit it.
const lauraShow = (el, { n, to }, draw) => {
  lauraWait?.disconnect();
  lauraFirst ??= n;
  // A page that has just loaded is at its top, or where its own script put it. With no request, it shows
  // only the cursor's element.
  if (to === "top" && n === lauraFirst || to === "nothing" && n !== lauraFirst) lauraDone = n;
  if (n === lauraDone) return;
  // A pane that is too small shows no page: the request waits until the page has a size. The web app
  // can't tell when that is, since a frame shows some time after its pane grows.
  const page = document.documentElement;
  if (!page.getClientRects().length) {
    lauraWait = new ResizeObserver(() => page.getClientRects().length && draw());
    return lauraWait.observe(page);
  }
  if (to === "top") return scrollTo(0, 0), void (lauraDone = n);
  // An element that doesn't show ends the request, so the page never scrolls to it later.
  if (!el?.getClientRects().length) return void (lauraDone = n);
  // The observer sees each box that cuts the element off: the window, and a scroll box of the page's.
  lauraWait = new IntersectionObserver(([e], io) => {
    if (io !== lauraWait) return;
    io.disconnect();
    if (!el.isConnected) return draw();
    lauraDone = n;
    const { height } = e.boundingClientRect, part = e.intersectionRect.height;
    // A page that loads keeps the space above an element that is partly in view, unless the user jumped to
    // the element's line. The ratio is 1 for an element with no height that is in view.
    const out = !e.intersectionRatio || (n !== lauraFirst || to === "cursor" || to === "link") && part < height - 1;
    if (to === "highlight") el.scrollIntoView({ block: "center" });
    else if (out) el.scrollIntoView({ block: height > viewOf(el) ? "start" : "center" });
    // A link's element has no outline, so it flashes once, as a file pane's line (`.flash` in style.css).
    const green = { background: "#d6f2e1", easing: "ease-out" };
    if (to === "link") el.animate([green, { ...green, offset: .3 }, {}], 2600);
  }, { root: document });
  lauraWait.observe(el);
};

// The height of the smallest box that `el` scrolls in.
const viewOf = el => {
  let h = innerHeight;
  for (let b = el.parentElement; b; b = b.parentElement) {
    if (b.scrollHeight > b.clientHeight && b.clientHeight && getComputedStyle(b).overflowY !== "visible") h = Math.min(h, b.clientHeight);
  }
  return h;
};

// Tells the web app the boxes `[top, left, bottom, right]` of what Laura shows on the page: `th` a
// line and a box for each thread, `hl` the highlight's, and `cur` and `hov` the cursor's element and
// the element under the pointer, each a box and its tag's text. The web app draws them over the page,
// and floats the cursor's thread beside `cur`. Each page passes how to `send`, `at` (a point of its
// view in the web app's), `pick` (the element that a comment under the pointer goes on), `name` (an
// element's tag text) and, if it needs it, `onHover`.
// Returns the function that takes what to show: `threads` as `[element, line]` pairs, `cur` and `hl`.
// shortcut: the boxes reach the web app beside a browser pane's frames, not in them, and can trail
// the page by a frame while it scrolls; place them by the frame's timestamp if users see them lag.
const lauraMarks = ({ send, at, pick, name, onHover }) => {
  let s = null, hov = null, raf = 0, sent = "";
  // An element inside a closed `<dialog>` has no box.
  const box = el => {
    if (!el?.getClientRects().length) return null;
    const r = el.getBoundingClientRect(), [l, t] = at(r.left, r.top), [rt, b] = at(r.right, r.bottom);
    return [t, l, b, rt];
  };
  // Keeps the text until another element takes its place: a selector reads each parent's children.
  const tagged = () => {
    let of = null, text = "";
    return el => {
      const b = box(el);
      if (b && el !== of) [of, text] = [el, name(el)];
      return b && [b, text];
    };
  };
  const cur = tagged(), under = tagged();
  const sync = () => raf ||= requestAnimationFrame(() => {
    raf = 0;
    if (!s) return;
    const m = {
      th: s.threads.flatMap(([el, line]) => (b => (b ? [[line, ...b]] : []))(box(el))),
      hl: box(s.hl), cur: cur(s.cur), hov: under(hov),
    };
    const k = JSON.stringify(m);
    if (k !== sent) send(m);
    sent = k;
  });
  const hover = el => {
    if (el === hov) return;
    hov = el;
    onHover?.(el);
    sync();
  };
  addEventListener("mouseover", e => hover(pick(e.target)), true);
  addEventListener("mouseout", e => e.relatedTarget || hover(null), true);
  addEventListener("scroll", sync, true);
  addEventListener("resize", sync);
  // The page moves its elements without a scroll: a script's DOM change, an image that loads, a
  // transition that ends.
  if (document.body) new MutationObserver(sync).observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
  for (const type of ["load", "transitionend", "animationend"]) addEventListener(type, sync, true);
  // Laura drops the marks when the top frame navigates; a page back from the back/forward cache
  // sends its own again.
  addEventListener("pageshow", e => e.persisted && ((sent = ""), sync()));
  return state => ((s = state), sync());
};
