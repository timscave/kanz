/*
 * What a person does in the page on a copy, for scripts/two-machines/cases/t18-page.sh. Each line on its
 * standard input is one step, and it answers each with `done` or `WRONG`. The browser stays open between them,
 * as a window does. A picture of each screen goes to the folder.
 *
 *   node scripts/two-machines/page.mjs <server.json> <folder for the pictures>
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";

const [address, pictures] = process.argv.slice(2);
const ui = resolve(import.meta.dirname, "../../ui/package.json");
const { chromium } = createRequire(ui)("playwright-core");
const { url, token } = JSON.parse(readFileSync(address, "utf8"));

const browser = await chromium.launch({
  executablePath: process.env.KANZ_CHROMIUM ?? "/usr/bin/chromium",
});
// The app adds the token to each request, so the page never has it. Here the browser does.
const context = await browser.newContext({
  viewport: { width: 1280, height: 800 },
  extraHTTPHeaders: { authorization: `Bearer ${token}` },
});
const page = await context.newPage();
page.setDefaultTimeout(15_000);

const go = (path) => page.goto(`${url}/#${path}`);
// A drawer that just opened is hardly there yet, so what moves is taken as it ends.
const picture = (name) =>
  page.screenshot({ path: join(pictures, `${name}.png`), animations: "disabled" });
const status = (text) => page.locator(".sync-status", { hasText: text }).waitFor();
const place = () => page.getByRole("region", { name: "Where the budget lives" });

/** What History says of the change, in its line. */
async function history(isQueued, name) {
  await go("/history");
  const line = page.getByRole("button", { name: /From the page/ }).first();
  await line.waitFor();
  const mark = page.getByRole("main").getByText("Queued", { exact: true });
  if (isQueued) await mark.first().waitFor();
  else await mark.first().waitFor({ state: "detached" });
  await picture(`${name}-history`);
  await line.click();
  // The drawer has the name of the change once it was read, and says by then whether it waits.
  const drawer = page.getByRole("region", { name: /From the page/ });
  await drawer.waitFor();
  const waits = drawer.getByText("The main server has not confirmed it yet");
  if (isQueued) await waits.waitFor();
  else assert.equal(await waits.count(), 0, "the drawer still says that it waits");
  await picture(`${name}-history-open`);
}

async function settings(text, name) {
  await go("/settings");
  await place().getByText(text).first().waitFor();
  await picture(`${name}-settings`);
}

/** What a screen reader is told of each conflict, by the list that was looked at last. */
let names = new Map();

/** Opens a conflict by its number, as its line in the list does, and gives its drawer. */
async function open(conflict) {
  await go(`/conflicts?open=${conflict}`);
  const name = names.get(`${conflict}`);
  assert(name, `conflict ${conflict} is not in the list that was looked at last`);
  const drawer = page.getByRole("region", { name, exact: true });
  await drawer.waitFor();
  return drawer;
}

const toSettle = (count) => (count > 0 ? `${count} to settle` : "Nothing to settle");
let left = 0;
/** Those that can be kept, by the list that was looked at last. */
let canBeKept = new Set();

const steps = {
  /** That the page has the list that a command gave, in the same words. */
  async conflicts(list, name) {
    const { conflicts } = JSON.parse(readFileSync(list, "utf8"));
    left = conflicts.length;
    canBeKept = new Set(
      conflicts.filter(({ choices }) => choices.includes("mine")).map((one) => `${one.conflict}`),
    );
    names = new Map(conflicts.map((one) => [`${one.conflict}`, `${one.message} ${one.next}`]));
    await go("/conflicts");
    await page.getByRole("main").getByText(toSettle(left)).first().waitFor();
    await page.getByRole("link", { name: `${left} conflict${left === 1 ? "" : "s"}` }).waitFor();
    await picture(`${name}-list`);
    for (const one of conflicts) {
      const drawer = await open(one.conflict);
      const says = [one.message, one.next, one.mine.did, one.mine.leaves, one.theirs_leaves];
      says.push(one.cannot_keep, ...one.theirs.map(({ did }) => did));
      says.push(...one.with.flatMap(({ did, then }) => [did, then]));
      for (const text of says.filter(Boolean)) {
        await drawer.getByText(text).first().waitFor();
      }
      for (const keep of ["mine", "theirs"]) {
        const button = drawer.getByRole("button", { name: `Keep ${keep}` });
        assert.equal(await button.count(), one.choices.includes(keep) ? 1 : 0, `Keep ${keep}`);
      }
    }
    await picture(`${name}-open`);
  },
  /** That History has a change of this name as undone. */
  async undone(name) {
    await go("/history");
    // The words of the line for a screen reader, and the mark that everybody else sees.
    const line = page.getByRole("button", { name: new RegExp(`^Added .*${name}.*, undone`) });
    await line.first().waitFor();
    await page.getByRole("main").getByText("Undone", { exact: true }).first().waitFor();
    await picture(`undone-${name}`);
  },
  async settle(conflict, keep) {
    const drawer = await open(conflict);
    // A click right after the drawer is drawn may have been meant for another one, so it takes none.
    await page.waitForTimeout(900);
    await drawer.getByRole("button", { name: `Keep ${keep}` }).click();
    left -= 1;
    await page.getByRole("main").getByText(toSettle(left)).first().waitFor();
    // The notice has the way back, and none to what cannot be kept.
    const notice = page.locator(".notice");
    await notice.waitFor();
    const back = keep === "mine" ? "Undo" : "Keep mine after all";
    if (canBeKept.has(conflict)) await notice.getByRole("button", { name: back }).waitFor();
    else assert.equal(await notice.getByRole("button", { name: back }).count(), 0, back);
    await picture(`settled-${conflict}-${keep}`);
  },
  async connected() {
    await go("/history");
    await status("Up to date");
    await settings("Up to date", "1-connected");
  },
  async offline() {
    await status("Offline");
    await settings("Offline", "2-offline");
  },
  async change() {
    await go("/");
    await page.getByRole("button", { name: "Add transaction" }).first().click();
    const form = page.getByRole("dialog", { name: "New transaction", exact: true });
    await form.getByRole("textbox", { name: "Amount", exact: true }).fill("12");
    await form.getByRole("combobox", { name: "Title" }).fill("From the page");
    for (const [field, value] of [
      ["Account", "Cash"],
      ["Category", "Groceries"],
    ]) {
      await form.getByRole("combobox", { name: field, exact: true }).selectText();
      await page.keyboard.type(value);
      await page.keyboard.press("Enter");
    }
    await form.getByRole("button", { name: "Add", exact: true }).first().click();
    await form.waitFor({ state: "detached" });
    // The same words as when it is saved, and Undo is there: the change has a number already.
    const notice = page.getByRole("status").filter({ hasText: "From the page" });
    await notice.waitFor();
    await notice.getByRole("button", { name: "Undo" }).waitFor();
    await picture("3-notice");
    await status("Offline, 1 change queued");
  },
  async "look-offline"() {
    // Home has it among the latest changes a moment after the notice.
    await go("/");
    await page.getByRole("main").getByText("From the page").first().waitFor();
    await picture("4-offline-home");
    await history(true, "4-offline");
    await settings("1 change queued", "4-offline");
  },
  async "look-back"() {
    // Nobody loads the page again: it hears of it.
    await status("Up to date");
    await settings("Up to date", "5-back");
    await history(false, "5-back");
  },
};

for await (const line of createInterface({ input: process.stdin })) {
  if (line === "end") break;
  const [name, ...given] = line.split(" ");
  try {
    await steps[name](...given);
    console.log(`done ${line}`);
  } catch (error) {
    await picture(`wrong-${name}`).catch(() => {});
    console.log(
      `WRONG ${line}: ${String(error).replaceAll(token, "(the token)").replaceAll("\n", " ")}`,
    );
  }
}
await browser.close();
process.exit(0);
