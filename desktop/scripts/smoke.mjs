/*
 * Opens the app and looks at it from outside: exits with 0, or says what went wrong. dev.mjs runs it
 * on the source tree, package-smoke.sh on a package. The variables are in app.mjs.
 *
 *   --fake   the app has the stand-ins of fake/, and the shell is tested against them
 */
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { alive, executablePath, place, quit, until } from "./app.mjs";

const fake = process.argv.includes("--fake");
const here = place();
const { temporary, data, profile, env, args, serverInfo, open } = here;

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
      wanted: [Math.max(640, Math.min(1280, width)), Math.max(480, Math.min(800, height))],
      more: more.length,
      minimum: only.getMinimumSize(),
      size: only.getSize(),
      menu: only.isMenuBarVisible(),
    };
  });
  const { wanted, ...found } = window;
  assert.deepEqual(found, { more: 0, minimum: [0, 0], size: wanted, menu: false });

  // A tiling window manager makes it as narrow as it wants, and the page follows.
  for (const wide of [930, 560, 1280]) {
    await app.evaluate(
      ({ BrowserWindow }, width) => BrowserWindow.getAllWindows()[0].setContentSize(width, 700),
      wide,
    );
    await page.waitForFunction((width) => window.innerWidth === width, wide);
  }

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

  // The dialog for a file, with an answer in the place of a person.
  await app.evaluate(({ dialog }) => {
    dialog.showOpenDialog = async (_window, { properties }) => ({
      canceled: false,
      filePaths: [`/media/usb/${properties.join()}.kanz`],
    });
  });
  const chosen = await page.evaluate(() =>
    fetch("/shell/choose-file", { method: "POST" }).then((response) => response.json()),
  );
  assert.deepEqual(chosen, { file: "/media/usb/openFile.kanz" });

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

/** A server left from another version: an older one gives way, and a newer one is left alone. */
async function versions() {
  const own = JSON.parse(
    readFileSync(join(import.meta.dirname, "../package.json"), "utf8"),
  ).version;
  const serve = async (version) => {
    await until("the last server to go", () => !existsSync(join(data, "kanz.lock")));
    const other = spawn(process.env.KANZ_BINARY, ["serve", "--data-dir", data], {
      stdio: "ignore",
      env: { ...process.env, KANZ_FAKE_VERSION: version },
    });
    await until(`a server of ${version}`, () => {
      return existsSync(join(data, "server.json")) && serverInfo().pid === other.pid;
    });
    return other;
  };

  const old = await serve("0.0.9");
  const updated = await open();
  assert.equal(await status(updated.page, "/v1/snapshot"), 200);
  assert.equal(serverInfo().version, own);
  assert.equal(alive(old.pid), false, "the older server still runs");
  await quit(updated.app);

  const newer = await serve("99.10.0");
  // The page draws nothing without a server: what is laid over it is looked at instead.
  const { app } = await open(() => true);
  const said = await until("the page that says so", () => covering(app));
  assert.match(said, /Kanz 99\.10\.0 has your budget/);
  assert.match(said, /install the newest Kanz/);
  await quit(app);
  assert.equal(alive(newer.pid), true, "the newer server was stopped");
  newer.kill();
  console.log("smoke: an older server is replaced, and a newer one is left alone");
}

try {
  await opens();
  if (fake) {
    await shell();
    await survives();
    await crashes();
    await shares();
    await versions();
  }
} catch (error) {
  console.error(error);
  console.error(here.log());
  process.exitCode = 1;
} finally {
  here.clean();
}
// A window left open by a failure would keep this process.
process.exit();
