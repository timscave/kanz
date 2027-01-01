/*
 * A copy and its main server, two real ones, that changed the same things while they were apart. The
 * app of the copy settles one conflict each way with the keys alone, and an assistant settles the last
 * one. Each choice leaves the budget that was shown before it.
 */
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createServer } from "node:net";
import { join } from "node:path";
import { alive, kanz, place, quit, stop, until } from "./app.mjs";
import { assistant } from "./assistant.mjs";
import { getReady, goThroughAll, press } from "./keyboard.mjs";
import { atEachWidth } from "./widths.mjs";

/** The day of the sample budget. */
const TODAY = "2026-12-15";
/** Café du coin in Eating out. */
const CAFE = 502;

function run(env, ...args) {
  const done = spawnSync(kanz, args, { env, encoding: "utf8" });
  assert.equal(done.status, 0, `kanz ${args.join(" ")}: ${done.stderr}`);
}

const freePort = () =>
  new Promise((done) => {
    const server = createServer().listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => done(String(port)));
    });
  });

/** The main server on an address that a copy reaches. */
async function serve({ env, serverInfo }, port) {
  const on = ["serve", "--host", "127.0.0.1", "--allow-remote", "--port", port];
  const child = spawn(kanz, on, { env, stdio: ["ignore", "ignore", "inherit"] });
  await until("the main server", () => {
    try {
      return serverInfo().pid === child.pid;
    } catch {
      return false;
    }
  });
}

/** Does what `work` asks an assistant to do, and leaves no server of its own running. */
async function apart(here, work) {
  const session = await assistant(here.env);
  await work(session);
  await session.leave();
  await stop(here);
}

const edits = (groceries, cafe, fuel) => async (session) => {
  await session.call("assign", { category: "Fuel", amount: fuel });
  await session.call("edit_transaction", { transaction: CAFE, amount: cafe });
  await session.call("assign", { category: "Groceries", amount: groceries });
};

/** The figures of "Leaves 340.00 in Groceries and 1 250.00 ready to assign." by what they are of. */
function figuresIn(leaves) {
  const found = [
    ...leaves.matchAll(/([−\d][\d.\s]*\.\d\d) (?:in ([^.,]+?)(?=,| and |\.$)|(ready))/g),
  ];
  assert(found.length > 0, leaves);
  return found.map(([, figure, category]) => [category ?? "", figure]);
}

/** Whether the budget is as a side said that it would be. */
async function isAs(session, leaves) {
  const month = await session.call("get_month", {});
  const categories = month.groups.flatMap((group) => group.categories);
  for (const [name, figure] of figuresIn(leaves)) {
    const now = name
      ? categories.find((one) => one.name === name)?.available.text
      : month.ready_to_assign.amount.text;
    assert.equal(now, figure, `${name || "Ready to assign"}, after “${leaves}”`);
  }
}

/** The tag of what has the focus, and what a screen reader is told of it. */
const focused = (page) =>
  page.evaluate(() => {
    const { activeElement: is } = document;
    return { tag: is.tagName, name: is.getAttribute("aria-label") ?? "" };
  });

/** The screens that the sample budget has nothing for: they are walked as `keyboard.mjs` walks the others. */
const SCREENS = [
  ["Home, a conflict", "/?open=conflict-", "g", "h", "Tab to Changed what is ass", "Enter"],
  ["Conflicts", "/conflicts", "g", "c"],
  ["A conflict", "/conflicts?open=", "Tab to Changed what is assigned to Fuel", "Enter"],
];

/** The drawer of another conflict than before has the focus, and none of its buttons. */
const isOpen = (page, title) =>
  until(`“${title}” in the drawer`, async () => {
    const { tag, name } = await focused(page);
    return tag === "SECTION" && name.startsWith(title);
  });

/** Tab from the drawer, which has the focus, until the button has it: Keep mine, Keep theirs, Close. */
async function tabTo(page, name, tabs) {
  for (let at = 0; at < tabs; at += 1) await page.keyboard.press("Tab");
  const words = await page.evaluate(() => document.activeElement.textContent);
  assert.equal(words, name);
}

async function settleThem(app, page, session) {
  const sides = async (did) => {
    const { conflicts } = await session.call("list_conflicts");
    const one = conflicts.find(({ mine }) => mine.did.includes(did));
    assert(one?.mine.leaves && one.theirs_leaves, `${did}: ${JSON.stringify(conflicts)}`);
    // What is chosen is what the page has in front of the person.
    for (const leaves of [one.mine.leaves, one.theirs_leaves]) {
      await page.locator(".drawer").getByText(leaves, { exact: true }).waitFor();
    }
    return one;
  };
  const twice = "The same thing was changed twice.";
  await getReady(page);
  assert.deepEqual(await goThroughAll(page, SCREENS), []);
  await page.keyboard.press("Escape");
  assert.deepEqual(await goThroughAll(page, SCREENS, atEachWidth(app)), []);
  await page.keyboard.press("Escape");
  await press(page, "Tab to Changed what is assigned to Groceries");
  await page.keyboard.press("Enter");
  await isOpen(page, twice);
  const groceries = await sides("Groceries");
  await tabTo(page, "Keep mine", 1);
  await page.keyboard.press("Enter");

  await page.getByRole("main").getByText("2 to settle").waitFor();
  await isOpen(page, twice);
  await isAs(session, groceries.mine.leaves);
  const cafe = await sides("Café du coin");
  await tabTo(page, "Keep theirs", 2);
  await page.keyboard.press("Space");

  await page.getByRole("main").getByText("1 to settle").waitFor();
  await isOpen(page, twice);
  await isAs(session, cafe.theirs_leaves);

  const fuel = await sides("Fuel");
  await tabTo(page, "Keep mine", 1);
  await session.call("settle_conflict", { conflict: fuel.conflict, keep: "theirs" });
  await isOpen(page, "This conflict was settled elsewhere.");
  await page.getByText("Nothing to settle").waitFor();
  await isAs(session, fuel.theirs_leaves);
  await page.keyboard.press("Escape");
  await until("the title to have the focus", async () => (await focused(page)).tag === "H1");
}

export async function conflicts() {
  const main = place({ KANZ_TODAY: TODAY });
  const copy = place({ KANZ_TODAY: TODAY });
  try {
    const port = await freePort();
    const file = join(main.temporary, "laptop.kanz");
    run(main.env, "seed");
    await serve(main, port);
    run(main.env, "devices", "add", "Laptop", "--to", file);
    run(copy.env, "connect", file);
    await stop(main);

    // Both change the same, and neither hears of the other.
    await apart(main, edits(3450, 74, 600));
    const { app, page, complaints } = await copy.open(() => document.querySelector("h1"));
    page.setDefaultTimeout(15_000);
    const session = await assistant(copy.env);
    try {
      await edits(3100, 84, 500)(session);
      assert.equal((await session.call("get_sync")).queued, 3);
      await serve(main, port);
      await session.call("sync_now");
      await page.getByRole("link", { name: "3 conflicts" }).waitFor();
      await settleThem(app, page, session);
    } catch (error) {
      console.error(await page.locator("body").ariaSnapshot());
      throw error;
    }
    const here = await session.call("get_month");
    await session.leave();
    const asked = await assistant(main.env);
    assert.deepEqual(await asked.call("get_month"), here, "the main server has the same budget");
    await asked.leave();
    assert.deepEqual(complaints, []);
    await quit(app);
    assert(alive(main.serverInfo().pid));
    console.log("conflicts: settled with the keys alone, and by an assistant");
  } catch (error) {
    console.error(copy.log());
    throw error;
  } finally {
    copy.clean();
    main.clean();
  }
}
