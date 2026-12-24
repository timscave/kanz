/*
 * Opens the app and looks at it from outside: exits with 0, or says what went wrong. dev.mjs runs it
 * on the source tree, package-smoke.sh on a package.
 *
 *   KANZ_APP            the executable of a package, instead of the source tree
 *   KANZ_APP_ARGS       arguments for it
 *   KANZ_SMOKE_DISPLAY  set to use the display there is; without it nothing is drawn on a screen
 *   --fake              the app has the stand-ins of fake/, and the shell is tested against them
 */
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { _electron } from "playwright-core";

const desktop = resolve(import.meta.dirname, "..");
const fake = process.argv.includes("--fake");
const packaged = process.env.KANZ_APP;
const executablePath = packaged ?? createRequire(import.meta.url)("electron");

const temporary = mkdtempSync(join(tmpdir(), "kanz-smoke-"));
const data = join(temporary, "data");
const profile = join(temporary, "profile");
const env = { ...process.env, KANZ_DATA_DIR: data };
const args = [
  ...(packaged ? [] : [desktop]),
  `--user-data-dir=${profile}`,
  ...(process.env.KANZ_SMOKE_DISPLAY ? [] : ["--ozone-platform=headless"]),
  ...(process.env.KANZ_APP_ARGS?.split(" ").filter(Boolean) ?? []),
];

const serverInfo = () => JSON.parse(readFileSync(join(data, "server.json"), "utf8"));

function alive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

async function until(what, check) {
  const deadline = Date.now() + 15_000;
  for (;;) {
    const value = await check();
    if (value) return value;
    assert(Date.now() < deadline, `gave up waiting for ${what}`);
    await sleep(25);
  }
}

/** The app, once its page has drawn something, and what the page complained about. */
async function open() {
  const started = performance.now();
  const app = await _electron.launch({ executablePath, args, env });
  const page = await app.firstWindow();
  const complaints = [];
  page.on("pageerror", (error) => complaints.push(String(error)));
  page.on("console", (message) => {
    if (message.type() === "error") complaints.push(message.text());
  });
  await page.waitForFunction(() => document.getElementById("root")?.childNodes.length > 0);
  return { app, page, complaints, took: Math.round(performance.now() - started) };
}

async function quit(app) {
  const closed = app.waitForEvent("close");
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].close());
  await closed;
}

const status = (page, path) =>
  page.evaluate((address) => fetch(address).then((response) => response.status), path);

/** Holds for the real server and page, and in a package. */
async function opens() {
  const { app, page, complaints, took } = await open();
  assert.equal(page.url().startsWith("kanz://app/"), true, `the window is on ${page.url()}`);
  assert.equal(
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].getTitle()),
    "Kanz",
  );
  assert.equal(await status(page, "/v1/snapshot"), 200);
  assert.deepEqual(complaints, []);

  const seen = await page.evaluate(() => ({
    node: [typeof require, typeof process],
    kept: JSON.stringify([
      { ...localStorage },
      document.cookie,
      document.documentElement.outerHTML,
    ]),
  }));
  assert.deepEqual(seen.node, ["undefined", "undefined"]);
  const { pid, token, url } = serverInfo();
  assert.equal(seen.kept.includes(token), false, "the page has the token");

  const outside = await page.evaluate(
    (address) =>
      fetch(`${address}/health`, { mode: "no-cors" }).then(
        () => "answered",
        () => "refused",
      ),
    url,
  );
  assert.equal(outside, "refused", "the page can reach another address");

  await quit(app);
  assert.equal(alive(pid), false, "the server is still running");
  assert(existsSync(join(profile, "window.json")), "the window's place was not kept");
  console.log(`smoke: opened, drew its page in ${took} ms and closed`);
}

/** The window, what the page may not do, and what comes through from the server. */
async function shell() {
  const { app, page } = await open();

  const window = await app.evaluate(({ BrowserWindow, screen }) => {
    const [only, ...more] = BrowserWindow.getAllWindows();
    const { width, height } = screen.getPrimaryDisplay().workArea;
    return {
      wanted: [Math.max(1100, Math.min(1280, width)), Math.max(640, Math.min(800, height))],
      more: more.length,
      minimum: only.getMinimumSize(),
      size: only.getSize(),
      menu: only.isMenuBarVisible(),
    };
  });
  const { wanted, ...found } = window;
  assert.deepEqual(found, { more: 0, minimum: [1100, 640], size: wanted, menu: false });

  // Events come one by one, not in a lump.
  await page.waitForFunction(() => window.arrivals.length >= 5);
  const spread = await page.evaluate(() => window.arrivals.at(-1) - window.arrivals[0]);
  assert(spread > 250, `five events came within ${spread} ms`);

  // A page that goes away closes its stream.
  await page.reload();
  await page.waitForFunction(() => window.arrivals?.length > 0);
  await until("the old stream to close", async () => {
    const { streams } = await page.evaluate(() => fetch("/v1/streams").then((r) => r.json()));
    return streams === 1;
  });

  await page.evaluate(() => {
    window.keys = [];
    window.addEventListener("keydown", (event) => window.keys.push(event.key));
  });
  await app.evaluate(({ BrowserWindow }) => {
    const { webContents } = BrowserWindow.getAllWindows()[0];
    for (const modifiers of [["control"], ["control", "shift"]]) {
      webContents.sendInputEvent({ type: "keyDown", keyCode: "Z", modifiers });
      webContents.sendInputEvent({ type: "keyUp", keyCode: "Z", modifiers });
    }
  });
  await page.waitForFunction(() => window.keys.length === 2);

  await page.evaluate(() => {
    window.open("https://example.com/");
    location.href = "https://example.com/";
  });
  await sleep(200);
  assert.equal(page.url(), "kanz://app/");
  assert.equal(
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows().length),
    1,
    "a window was opened",
  );

  // An export: a link to the server's answer, and a file the page made.
  const saved = join(temporary, "saved");
  await app.evaluate(({ session }, path) => {
    session.defaultSession.on("will-download", (_event, item) => {
      item.setSavePath(`${path}-${item.getFilename()}`);
    });
  }, saved);
  await page.evaluate(() => {
    const save = (href, name) =>
      Object.assign(document.createElement("a"), { href, download: name });
    save("/v1/export", "").click();
    save(URL.createObjectURL(new Blob(["made here"])), "made.txt").click();
  });
  const file = (name) => () =>
    existsSync(`${saved}-${name}`) && readFileSync(`${saved}-${name}`, "utf8");
  assert.equal(await until("the export", file("k.json")), '{"exported":true}');
  assert.equal(await until("the page's file", file("made.txt")), "made here");

  // A second launch ends at once and brings the first window back.
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].hide());
  const second = spawnSync(executablePath, args, { env, timeout: 15_000 });
  assert.equal(second.status, 0, `the second launch ended with ${second.status ?? second.signal}`);
  await until("the first window to show", () =>
    app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].isVisible()),
  );
  await quit(app);
  console.log("smoke: the page is confined, events stream, exports are saved, one instance runs");
}

/** The text of the page laid over the app's, or null, also while that page is only being drawn. */
const covering = (app) =>
  app.evaluate(({ BrowserWindow }) => {
    const [cover] = BrowserWindow.getAllWindows()[0].contentView.children;
    return cover
      ? cover.webContents.executeJavaScript("document.body.innerText").catch(() => null)
      : null;
  });

const tryAgain = (app) =>
  app.evaluate(({ BrowserWindow }) => {
    const [cover] = BrowserWindow.getAllWindows()[0].contentView.children;
    return cover.webContents.executeJavaScript("document.querySelector('a').click()", true);
  });

async function survives() {
  const { app, page } = await open();
  await page.evaluate(() => {
    window.typed = "kept";
  });
  const first = serverInfo().pid;
  process.kill(first, "SIGKILL");
  await until("the server to come back", async () => (await status(page, "/v1/snapshot")) === 200);
  assert.notEqual(serverInfo().pid, first);
  assert.equal(await covering(app), null);

  writeFileSync(join(data, "broken"), "");
  process.kill(serverInfo().pid, "SIGKILL");
  const said = await until("the page that says so", () => covering(app));
  assert.match(said, /broken on purpose/);
  assert.match(said, /Try again/);

  rmSync(join(data, "broken"));
  await tryAgain(app);
  await until("the page to be uncovered", async () => (await covering(app)) === null);
  assert.equal(await status(page, "/v1/snapshot"), 200);
  assert.equal(await page.evaluate(() => window.typed), "kept");

  // An app that is killed leaves its server. The next one uses it, and stops it.
  const { pid } = serverInfo();
  const gone = app.waitForEvent("close");
  app.process().kill("SIGKILL");
  await gone;
  assert.equal(alive(pid), true);
  const next = await open();
  assert.equal(serverInfo().pid, pid);
  await quit(next.app);
  assert.equal(alive(pid), false, "the server of the killed app is still running");
  console.log("smoke: a lost server comes back, and the window says when it does not");
}

/** A page that crashes is loaded again. When it crashes again, the window says so. */
async function crashes() {
  const { app } = await open();
  const crash = () =>
    app.evaluate(({ BrowserWindow }) => {
      const { webContents } = BrowserWindow.getAllWindows()[0];
      return new Promise((done) => {
        webContents.once("render-process-gone", () => done());
        webContents.forcefullyCrashRenderer();
      });
    });
  const back = () =>
    until("the page to come back", () =>
      app.evaluate(({ BrowserWindow }) => {
        const { webContents } = BrowserWindow.getAllWindows()[0];
        return !webContents.isCrashed() && !webContents.isLoading();
      }),
    );
  await crash();
  await back();
  assert.equal(await covering(app), null);
  await crash();
  assert.match(await until("the page that says so", () => covering(app)), /stopped working/);
  await tryAgain(app);
  await until("the page to be uncovered", async () => (await covering(app)) === null);
  await back();
  await quit(app);
  console.log("smoke: a page that crashes comes back");
}

async function shares() {
  const other = spawn(process.env.KANZ_BINARY, ["serve", "--data-dir", data], { stdio: "ignore" });
  await until("a server of its own", () => existsSync(join(data, "server.json")));
  const { app } = await open();
  assert.equal(serverInfo().pid, other.pid);
  await quit(app);
  assert.equal(alive(other.pid), true, "a server the app did not start was stopped");
  other.kill();
  console.log("smoke: a server that was there is used and left running");
}

try {
  await opens();
  if (fake) {
    await shell();
    await survives();
    await crashes();
    await shares();
  }
} catch (error) {
  console.error(error);
  const log = join(profile, "serve.log");
  if (existsSync(log)) console.error(`serve.log:\n${readFileSync(log, "utf8")}`);
  process.exitCode = 1;
} finally {
  try {
    process.kill(serverInfo().pid, "SIGKILL");
  } catch {
    // It stopped, as it should.
  }
  rmSync(temporary, { recursive: true, force: true });
}
// A window left open by a failure would keep this process.
process.exit();
