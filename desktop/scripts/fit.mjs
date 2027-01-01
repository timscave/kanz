/*
 * What does not fit in a window: runs in the page. widths.mjs asks it on every screen.
 *
 * Nothing scrolls sideways, whatever can be used can be brought into view whole and is not covered,
 * and no amount is cut off, shortened or under another text. A drawer and a popover may lie over the page:
 * what is under them is there again once they are closed. The words on a line of Goals stay in its calendar
 * and leave the share to be read. The day of a change stays in its column.
 */
export function fit() {
  const USABLE = "a[href], button, input, select, textarea, [role=button], [role=combobox]";
  const AMOUNT = /\d[.,]\d\d(?!\d)/;
  /** Less than this is the rounding of a browser. */
  const NEAR = 1;
  const wrong = new Set();
  // What is under one of these is not in use meanwhile.
  const within = document.querySelector("dialog[open], .sidebar.open") ?? document.body;
  const isSeen = (element) =>
    element.checkVisibility({ opacityProperty: true, visibilityProperty: true }) &&
    !element.closest(".unseen, [inert]");
  const nameOf = (element) => {
    const text = element.getAttribute("aria-label") ?? element.labels?.[0]?.textContent;
    const words = (text || element.textContent || element.placeholder || "").trim();
    return `${element.tagName.toLowerCase()}.${element.getAttribute("class") ?? ""} "${words.replace(/\s+/g, " ").slice(0, 50)}"`;
  };
  const layerOf = (element) => element.closest(".drawer, .popover");
  const scrolls = (style) => /auto|scroll/.test(style.overflowX);
  const cuts = (style) => style.overflowX !== "visible";

  if (document.documentElement.scrollWidth > innerWidth + NEAR) {
    wrong.add(`the page is ${document.documentElement.scrollWidth} wide`);
  }
  for (const element of document.querySelectorAll("body *")) {
    if (element.scrollWidth <= element.clientWidth + NEAR || !isSeen(element)) continue;
    if (scrolls(getComputedStyle(element))) wrong.add(`scrolls sideways: ${nameOf(element)}`);
  }

  /** How far a box goes out of the window, or out of what cuts it, to the left or to the right. */
  const outside = (element, box) => {
    let left = 0;
    let right = innerWidth;
    for (let one = element; one && one !== document.body; one = one.parentElement) {
      if (!cuts(getComputedStyle(one))) continue;
      const { x, width } = one.getBoundingClientRect();
      left = Math.max(left, x);
      right = Math.min(right, x + width);
    }
    return Math.max(left - box.left, box.right - right);
  };

  // The amounts first, as what is used is scrolled to.
  const texts = [];
  const walk = document.createTreeWalker(within, NodeFilter.SHOW_TEXT);
  while (walk.nextNode()) {
    const node = walk.currentNode;
    const element = node.parentElement;
    if (!node.data.trim() || !isSeen(element) || element.closest("svg")) continue;
    const range = document.createRange();
    range.selectNodeContents(node);
    for (const box of range.getClientRects()) {
      if (box.width > NEAR) texts.push({ element, box, text: node.data.trim(), node });
    }
  }
  const amounts = texts.filter(({ text }) => AMOUNT.test(text));
  for (const { element, box, text } of amounts) {
    // A sentence with an amount in it goes over more lines, and a title may be shortened.
    const out = outside(element, box);
    const isShortened = getComputedStyle(element).textOverflow === "ellipsis" && text.length > 24;
    if (out > NEAR && !isShortened) {
      wrong.add(`cut off by ${Math.round(out)}: ${nameOf(element)}`);
    }
  }
  const shown = texts.filter(({ element, box }) => outside(element, box) <= NEAR);
  for (const one of amounts) {
    for (const other of shown) {
      if (other.node === one.node || layerOf(other.element) !== layerOf(one.element)) continue;
      const across =
        Math.min(one.box.right, other.box.right) - Math.max(one.box.left, other.box.left);
      const down =
        Math.min(one.box.bottom, other.box.bottom) - Math.max(one.box.top, other.box.top);
      // Lines of text are higher than their letters.
      if (across <= 2 || down <= 7) continue;
      const at = document.elementsFromPoint(one.box.x + one.box.width / 2, one.box.y + 8);
      if (at.includes(one.element) && at.includes(other.element)) {
        wrong.add(`"${other.text.slice(0, 40)}" is over "${one.text.slice(0, 40)}"`);
      }
    }
  }

  // A bar over an amount hides it too.
  const bars = [...within.querySelectorAll("i, u, div")].filter(
    (one) =>
      !one.textContent.trim() &&
      isSeen(one) &&
      getComputedStyle(one).backgroundColor !== "rgba(0, 0, 0, 0)",
  );
  for (const { element, box, text } of shown.filter((one) => amounts.includes(one))) {
    for (const bar of bars) {
      const { left, right, top, bottom } = bar.getBoundingClientRect();
      const across = Math.min(box.right, right) - Math.max(box.left, left);
      const down = Math.min(box.bottom, bottom) - Math.max(box.top, top);
      const isInLine = element.closest("li")?.contains(bar);
      if (across > 2 && down > 7 && isInLine) {
        wrong.add(`a bar is over "${text}": ${nameOf(bar)}`);
      }
    }
  }

  for (const chip of within.querySelectorAll(".goal-line .chip")) {
    const line = chip.closest(".goal-line").getBoundingClientRect();
    const share = chip.closest(".goal-line").querySelector("i").getBoundingClientRect();
    const { left, right } = chip.getBoundingClientRect();
    if (left < line.left - NEAR || right > line.right + NEAR) {
      wrong.add(`out of the calendar: ${nameOf(chip)}`);
    }
    if (left < share.right - NEAR && right > share.left)
      wrong.add(`over the share: ${nameOf(chip)}`);
  }

  for (const { element, box, text } of texts.filter((one) => one.element.matches(".change-day"))) {
    const out = box.right - element.getBoundingClientRect().right;
    if (out > NEAR) wrong.add(`out of its column by ${Math.round(out)}: "${text}"`);
  }

  const places = [...document.querySelectorAll("*")]
    .filter((one) => one.scrollTop > 0 || one.scrollLeft > 0)
    .map((one) => [one, one.scrollTop, one.scrollLeft]);
  for (const element of within.querySelectorAll(USABLE)) {
    // A long list draws other lines when it is scrolled. What is in view of it is looked at.
    if (!element.isConnected || element.disabled || !isSeen(element)) continue;
    if (/radio|checkbox/.test(element.type)) continue;
    const line = element.closest("li[data-index]");
    if (!line) element.scrollIntoView({ block: "nearest", inline: "nearest" });
    const box = element.getBoundingClientRect();
    if (line && (box.bottom > innerHeight || box.top < 0)) continue;
    const out = outside(element, box);
    if (out > NEAR) wrong.add(`outside by ${Math.round(out)}: ${nameOf(element)}`);
    if (line) continue;
    const below = Math.max(box.bottom - innerHeight, -box.top);
    if (below > NEAR && box.height < innerHeight) {
      wrong.add(`above or below the window by ${Math.round(below)}: ${nameOf(element)}`);
    }
    const at = document.elementsFromPoint(box.x + box.width / 2, box.y + box.height / 2);
    if (out <= NEAR && below <= NEAR && !at.includes(element)) {
      wrong.add(`under ${at[0] && nameOf(at[0])}: ${nameOf(element)}`);
    }
  }
  for (const [one, top, left] of places) {
    one.scrollTop = top;
    one.scrollLeft = left;
  }
  return [...wrong];
}
