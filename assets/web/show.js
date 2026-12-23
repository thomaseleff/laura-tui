// Whether and how a page scrolls to an element of Laura's: shared by an HTML file pane's page (page.js,
// draw.js) and a browser pane's page (browser.js). Laura includes this file before theirs.

// What cuts off `el`: the window, and each box that scrolls or hides its overflow.
// - The overflow of `body` is the window's, unless `html` has its own.
// - A static box doesn't cut off an `absolute` element, unless it is the element's `offsetParent`, such as a
//   box with a `transform`. A static `body` is the `offsetParent` of an element that no box holds.
// - No box cuts off a `fixed` element.
// shortcut: a `fixed` element in a box with a `transform`, a `clip-path` and the boxes outside a shadow root
// are left out; add them if a user's page needs them.
const lauraBoxes = el => {
  const boxes = [new DOMRect(0, 0, innerWidth, innerHeight)], { body, documentElement: html } = document;
  const end = getComputedStyle(html).overflow === "visible" ? body : html;
  for (let b = el, abs = null; b && b !== end; b = b.parentElement) {
    const { position, overflow, display } = getComputedStyle(b);
    const free = abs && position === "static" && (b === body || abs.offsetParent !== b);
    const cuts = overflow !== "visible" && display !== "inline" && display !== "contents";
    if (b !== el && !free && cuts) boxes.push(b.getBoundingClientRect());
    if (position === "fixed") break;
    if (!free) abs = position === "absolute" ? b : null;
  }
  return boxes;
};

// Whether some of `el` is in view.
const lauraInView = el => {
  const r = el.getBoundingClientRect();
  return lauraBoxes(el).every(b => r.bottom > b.top && r.top < b.bottom && r.right > b.left && r.left < b.right);
};

// Scrolls to `el`. A `jump` puts it in the middle, or its top at the top when it is taller than a box, also
// when a part of it is in view. Without a jump, any part in view is enough, and so is the pointer on it: an
// element can show outside its own box, such as a dialog in an empty `div`.
const lauraShow = (el, jump) => {
  const r = el.getBoundingClientRect(), boxes = lauraBoxes(el);
  if (jump && boxes.some(b => r.top < b.top || r.bottom > b.bottom)) {
    return el.scrollIntoView({ block: boxes.some(b => r.height > b.height) ? "start" : "center" });
  }
  if (!lauraInView(el) && !el.matches(":hover")) el.scrollIntoView({ block: "nearest" });
};
