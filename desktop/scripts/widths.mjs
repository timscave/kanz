/*
 * Every screen in a window that is made narrower and wider again: nothing is cut off, nothing scrolls
 * sideways, and all that can be used can be brought into view. Then the narrowest window with the keys
 * alone, where the accounts are behind a button of the sidebar.
 */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { kanz, place, quit } from "./app.mjs";
import { fit } from "./fit.mjs";
import { getReady, goThroughAll, press, SCREENS, settle } from "./keyboard.mjs";

/** The day of the sample budget. */
const TODAY = "2026-12-15";
/** A day on which the changes of the sample are of an earlier year, so that their days have it. */
const NEXT_YEAR = "2027-01-15";
/** Down, and back up. The last one is where the next screen is looked for. */
const WIDTHS = [1100, 960, 800, 640, 800, 1280];
const NARROWEST = 640;

/** The page has the width that the window was given. */
export async function resize(app, page, width) {
  await app.evaluate(
    ({ BrowserWindow }, wide) => BrowserWindow.getAllWindows()[0].setContentSize(wide, 800),
    width,
  );
  await page.waitForFunction((wide) => window.innerWidth === wide, width);
  await settle(page);
}

/** What does not fit on the screen there is, at each width. It leaves the window at 1280 px. */
export const atEachWidth = (app) => async (page, screen) => {
  const wrong = [];
  for (const width of [1280, ...WIDTHS]) {
    await resize(app, page, width);
    wrong.push(...(await page.evaluate(fit)).map((one) => `${screen} at ${width}: ${one}`));
  }
  // Off what was pressed last: in a field, the keys that go to another screen are letters.
  await page.evaluate(() => window.walk.start());
  return wrong;
};

/** Forms that the walk with the keys does not open. */
const FORMS = [
  ["A split", "/settings/apps", "Escape", "n", "Tab to Split over categories", "Enter"],
  [
    "The terms of a loan",
    "/accounts/",
    "Escape",
    "Tab to Car loan",
    "Enter",
    "Tab to Change: Payment",
    "Enter",
  ],
];

/** From the first account, which has the focus once the sidebar is open. */
const account = (at) => ["Tab to Accounts", "Enter", ...Array(at).fill("Tab"), "Enter"];
/** What is pressed at 640 px where it is not the same. */
const NARROW = {
  "An account": ["Escape", ...account(1)],
  "A loan": ["Escape", ...account(3)],
  "Add account": ["Escape", ...account(6)],
  "Settings, accounts": ["Escape", "Tab to Groups and categories", "Tab", "Enter"],
};

const sidebar = (page) =>
  page.evaluate(() => {
    const open = document.querySelector(".sidebar.open");
    return { isOpen: !!open, focus: document.activeElement.textContent.trim() };
  });

/** The sidebar opens over the page, fits, and closes again with the focus back on its button. */
async function openSidebar(page) {
  await press(page, "Tab to Accounts");
  await page.keyboard.press("Enter");
  assert.match((await sidebar(page)).focus, /^Cash/);
  const wrong = await page.evaluate(fit);
  await page.keyboard.press("Escape");
  assert.deepEqual(await sidebar(page), { isOpen: false, focus: "Accounts" });
  return wrong;
}

/** Runs `use` with the sample budget in an app of its own, and closes it. */
async function onTheSample(use, today = TODAY) {
  const here = place({ KANZ_TODAY: today });
  here.args.push("--disable-smooth-scrolling");
  try {
    const seeded = spawnSync(kanz, ["seed", "--data-dir", here.data]);
    assert.equal(seeded.status, 0, String(seeded.stderr));
    const { app, page, complaints } = await here.open(() => document.querySelector("h1"));
    await getReady(page);
    await use(app, page);
    assert.deepEqual(complaints, []);
    await quit(app);
  } catch (error) {
    console.error(here.log());
    throw error;
  } finally {
    here.clean();
  }
}

/** History in January, without a change open and with one. */
async function earlierYear(app, page) {
  const screens = SCREENS.filter(([name]) => /^(History|A change)$/.test(name));
  assert.equal(screens.length, 2);
  const look = async (page, screen) => {
    const days = await page.locator(".change-day").allTextContents();
    assert(
      days.some((day) => / 2026$/.test(day)),
      `no day has its year: ${days}`,
    );
    return atEachWidth(app)(page, `${screen}, of an earlier year`);
  };
  assert.deepEqual(await goThroughAll(page, screens, look), []);
}

export async function widths() {
  await Promise.all([
    onTheSample(async (app, page) => {
      const screens = [...SCREENS, ...FORMS];
      assert.deepEqual(await goThroughAll(page, screens, atEachWidth(app)), []);
    }),
    onTheSample(async (app, page) => {
      await resize(app, page, NARROWEST);
      assert.deepEqual(await openSidebar(page), []);
      const screens = SCREENS.map(([name, address, ...keys]) => [
        name,
        address,
        ...(NARROW[name] ?? keys),
      ]);
      assert.deepEqual(await goThroughAll(page, screens), []);
    }),
    onTheSample(earlierYear, NEXT_YEAR),
  ]);
  console.log(`widths: ${SCREENS.length + FORMS.length} screens fit from 1280 px to ${NARROWEST}`);
}
