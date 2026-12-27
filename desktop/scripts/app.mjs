/*
 * The app as a script drives it: from the source tree, or a package. What smoke.mjs and e2e.mjs
 * share.
 *
 *   KANZ_APP            the executable of a package, instead of the source tree
 *   KANZ_APP_ARGS       arguments for it
 *   KANZ_COMMAND        the `kanz` of that package. Without it, the one on the PATH
 *   KANZ_SMOKE_DISPLAY  set to use the display there is; without it nothing is drawn on a screen
 */
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { _electron } from "playwright-core";

const desktop = resolve(import.meta.dirname, "..");
const packaged = process.env.KANZ_APP;

export const executablePath = packaged ?? createRequire(import.meta.url)("electron");

/** The command, to prepare a budget with. */
export const kanz = packaged
  ? (process.env.KANZ_COMMAND ?? "kanz")
  : (process.env.KANZ_BINARY ?? resolve(desktop, "../target/release/kanz"));

export function alive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

export async function until(what, check) {
  const deadline = Date.now() + 15_000;
  for (;;) {
    const value = await check();
    if (value) return value;
    assert(Date.now() < deadline, `gave up waiting for ${what}`);
    await sleep(25);
  }
}

/** A place of its own for the app: an empty data directory and an empty profile. */
export function place(more = {}) {
  const temporary = mkdtempSync(join(tmpdir(), "kanz-app-"));
  const data = join(temporary, "data");
  const profile = join(temporary, "profile");
  // It is not here to update itself.
  const env = { ...process.env, KANZ_DATA_DIR: data, KANZ_UPDATES: "off", ...more };
  const args = [
    ...(packaged ? [] : [desktop]),
    `--user-data-dir=${profile}`,
    ...(process.env.KANZ_SMOKE_DISPLAY
      ? []
      : ["--ozone-platform=headless", "--ozone-override-screen-size=1280,800"]),
    ...(process.env.KANZ_APP_ARGS?.split(" ").filter(Boolean) ?? []),
  ];
  const serverInfo = () => JSON.parse(readFileSync(join(data, "server.json"), "utf8"));

  /** The app, once its page has drawn something, and what the page complained about. */
  async function open(drawn = () => document.getElementById("root")?.childNodes.length > 0) {
    const started = performance.now();
    const app = await _electron.launch({ executablePath, args, env });
    const page = await app.firstWindow();
    const complaints = [];
    page.on("pageerror", (error) => complaints.push(String(error)));
    page.on("console", (message) => {
      if (message.type() === "error") complaints.push(message.text());
    });
    await page.waitForFunction(drawn);
    return { app, page, complaints, took: Math.round(performance.now() - started) };
  }

  /** Stops what is left of it. */
  function clean() {
    try {
      process.kill(serverInfo().pid, "SIGKILL");
    } catch {
      // It stopped, as it should.
    }
    rmSync(temporary, { recursive: true, force: true });
  }

  /** What the server said, for a failure. */
  function log() {
    const file = join(profile, "serve.log");
    return existsSync(file) ? `serve.log:\n${readFileSync(file, "utf8")}` : "";
  }

  return { temporary, data, profile, env, args, serverInfo, open, clean, log };
}

/** Stops the server that a command left running. */
export async function stop({ serverInfo }) {
  const { pid } = serverInfo();
  process.kill(pid, "SIGTERM");
  await until("the server to stop", () => !alive(pid));
}

export async function quit(app) {
  const closed = app.waitForEvent("close");
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].close());
  await closed;
}
