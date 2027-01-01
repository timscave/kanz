/*
 * Goes over every screen of the sample budget with the keys alone. On each one, Tab and the arrows
 * reach all that can be used, what has the focus shows it and has a name, and the text can be read:
 * no contrast under WCAG AA, but for amounts that are zero and for what cannot be used.
 */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { kanz, place, quit } from "./app.mjs";

/** The day of the sample budget. */
const TODAY = "2026-12-15";
/** More stops than any screen has. */
const ENOUGH = 200;
/** How far the arrows go down a list before they go to its end. */
const LINES = 60;

/** Runs in the page: what the walk asks of it. */
function helpers() {
  const LIST = "[role=list], [role=group], section, main";
  const USABLE = "a[href], button, input, select, textarea, [role=button], [role=combobox]";
  const nameOf = (element) => {
    const by = element.getAttribute("aria-labelledby")?.split(" ") ?? [];
    const texts = by.map((id) => document.getElementById(id)?.textContent);
    const label = element.getAttribute("aria-label") ?? element.labels?.[0]?.textContent;
    return (texts.join(" ") || label || element.textContent || "").trim().replace(/\s+/g, " ");
  };

  /**
   * What the walk knows an element by. A long list draws only what is near the view, and hears of a
   * scroll a frame late, so it may take a line out of the page and draw it again as another element.
   * A line there is known by its place, and what is in the line by its place in it.
   */
  const lists = [];
  const lineOf = (element) => element.closest("li[data-index]");
  const numberOf = (element) => Number(lineOf(element)?.dataset.index);
  const placeOf = (element) => {
    const line = lineOf(element);
    if (!line) return element;
    if (!lists.includes(line.parentElement)) lists.push(line.parentElement);
    const inLine = [...line.querySelectorAll(USABLE)].indexOf(element);
    return `${lists.indexOf(line.parentElement)} ${numberOf(element)} ${inLine}`;
  };

  /** How an element and what is around it are drawn: one of these shows the focus. */
  const drawn = (element) => {
    const all = [element, element.nextElementSibling];
    for (let one = element.parentElement; one && all.length < 6; one = one.parentElement) {
      all.push(one);
    }
    const look = (one) => {
      const { outlineStyle, outlineWidth, borderColor, boxShadow } = getComputedStyle(one);
      return [outlineStyle, outlineWidth, borderColor, boxShadow].join(" ");
    };
    return all.map((one) => one && look(one));
  };

  const luminance = (colour) => {
    const [r, g, b] = colour.map((part) => {
      const value = part / 255;
      return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const parts = (colour) => {
    const [r, g, b, alpha = 1] = colour.match(/[\d.]+/g).map(Number);
    return { rgb: [r, g, b], alpha };
  };
  /** What is drawn behind the middle of a box: also what lies under it without holding it. */
  const behind = (element, box) => {
    const at = document.elementsFromPoint(box.x + box.width / 2, box.y + box.height / 2);
    const under = at.slice(at.indexOf(element));
    if (!at.includes(element)) {
      under.length = 0;
      for (let one = element; one; one = one.parentElement) under.push(one);
    }
    const colours = under.map((one) => parts(getComputedStyle(one).backgroundColor));
    return colours.find(({ alpha }) => alpha === 1)?.rgb ?? [255, 255, 255];
  };
  /** What is wrong with the contrast of a text, if anything is. */
  const faint = (element, text, box, style) => {
    if (box.width < 2 || element.closest(".unseen, :disabled")) return undefined;
    // A field that cannot be used draws its words outside of the input.
    if (element.closest(":has(> input:disabled)")) return undefined;
    if (/^[−-]?0([.,]0+)?$/.test(text)) return undefined;
    const back = behind(element, box);
    const { rgb, alpha } = parts(element instanceof SVGElement ? style.fill : style.color);
    const front = rgb.map((part, at) => part * alpha + back[at] * (1 - alpha));
    const [light, dark] = [luminance(front), luminance(back)].sort((a, b) => b - a);
    const contrast = (light + 0.05) / (dark + 0.05);
    const size = Number.parseFloat(style.fontSize);
    const isLarge = size >= 24 || (size >= 18.66 && Number(style.fontWeight) >= 700);
    if (contrast >= (isLarge ? 3 : 4.5)) return undefined;
    return `"${text.slice(0, 40)}": ${contrast.toFixed(2)}, ${rgb} on ${back}`;
  };

  const isSeen = (element) =>
    element.checkVisibility({ opacityProperty: true, visibilityProperty: true });
  const usableIn = (box) =>
    [...box.querySelectorAll(USABLE)].filter((one) => !one.disabled && isSeen(one));
  /**
   * The modal or the popover that is open, where the walk stays. A popover in a modal comes after it. A
   * drawer is a part of the page, and its list stays in use, so the walk goes through both.
   */
  const openPart = () => [...document.querySelectorAll("dialog[open], .popover")].at(-1);

  window.walk = {
    /** What had the focus, by its place, as the element it was the last time. */
    stops: new Map(),
    longLists: new Set(),
    /** The lines that the arrows went past. They may not be drawn any more when it is asked. */
    passed: [],

    /** The next Tab goes to the first stop of the page, or of the modal or the popover that is open. */
    start() {
      this.part = openPart();
      // Tab closes a popover when it leaves it, and then nothing of it is there to be asked.
      this.inPopover = this.part?.matches(".popover") && usableIn(this.part);
      const mark = document.createElement("i");
      mark.tabIndex = -1;
      (this.part ?? document.body).prepend(mark);
      mark.focus();
      mark.remove();
      this.stops = new Map();
      this.longLists = new Set();
      this.passed = [];
      this.last = undefined;
    },

    /** The list with the focus is longer than the arrows went. */
    isLong() {
      this.longLists.add(document.activeElement.closest(LIST));
    },

    /** Back to where the arrows started, so that Tab goes on from there. */
    back(name) {
      const drawnNow = [...this.stops.values()].filter((one) => one.isConnected);
      const named = drawnNow.find((one) => nameOf(one) === name);
      named?.focus({ focusVisible: true, preventScroll: true });
      this.last = named && placeOf(named);
    },

    /** The same as `stop`, after an arrow that goes down by one line. */
    down() {
      const from = this.lastLine;
      const stop = this.stop();
      for (let line = from + 1; line < this.lastLine; line += 1) {
        this.passed.push(`line ${line + 1}, before ${stop.name}`);
      }
      return stop;
    },

    /** What has the focus now, and whether it is where it was. Nothing when it left the page or its part. */
    stop() {
      const element = document.activeElement;
      if (!element || element === document.body) return undefined;
      if (this.part && !this.part.contains(element)) return undefined;
      const place = placeOf(element);
      const isSame = place === this.last;
      const wasSeen = this.stops.has(place);
      this.last = place;
      this.lastLine = numberOf(element);
      this.stops.set(place, element);
      if (isSame || wasSeen) {
        const isAmount = element.hasAttribute("data-assigned");
        return { isSame, isSeen: true, isAmount, name: nameOf(element) };
      }
      const box = element.getBoundingClientRect();
      const focused = drawn(element);
      element.blur();
      const left = drawn(element);
      element.focus({ focusVisible: true, preventScroll: true });
      return {
        name: nameOf(element),
        what: `${element.tagName} ${element.getAttribute("class") ?? ""}`,
        // The one field of the search dialog has its caret.
        isShown: focused.some((look, at) => look !== left[at]) || !!element.closest("dialog"),
        isInView: box.bottom > 0 && box.top < innerHeight && box.right > 0 && box.left < innerWidth,
        isAmount: element.hasAttribute("data-assigned"),
        arrows: element.hasAttribute("data-row")
          ? "ArrowDown"
          : element.matches(".month-column")
            ? "ArrowLeft"
            : undefined,
      };
    },

    /** What can be used with the pointer and was not reached. */
    missed() {
      const wasReached = (element) => this.stops.has(placeOf(element));
      const isMissed = (element) => {
        if (wasReached(element)) return false;
        // One of a set has the focus, and the arrows choose another.
        if (element.type === "radio") return false;
        const inLong = [...this.longLists].some((list) => list?.contains(element));
        if (inLong && element.tabIndex === -1) return false;
        // Space chooses the line that has the focus, and Enter opens a change with its Undo.
        const line = element.closest("li")?.querySelector("[data-row]");
        return !(element.tabIndex === -1 && line && line !== element && wasReached(line));
      };
      const usable = this.inPopover || usableIn(openPart() ?? document);
      const missed = usable.filter(isMissed).map(nameOf);
      return [...missed, ...this.passed];
    },

    /** The texts that are too faint, each once. */
    faint() {
      const found = new Set();
      const texts = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
      while (texts.nextNode()) {
        const element = texts.currentNode.parentElement;
        const text = texts.currentNode.data.trim();
        if (!text || !isSeen(element)) continue;
        const range = document.createRange();
        range.selectNodeContents(texts.currentNode);
        const box = range.getBoundingClientRect();
        found.add(faint(element, text, box, getComputedStyle(element)));
      }
      for (const field of document.querySelectorAll("input")) {
        const text = field.value || field.placeholder;
        if (!text || !isSeen(field) || field.matches("[type=radio], [type=checkbox]")) continue;
        const style = getComputedStyle(field, field.value ? undefined : "::placeholder");
        found.add(faint(field, text, field.getBoundingClientRect(), style));
      }
      found.delete(undefined);
      return [...found];
    },
  };
}

/** Goes through a list from its top, and back to the line where the focus came in. */
async function goDown(page, { arrows, name }, note, isAmongAmounts = false) {
  if (arrows === "ArrowDown") {
    await page.keyboard.press("Home");
    const top = await page.evaluate(() => window.walk.stop());
    if (!top.isSeen) note(top);
  }
  let moves = 0;
  for (; moves < LINES; moves += 1) {
    await page.keyboard.press(arrows);
    const next = await page.evaluate(() => window.walk.down());
    if (next.isSame) break;
    if (!next.isSeen) note(next);
    if (!isAmongAmounts) continue;
    await page.keyboard.press("Shift+Tab");
    const above = await page.evaluate(() => window.walk.stop());
    if (!above.isSeen) note(above);
    await page.evaluate((line) => window.walk.back(line), next.name);
  }
  if (moves === LINES) await page.evaluate(() => window.walk.isLong());
  // A drawer that follows is drawn a moment later, and its row brought into view then.
  await settle(page);
  await page.evaluate((line) => window.walk.back(line), name);
}

/** Goes through a screen with Tab, and through its lists with the arrows. */
async function goThrough(page, screen) {
  const wrong = (await page.evaluate(() => window.walk.faint())).map((one) => `faint ${one}`);
  await page.evaluate(() => window.walk.start());
  const look = () => page.evaluate(() => window.walk.stop());
  const note = ({ name, what, isShown, isInView }) => {
    if (!name) wrong.push(`no name: ${what}`);
    if (!isShown) wrong.push(`does not show the focus: ${name} (${what})`);
    if (!isInView) wrong.push(`has the focus out of view: ${name} (${what})`);
  };
  let stops = 0;
  let wasAmongAmounts = false;
  for (let tabs = 0; tabs < ENOUGH; tabs += 1) {
    await page.keyboard.press("Tab");
    const stop = await look();
    // A date has a stop for its day, its month and its year.
    if (stop?.isSame || (stop?.isSeen && stop.isAmount)) continue;
    if (!stop || stop.isSeen) break;
    stops += 1;
    note(stop);
    if (stop.arrows) await goDown(page, stop, note);
    // Tab goes from amount to amount. Esc goes to the line, and Shift Tab to the group above it.
    if (stop.isAmount && !wasAmongAmounts) {
      wasAmongAmounts = true;
      await page.keyboard.press("Escape");
      const line = await look();
      if (line.arrows) note(line);
      await goDown(page, { name: stop.name, arrows: "ArrowDown" }, note, true);
    }
  }
  assert(stops > 0 && stops < ENOUGH, `${screen}: ${stops} stops`);
  const missed = await page.evaluate(() => window.walk.missed());
  wrong.push(...missed.map((name) => `not reached: ${name}`));
  return wrong.map((one) => `${screen}: ${one}`);
}

/**
 * Every screen, how its address starts, and what is pressed to be there from where the one before it
 * left. `Type …` is
 * typed. `Tab to …` presses Tab, and the arrows in a list, until what has that name has the focus.
 */
export const SCREENS = [
  ["Home", "/", "g", "h"],
  ["Home, covering a category", "/?open=cover-", "Tab to Eating out", "Enter"],
  ["Home, funding a target", "/?open=fund-", "Tab to New laptop", "Enter"],
  ["Home, reconciling", "/?open=reconcile-", "Tab to Domains", "ArrowDown", "Enter"],
  ["Budget", "/budget", "g", "b"],
  ["Budget, with a category open", "/budget?open=", "Tab to Eating out", "Enter"],
  ["Budget, assigning", "/budget?open=", "a"],
  ["Budget, moving money", "/budget?open=", "m"],
  ["Budget in figures", "/budget", "Escape", "Escape", "Tab to Bars", "ArrowRight"],
  ["Spending", "/spending", "g", "s"],
  ["Spending, with a transaction open", "/spending?open=", "Tab to Marché central", "Enter"],
  [
    "Spending, with several chosen",
    "/spending",
    "Escape",
    "Tab to Supermarché",
    "Space",
    "Shift+ArrowDown",
  ],
  ["Add transaction", "/spending", "Escape", "n"],
  ["Search", "/spending", "Escape", "Control+k", "Type ca"],
  ["Goals", "/goals", "Escape", "g", "g"],
  ["A goal", "/goals?open=", "Tab to Vacation", "Enter"],
  ["New goal", "/goals?open=new", "Escape", "Tab to New goal", "Enter"],
  ["Reports", "/reports", "Escape", "g", "r"],
  ["Reports, a group", "/reports?group=", "Tab to Everyday", "Enter"],
  ["Income and spending", "/reports?show=income", "g", "r", "Tab to Income and spending", "Enter"],
  ["History", "/history", "g", "y"],
  ["A change", "/history?open=", "ArrowDown", "Enter"],
  ["An account", "/accounts/", "Escape", "Tab to Current account", "Enter"],
  ["Reconcile", "/accounts/", "Tab to Reconcile", "Enter"],
  ["A loan", "/accounts/", "Escape", "Tab to Car loan", "Enter"],
  ["A payment", "/accounts/", "Tab to Record a payment", "Enter"],
  ["Settings", "/settings", "Escape", "Tab to Settings", "Enter"],
  ["Connecting", "/settings?open=", "Tab to Connect to a main server", "Enter"],
  ["Add account", "/settings", "Escape", "Tab to Add account", "Enter"],
  ["Settings, accounts", "/settings/accounts", "Escape", "Tab to Accounts", "Enter"],
  // The first of the list, after Add account. The sidebar has links of the same names.
  ["An account in Settings", "/settings/accounts", "Tab to Connected apps", "Tab", "Tab", "Enter"],
  ["Settings, categories", "/settings/categories", "Escape", "Tab to Groups and cat", "Enter"],
  ["A category in Settings", "/settings/categories", "Tab to Fuel", "Enter"],
  ["A group in Settings", "/settings/categories", "Escape", "Tab to Everyday", "Enter"],
  ["A new group", "/settings/categories", "Escape", "Tab to New group", "Enter"],
  ["Settings, connected apps", "/settings/apps", "Escape", "Tab to Connected apps", "Enter"],
  ["A new app", "/settings/apps", "Tab to Connect an app", "Enter"],
];

export async function press(page, what) {
  const typed = what.match(/^Type (.+)$/)?.[1];
  if (typed) return page.keyboard.type(typed);
  const wanted = what.match(/^Tab to (.+)$/)?.[1];
  if (!wanted) return page.keyboard.press(what);
  await page.evaluate(() => window.walk.start());
  const names = [];
  // The name of a line starts with its day.
  const isIt = ({ name, arrows }) => (arrows ? name.includes(wanted) : name.startsWith(wanted));
  const look = () => page.evaluate(() => window.walk.stop());
  for (let tabs = 0; tabs < ENOUGH; tabs += 1) {
    await page.keyboard.press("Tab");
    const stop = await look();
    if (stop?.isSame) continue;
    if (!stop || stop.isSeen) break;
    if (isIt(stop)) return undefined;
    names.push(stop.name);
    if (stop.arrows !== "ArrowDown") continue;
    await page.keyboard.press("Home");
    for (let moves = 0; moves < LINES; moves += 1) {
      const next = await look();
      if (!next.isSeen && isIt(next)) return undefined;
      if (moves > 0 && next.isSame) break;
      await page.keyboard.press("ArrowDown");
    }
    await page.evaluate((name) => window.walk.back(name), stop.name);
  }
  throw new Error(`Tab never came to ${wanted}, but to ${names.join(", ")}`);
}

/** Waits until the page draws nothing new. */
export async function settle(page) {
  let before;
  for (let same = 0; same < 2; ) {
    await page.waitForTimeout(40);
    // A slow frame may take longer than that, and what it draws is in the page after it.
    const now = await page.evaluate(async () => {
      const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
      await frame();
      await frame();
      return document.body.innerHTML;
    });
    same = now === before ? same + 1 : 0;
    before = now;
  }
}

/** Runs `walk` with the app open on a data directory of its own, and closes it. */
async function onAnApp(prepare, walk) {
  const here = place({ KANZ_TODAY: TODAY });
  // Keys come here faster than from a person, and the page would still be on its way to an earlier
  // place when the next one is looked at.
  here.args.push("--disable-smooth-scrolling");
  try {
    prepare(here.data);
    const { app, page, complaints } = await here.open(() => document.querySelector("h1"));
    await getReady(page);
    assert.deepEqual(await walk(page), []);
    assert.deepEqual(complaints, []);
    await quit(app);
  } catch (error) {
    console.error(here.log());
    throw error;
  } finally {
    here.clean();
  }
}

/** Has the page answer what a walk asks of it. */
export async function getReady(page) {
  await page.evaluate(helpers);
  await settle(page);
}

/** Goes to screens of the sample budget, one after the other, and through each with the keys. */
export async function goThroughAll(page, screens, look = goThrough) {
  const wrong = [];
  for (const [name, address, ...keys] of screens) {
    for (const key of keys) {
      await press(page, key);
      await settle(page);
    }
    const at = page.url().replace("kanz://app/#", "");
    const isThere = at.startsWith(address) && at.includes("?") === address.includes("?");
    assert(isThere || address === "/accounts/", `${name} is at ${at}`);
    wrong.push(...(await look(page, name)));
  }
  return wrong;
}

/** Has the page hear of each scroll so many milliseconds late, as when its frames are slow. */
const scrollLate = (page, late) =>
  page.evaluate((ms) => {
    window.late = ms;
    if (window.isLate) return;
    window.isLate = true;
    const hold = (event) => {
      if (!event.isTrusted) return;
      event.stopImmediatePropagation();
      const { target } = event;
      setTimeout(() => target.dispatchEvent(new Event("scroll")), window.late);
    };
    addEventListener("scroll", hold, { capture: true });
  }, late);

/** Has the arrow that comes to one line of a long list go on to the next. */
const skipALine = (page, line) =>
  page.evaluate((skipped) => {
    addEventListener("keydown", (event) => {
      const at = document.activeElement?.closest("li")?.dataset.index;
      if (!event.isTrusted || event.key !== "ArrowDown" || at !== skipped) return;
      const again = new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true });
      document.activeElement.dispatchEvent(again);
    });
  }, String(line));

/** The walk itself: it reaches every line also when frames are slow, and finds one that is not. */
async function slowFrames(page) {
  const lists = SCREENS.filter(([name]) => /^(Spending|Spending, with a t.*|History)$/.test(name));
  const wrong = [];
  for (const late of [60, 250]) {
    await scrollLate(page, late);
    const found = await goThroughAll(page, lists);
    wrong.push(...found.map((one) => `${late} ms late: ${one}`));
    await page.keyboard.press("Escape");
  }
  await skipALine(page, 3);
  const found = await goThroughAll(page, lists.slice(0, 1));
  assert.match(found.join("\n"), /^Spending: not reached: line 4, before /m);
  return wrong;
}

export async function keyboard() {
  const seed = (data) => {
    const seeded = spawnSync(kanz, ["seed", "--data-dir", data]);
    assert.equal(seeded.status, 0, String(seeded.stderr));
  };
  await Promise.all([
    onAnApp(seed, (page) => goThroughAll(page, SCREENS)),
    onAnApp(seed, slowFrames),
    onAnApp(
      () => {},
      (page) => goThrough(page, "First run"),
    ),
  ]);
  console.log(`keyboard: ${SCREENS.length + 1} screens are used and read with the keys alone`);
}
