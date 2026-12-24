// What an HTML file pane's page (page.js) and a browser pane's page (browser.js) share. Laura includes
// this file before theirs.

// The last request to scroll that this document did, its first one, and the observer of a request that
// waits for its element to show.
let lauraDone, lauraFirst, lauraWait;

// Scrolls to `el`, the element of Laura's request `show` (`Show` in panel/scroll.rs), once for each
// `show.n`. Laura sends the request in each message, so a request whose element doesn't show yet, such
// as in a pane that is too small, waits for a later message.
const lauraShow = (el, { n, to }) => {
  lauraWait?.disconnect();
  lauraFirst ??= n;
  if (to === "nothing") lauraDone = n;
  if (!el || n === lauraDone) return;
  // The observer sees each box that cuts the element off: the window, and a scroll box of the page's.
  lauraWait = new IntersectionObserver(([e], io) => {
    if (io !== lauraWait || !el.getClientRects().length) return;
    io.disconnect();
    lauraDone = n;
    const { height } = e.boundingClientRect, part = e.intersectionRect.height;
    // A page that loads keeps the space above an element that is partly in view.
    const out = n === lauraFirst ? !e.intersectionRatio : part < height - 1;
    if (to === "highlight") el.scrollIntoView({ block: "center" });
    else if (out) el.scrollIntoView({ block: height > viewOf(el) ? "start" : "center" });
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
