// Whether and how a page scrolls to an element of Laura's: shared by an HTML file pane's page (page.js,
// draw.js) and a browser pane's page (browser.js). Laura includes this file before theirs.

// What cuts off `el`: the window, and each box that scrolls or hides its overflow. A `fixed` element
// is in no box, and an `absolute` element is in none that its containing block is outside of.
const lauraBoxes = el => {
  const boxes = [new DOMRect(0, 0, innerWidth, innerHeight)];
  for (let b = el, position; b && b !== document.body; b = b.parentElement) {
    const s = getComputedStyle(b), free = position === "absolute" && s.position === "static";
    if (b !== el && !free && s.overflow !== "visible") boxes.push(b.getBoundingClientRect());
    if (s.position === "fixed") break;
    if (s.position !== "static") position = s.position;
  }
  return boxes;
};

// Whether some of `el` is in view.
const lauraInView = el => {
  const r = el.getBoundingClientRect();
  return lauraBoxes(el).every(b => r.bottom > b.top && r.top < b.bottom && r.right > b.left && r.left < b.right);
};

// Scrolls to `el` when it is not in view. A `jump` puts it in the middle, or its top at the top when it
// is taller than a box. Without a jump, an element that is larger than a box and starts in view shows
// already: `nearest` would cut off the space before it. For an element that fits, `nearest` only
// moves it off a scroll bar.
const lauraShow = (el, jump) => {
  const r = el.getBoundingClientRect(), boxes = lauraBoxes(el);
  if (jump && boxes.some(b => r.top < b.top || r.bottom > b.bottom)) {
    return el.scrollIntoView({ block: boxes.some(b => r.height > b.height) ? "start" : "center" });
  }
  const larger = boxes.some(b => r.height > b.height || r.width > b.width);
  const starts = boxes.every(b => r.top >= b.top && r.top < b.bottom && r.left >= b.left && r.left < b.right);
  if (!larger || !starts) el.scrollIntoView({ block: "nearest" });
};
