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
