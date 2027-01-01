/*
 * Holds an arrow in every list that has a drawer that follows, in a Chromium that drops changes of the
 * address when there are too many, as the one of a person does. The address is the one of the last line
 * once the arrows rest, and Esc, Back and loading the page again find it right.
 */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { kanz, place, quit, until } from "./app.mjs";
import { settle } from "./keyboard.mjs";

/** The day of the sample budget. */
const TODAY = "2026-12-15";
/** How long the page waits after the last arrow before it writes the address: `ui/src/frame/addressAtRest.ts`. */
const REST = 150;
/** Every list whose drawer follows but Conflicts, as the sample has none, and how often Down is pressed. */
const LISTS = [
  ["/history", 300],
  ["/spending?month=all", 20],
  ["/budget", 20],
  ["/goals", 3],
  ["/accounts/1?month=all", 20],
];

const addressOf = (page) => page.evaluate(() => window.location.hash.slice(1));
const hasDrawer = (page) => page.evaluate(() => document.querySelector(".drawer") !== null);
/** What is open, as the drawer has it. */
const openThing = (page) => page.evaluate(() => document.querySelector(".drawer")?.textContent);
/** The place of the line that is open in its list. */
const openLine = (page) =>
  page.evaluate(() => {
    const row = document.querySelector("main [data-row][aria-current=true]");
    return Number(row?.closest("li")?.getAttribute("aria-posinset"));
  });

/** A long list has more lines once its end is seen. Has it load as many as the walk goes past. */
async function load(page, presses) {
  const count = () =>
    page.evaluate(() => Number(document.querySelector("main li")?.getAttribute("aria-setsize")));
  await page.keyboard.press("ArrowDown");
  await until(`${presses} lines`, async () => {
    await page.keyboard.press("End");
    return (await count()) > presses + 1;
  });
  await page.keyboard.press("Home");
  await settle(page);
}

/** Opens the line of the tab order, and presses an arrow without waiting for the page. */
async function walk(page, arrow, presses) {
  // From outside of the list, Down goes to that line.
  await page.evaluate(() => document.activeElement.blur());
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await settle(page);
  // Enter took the focus to the drawer. Down brings it back to the list, on the line that is open.
  await page.keyboard.press("ArrowDown");
  await page.evaluate(() => {
    window.changes = 0;
    window.navigation.oncurrententrychange = () => {
      window.changes += 1;
    };
  });
  const from = performance.now();
  await Promise.all(Array.from({ length: presses }, () => page.keyboard.press(arrow)));
  const took = Math.round(performance.now() - from);
  const changes = await page.evaluate(() => window.changes);
  // On a slow computer so many presses take longer than Chromium counts, and it drops nothing. The page
  // may not change the address at each of them all the same.
  const most = Math.ceil(took / REST) + 1;
  const said = `${presses} arrows in ${took} ms changed the address ${changes} times`;
  assert(changes <= most, `${said}, more than ${most}`);
  console.log(`address: ${said}`);
}

const goTo = async (page, address) => {
  await page.evaluate((at) => {
    window.location.hash = at;
  }, address);
  await settle(page);
};

async function goThrough(page, list, presses) {
  await goTo(page, list);
  assert.equal(await hasDrawer(page), false, `${list} has a drawer before a line is opened`);
  if (presses > 100) await load(page, presses);

  await walk(page, "ArrowDown", presses);
  await page.waitForTimeout(3 * REST);
  // The drawer looks some of it up.
  await settle(page);
  const open = await openThing(page);
  const address = await addressOf(page);
  if (list === "/history") assert.equal(await openLine(page), presses + 1);
  assert.match(address, /[?&]open=\d+/);

  await page.goBack();
  await settle(page);
  assert.equal(await addressOf(page), list, "Back after a walk");
  assert.equal(await hasDrawer(page), false, `${list}: Back left the drawer open`);

  // From the last line up again, and Esc while the address still waits.
  await walk(page, "ArrowUp", presses);
  await page.keyboard.press("Escape");
  await settle(page);
  assert.equal(await addressOf(page), list, "Esc right after a walk");
  assert.equal(await hasDrawer(page), false, `${list}: Esc left the drawer open`);
  const onRow = await page.evaluate(() => document.activeElement?.hasAttribute("data-row"));
  assert(onRow, `${list}: after Esc the focus is not in the list`);

  // What a person finds who loads the page again with the address of the first walk.
  await goTo(page, address);
  await page.reload();
  await until(
    `what was open in ${list} at ${address}: ${open}`,
    async () => (await openThing(page)) === open,
  );
}

/** Without the limit this walk proves nothing. */
async function hasLimit(page) {
  const last = await page.evaluate(() => {
    for (let time = 1; time <= 1000; time += 1) {
      window.history.replaceState(window.history.state, "", `#/history?text=${time}`);
    }
    return window.location.hash;
  });
  return last !== "#/history?text=1000";
}

export async function address() {
  const here = place({ KANZ_TODAY: TODAY });
  here.args.unshift("-r", join(import.meta.dirname, "limits.cjs"));
  try {
    const seeded = spawnSync(kanz, ["seed", "--data-dir", here.data]);
    assert.equal(seeded.status, 0, String(seeded.stderr));
    const { app, page, complaints } = await here.open(() => document.querySelector("h1"));
    for (const [list, presses] of LISTS) await goThrough(page, list, presses);
    assert(await hasLimit(page), "Chromium has no limit on changes of the address here");
    assert.deepEqual(complaints, []);
    await quit(app);
  } catch (error) {
    console.error(here.log());
    throw error;
  } finally {
    here.clean();
  }
  console.log(`address: right after a held arrow in ${LISTS.length} lists`);
}
