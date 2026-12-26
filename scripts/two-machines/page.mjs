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
const picture = (name) => page.screenshot({ path: join(pictures, `${name}.png`) });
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
  const band = page.getByText("The main server has not confirmed it yet");
  if (isQueued) await band.first().waitFor();
  else assert.equal(await band.count(), 0, "the band still says that it waits");
  await picture(`${name}-history-open`);
}

async function settings(text, name) {
  await go("/settings");
  await place().getByText(text).first().waitFor();
  await picture(`${name}-settings`);
}

const steps = {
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
    const form = page.getByRole("region", { name: "New transaction", exact: true });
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
  try {
    await steps[line]();
    console.log(`done ${line}`);
  } catch (error) {
    await picture(`wrong-${line}`).catch(() => {});
    console.log(
      `WRONG ${line}: ${String(error).replaceAll(token, "(the token)").replaceAll("\n", " ")}`,
    );
  }
}
await browser.close();
process.exit(0);
