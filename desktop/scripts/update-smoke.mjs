/*
 * What update-smoke.sh runs in its container, once for each way to have the app:
 *
 *   appimage   the AppImage replaces itself and starts again, and brings the command `kanz` with it
 *   unpacked   the same on a computer without FUSE, started with --appimage-extract-and-run
 *   deb        the window for the password is dismissed, then the password is given
 *
 * The app is started as a person starts it, and driven over Chromium's debugging port, which it keeps
 * when it starts again. What Playwright's launcher puts in would be gone by then.
 */
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  chmodSync,
  closeSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  readdirSync,
  readFileSync,
  readlinkSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { chromium } from "playwright-core";
import { fakeFeed } from "../test/fake-feed.ts";
import { alive } from "./app.mjs";

const desktop = resolve(import.meta.dirname, "..");
const OLD = JSON.parse(readFileSync(join(desktop, "package.json"), "utf8")).version;
const NEW = "99.0.0";
const PORT = 9223;
/** The first check is 10 s after the window shows. */
const PAST_FIRST_CHECK = 14_000;
const DEB_APP = "/opt/Kanz/kanz-desktop";

// A home of its own, in which everything is where it is by default.
const home = mkdtempSync(join(tmpdir(), "kanz-update-smoke-"));
const data = join(home, ".local/share/kanz");
const profile = join(home, ".config/Kanz");
const appLog = join(home, "app.log");
const env = { ...process.env, HOME: home };
for (const name of ["XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME"]) delete env[name];

const step = (message) => console.log(`  ${message}`);
const quietly = (read, otherwise) => {
  try {
    return read();
  } catch {
    return otherwise;
  }
};

async function until(what, check, timeout = 60_000) {
  const deadline = Date.now() + timeout;
  for (;;) {
    const value = await check();
    if (value) return value;
    assert(Date.now() < deadline, `gave up waiting for ${what}`);
    await sleep(100);
  }
}

const processes = () =>
  readdirSync("/proc")
    .filter((name) => /^\d+$/.test(name))
    .map(Number);
const exe = (pid) => readlinkSync(`/proc/${pid}/exe`);

/** The app itself, without Electron's helpers and the AppImage's runtime. */
const apps = () =>
  processes().filter((pid) =>
    quietly(() => {
      const args = readFileSync(`/proc/${pid}/cmdline`, "utf8").split(/[\0 ]/);
      return (
        args.includes(`--remote-debugging-port=${PORT}`) &&
        !args.some((arg) => arg.startsWith("--type=")) &&
        /\/kanz-desktop( \(deleted\))?$/.test(exe(pid))
      );
    }, false),
  );

const serverInfo = () =>
  quietly(() => JSON.parse(readFileSync(join(data, "server.json"), "utf8")), null);

/** Starts the app as a person does. */
function start(program, more, first = []) {
  // A file and no pipe: the new app has it too.
  const log = openSync(appLog, "a");
  spawn(program, [...first, "--no-sandbox", `--remote-debugging-port=${PORT}`], {
    env: { ...env, ...more },
    stdio: ["ignore", log, log],
    detached: true,
  }).unref();
  closeSync(log);
}

/** The page of the app that runs, once it has drawn something. */
async function attach() {
  const found = await until("the window", async () => {
    const browser = await chromium
      .connectOverCDP(`http://127.0.0.1:${PORT}`, { timeout: 5000 })
      .catch(() => null);
    const page = browser
      ?.contexts()
      .flatMap((context) => context.pages())
      .find((each) => each.url().startsWith("kanz://app"));
    if (page) return { browser, page };
    await browser?.close();
    return null;
  });
  // First run has no sidebar.
  await found.page.waitForFunction(() => document.getElementById("root")?.childNodes.length > 0);
  return found;
}

const get = (page, path) =>
  page.evaluate((address) => fetch(address).then((response) => response.json()), path);
const updates = (page) => get(page, "/shell/updates");

async function quit() {
  const server = serverInfo();
  for (const pid of apps()) process.kill(pid, "SIGTERM");
  await until("the app to quit", () => apps().length === 0);
  if (server) await until("its server to stop", () => !alive(server.pid));
}

/** With updates off nothing is asked, however long the app is open. */
async function off(program, feed) {
  start(program, { KANZ_UPDATE_FEED: feed.url, KANZ_UPDATES: "off" });
  const { browser, page } = await attach();
  await sleep(PAST_FIRST_CHECK);
  assert.deepEqual((await updates(page)).state, { kind: "disabled" });
  assert.deepEqual(feed.requests, [], "updates are off, and something was asked");
  await browser.close();
  await quit();
  step("nothing is asked with updates off");
}

/** The old version, from its start until it says that the update is ready. A person clicks once. */
async function ready(program, feed, first = []) {
  start(program, { KANZ_UPDATE_FEED: feed.url }, first);
  const { browser, page } = await attach();
  assert.equal((await updates(page)).version, OLD);
  const change = { name: `Written with ${OLD}`, kind: "current", balance: 1000 };
  const started = await page.evaluate(
    (account) =>
      fetch("/v1/start", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ currency: "MAD", account }),
      }).then((response) => response.status),
    change,
  );
  assert.equal(started, 200, "the budget was not started");
  const download = page.getByRole("button", { name: `Download Kanz ${NEW}` });
  await download.waitFor({ timeout: 60_000 });
  const packages = () => feed.requests.filter((path) => /\.(AppImage|deb)$/.test(path));
  assert.deepEqual(packages(), [], "it was downloaded before anybody asked");
  await download.click();
  const restart = page.getByRole("button", { name: `Restart to update to Kanz ${NEW}` });
  await restart.waitFor({ timeout: 60_000 });
  assert.equal(packages().length, 1);
  step(`${OLD} found ${NEW}, and one click downloaded it`);
  const setup = await get(page, "/v1/setup");
  assert.match(JSON.stringify(setup), /Written with/);
  return { browser, page, restart, setup, server: serverInfo(), app: apps()[0] };
}

/** The app that comes back: the new version, a new server, and the budget as it was. */
async function back(before, feed) {
  await until("the old app to quit", () => !alive(before.app), 120_000);
  await until("the app to start again", () => apps().some((pid) => pid !== before.app));
  const { browser, page } = await attach();
  assert.equal((await updates(page)).version, NEW);
  // Without this it could not mount the next AppImage, nor ask for a password (relaunch.ts).
  const [app] = apps();
  assert.match(readFileSync(`/proc/${app}/status`, "utf8"), /^NoNewPrivs:\s+0$/m);
  assert.equal(alive(before.server.pid), false, "the old server still runs");
  assert.deepEqual(await get(page, "/v1/setup"), before.setup, "the budget is another one");
  const asked = feed.requests.length;
  await until("the new version to look for updates", async () => {
    const { state } = await updates(page);
    return state.kind === "idle" && state.checkedAt !== null;
  });
  assert(feed.requests.length > asked);
  await browser.close();
  step(`a second click restarted into ${NEW}, with the budget as it was`);
  return serverInfo();
}

const sha512 = (file) => createHash("sha512").update(readFileSync(file)).digest("base64");

/** The AppImage in a folder of the person's, and the command they took out of it. */
function installAppImage(published) {
  const built = join(desktop, "out", `Kanz-${OLD}-x86_64.AppImage`);
  const folder = join(home, "Apps");
  mkdirSync(folder);
  const old = join(folder, basename(built));
  copyFileSync(built, old);
  chmodSync(old, 0o755);
  const command = join(home, ".local/bin/kanz");
  mkdirSync(join(home, ".local/bin"), { recursive: true });
  copyFileSync(join(desktop, "out/linux-unpacked/resources/bin/kanz"), command);
  return { old, next: join(folder, basename(published.appImage)), command };
}

function isReplaced({ old, next }, published) {
  assert.equal(existsSync(old), false, "the old AppImage is still there");
  assert.equal(sha512(next), sha512(published.appImage), "it is not the file that was served");
  assert.equal(statSync(next).mode & 0o111, 0o111);
  step(`${basename(old)} is ${basename(next)} now`);
}

async function appimage(feed, published) {
  const files = installAppImage(published);
  await off(files.old, feed);
  const before = await ready(files.old, feed);
  assert.match(exe(before.server.pid), /^\/tmp\/\.mount_/, "the AppImage is not mounted");
  const { ino } = statSync(files.command);
  await before.restart.click();
  await back(before, feed);
  isReplaced(files, published);
  // The two builds have the same `kanz`, so that it was replaced shows only in its number.
  await until("the command to be brought", () => statSync(files.command).ino !== ino);
  const says = spawnSync(files.command, ["--version"], { env, encoding: "utf8" });
  assert.match(says.stdout, /^kanz \d/);
  step("the command came with it");
  await quit();
}

async function unpacked(feed, published) {
  const files = installAppImage(published);
  const plain = spawnSync(files.old, ["--no-sandbox"], { env, encoding: "utf8", timeout: 60_000 });
  assert.notEqual(plain.status, 0, "this computer can mount an AppImage");
  const before = await ready(files.old, feed, ["--appimage-extract-and-run"]);
  await before.restart.click();
  const server = await back(before, feed);
  isReplaced(files, published);
  assert.match(exe(server.pid), /^\/tmp\/appimage_extracted_/, "it did not come back unpacked");
  await quit();
}

const installed = () =>
  // biome-ignore lint/suspicious/noTemplateCurlyInString: it is dpkg-query's own
  spawnSync("dpkg-query", ["-W", "-f=${Version}", "kanz-desktop"], { encoding: "utf8" }).stdout;
const passwords = () =>
  quietly(() => readFileSync(join(home, "pkexec.log"), "utf8").trim().split("\n"), []);
const answer = (mode) => writeFileSync(join(home, "pkexec-mode"), mode);

async function deb(feed) {
  assert.equal(installed(), OLD);
  await off(DEB_APP, feed);
  answer("cancel");
  const before = await ready(DEB_APP, feed);
  await before.restart.click();
  const over = before.page.getByRole("region", { name: `What is new in ${NEW}` });
  await over.getByText("Update cancelled").waitFor();
  assert.equal(passwords().length, 1);
  assert.deepEqual(apps(), [before.app], "the app did not stay open");
  assert.equal(installed(), OLD);
  step("without the password nothing changed");
  answer("grant");
  await before.restart.click();
  const server = await back(before, feed);
  assert.equal(passwords().length, 2);
  for (const asked of passwords()) {
    assert.match(asked, /^--disable-internal-agent \/usr\/bin\/apt-get install -y \S+\.deb$/);
  }
  assert.equal(installed(), NEW);
  assert.equal(exe(server.pid), "/opt/Kanz/resources/bin/kanz");
  await quit();
}

/** What there is to see when something went wrong. */
function report(feed) {
  console.error(`\nasked:\n${feed.requests.join("\n")}`);
  for (const file of [
    join(profile, "updates.log"),
    join(profile, "serve.log"),
    join(home, "pkexec.log"),
    appLog,
  ]) {
    const text = quietly(() => readFileSync(file, "utf8").slice(-4000), null);
    if (text !== null) console.error(`\n--- ${file}\n${text}`);
  }
}

const ways = { appimage, unpacked, deb };
const way = ways[process.argv[2]];
assert(way, `usage: update-smoke.mjs ${Object.keys(ways).join("|")}`);
console.log(`== ${process.argv[2]}: ${OLD} to ${NEW}`);
const feed = await fakeFeed(join(home, "feed"));
let status = 0;
try {
  await way(feed, feed.publish(`v${NEW}`, { from: join(desktop, "out", NEW) }));
} catch (error) {
  status = 1;
  console.error(error);
  report(feed);
} finally {
  // Nothing stays for the next one.
  for (const pid of apps()) quietly(() => process.kill(pid, "SIGKILL"));
  const left = serverInfo();
  if (left) quietly(() => process.kill(left.pid, "SIGTERM"));
  await feed.close();
}
process.exit(status);
