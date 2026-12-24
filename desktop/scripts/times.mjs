/*
 * Holds the app to the time budgets of docs/plan.md, as a person feels them: from the launch to the
 * budget on the screen, from a key to what it draws, and from a key to what the server confirmed.
 * On an empty budget, and on five years and 30 000 transactions.
 */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { kanz, place, quit } from "./app.mjs";

/** The day of the large sample. */
const TODAY = "2026-12-15";
const START = 1500;
const WRITE = 100;
/** One frame. */
const KEY = 16;
const TIMES = 3;
const TITLE = "marché central";

/** A busy machine gets the loose bound. CI asks for the strict one. */
const isStrict = process.env.KANZ_REQUIRE_TIME_BUDGETS !== undefined;

function hold(what, took, budget) {
  const bound = isStrict ? budget : budget * 5;
  console.log(`times: ${what}: ${took.toFixed(1)} of ${budget} ms`);
  assert(took <= bound, `${what} took ${Math.round(took)} ms, more than ${bound}`);
}

const middle = (all) => all.toSorted((a, b) => a - b)[Math.floor(all.length / 2)];

/** Best of three: a busy machine slows one of them, not all. */
async function best(measure) {
  const all = [];
  for (let time = 0; time < TIMES; time += 1) all.push(await measure());
  return Math.min(...all);
}

const run = (here, ...command) => {
  const done = spawnSync(kanz, command, { env: here.env, encoding: "utf8" });
  assert.equal(done.status, 0, done.stderr);
};

/** Home, with its figures. */
const isHome = () => document.querySelector("main")?.textContent.includes("ready to assign");

const start = (here) =>
  best(async () => {
    const { app, took } = await here.open(isHome);
    await quit(app);
    return took;
  });

/** Runs in the page: notes when a key was pressed, and when the answer of a write is on the screen. */
function watch() {
  const send = window.fetch;
  window.writes = [];
  let pressed;
  window.addEventListener(
    "keydown",
    (event) => {
      pressed = event.timeStamp;
    },
    true,
  );
  window.fetch = async (...request) => {
    const answer = await send(...request);
    if (request[1]?.method !== "GET" && request[1]?.method !== undefined) {
      const from = pressed;
      const seen = () => window.writes.push(performance.now() - from);
      answer
        .clone()
        .text()
        .then(() => requestAnimationFrame(() => setTimeout(seen)));
    }
    return answer;
  };
}

/** A key that types: what it runs, and working out where everything goes. */
const letter = (page, text) =>
  page.evaluate(async (one) => {
    const from = performance.now();
    document.execCommand("insertText", false, one);
    await Promise.resolve();
    document.body.getBoundingClientRect();
    return performance.now() - from;
  }, text);

/** The middle one of the letters of a word, typed at the pace of a person. */
async function typing(page) {
  const all = [];
  for (const one of TITLE) {
    all.push(await letter(page, one));
    await page.waitForTimeout(40);
  }
  assert.equal(await page.evaluate(() => document.activeElement.value), TITLE);
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Delete");
  return middle(all);
}

export async function times() {
  const empty = place({ KANZ_TODAY: TODAY });
  const large = place({ KANZ_TODAY: TODAY });
  try {
    run(empty, "init");
    run(empty, "start-budget", "--currency", "MAD", "--account", '{"name":"Cash","balance":100}');
    run(large, "seed", "--large");
    hold("an empty budget, from the launch to Home", await start(empty), START);
    hold("five years, from the launch to Home", await start(large), START);

    const { app, page } = await large.open(isHome);
    await page.evaluate(watch);
    await page.keyboard.press("g");
    await page.keyboard.press("b");
    await page.getByRole("radio", { name: "Figures" }).check({ force: true });
    const amount = page.getByRole("textbox", { name: /^Assigned to/ }).first();
    let cents = 0;
    const write = await best(async () => {
      await page.evaluate(() => window.writes.splice(0));
      for (let count = 1; count <= 7; count += 1) {
        cents += 1;
        await amount.fill(`100.${String(cents).padStart(2, "0")}`);
        await page.keyboard.press("Enter");
        await page.waitForFunction((wanted) => window.writes.length === wanted, count);
      }
      return middle(await page.evaluate(() => window.writes));
    });
    hold("a write, from the key to its answer on the screen", write, WRITE);

    await page.keyboard.press("Control+k");
    await page.getByRole("combobox", { name: "Search" }).waitFor();
    hold("a letter in Ctrl K", await best(() => typing(page)), KEY);
    await page.keyboard.press("Escape");
    await page.getByRole("link", { name: "Spending" }).click();
    await page.getByRole("searchbox").focus();
    hold("a letter in the search of Spending", await best(() => typing(page)), KEY);
    await page.getByRole("button", { name: "Add transaction" }).click();
    await page.getByRole("combobox", { name: "Title" }).focus();
    hold("a letter of a title", await best(() => typing(page)), KEY);
    await quit(app);
  } catch (error) {
    console.error(large.log());
    throw error;
  } finally {
    empty.clean();
    large.clean();
  }
}
