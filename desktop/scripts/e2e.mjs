/*
 * Uses the app as a person does, with the real server and page: exits with 0, or says what went
 * wrong. dev.mjs runs it on the source tree, package-smoke.sh on a package. The variables are in
 * app.mjs. Without arguments it does all of its parts:
 *
 *   keyboard   every screen with the keys alone
 *   month      a month of budgeting, in the app and through MCP
 *   conflicts  two servers that changed the same, and what a person and an assistant choose
 *   widths     every screen in a window that is made narrower and wider again
 *   address    the address after an arrow was held, with the limits that Chromium has for a person
 *   times      the time budgets
 */
import { address } from "./address.mjs";
import { conflicts } from "./conflicts.mjs";
import { keyboard } from "./keyboard.mjs";
import { month } from "./month.mjs";
import { times } from "./times.mjs";
import { widths } from "./widths.mjs";

const PARTS = { keyboard, month, conflicts, widths, address, times };
const asked = process.argv.slice(2);
const parts = asked.length > 0 ? asked : Object.keys(PARTS);

try {
  // What is measured has the machine for itself.
  await Promise.all(parts.filter((part) => part !== "times").map((part) => PARTS[part]()));
  if (parts.includes("times")) await times();
} catch (error) {
  console.error(error);
  process.exitCode = 1;
}
// A window left open by a failure would keep this process.
process.exit();
