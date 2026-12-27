/**
 * The updater, with the real electron-updater, against the fake feed on 127.0.0.1: nothing here
 * reaches the network.
 */

import { createHash } from "node:crypto";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { AppImageUpdater } from "electron-updater";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { replaceAppImage } from "../src/updates/appimage.ts";
import type { UpdateRelease, UpdateState } from "../src/updates/types.ts";
import {
  allowedUrl,
  CACHE_NAME,
  cached,
  checkFailure,
  downloadFailure,
  EVERY_MS,
  engineApp,
  FIRST_CHECK_MS,
  feedFrom,
  fileFor,
  GITHUB,
  HttpStatus,
  type InstallOutcome,
  type Options,
  prepare,
  Updater,
} from "../src/updates/updater.ts";
import { type FakeFeed, fakeFeed, MOVED_LIST, NodeHttp, PUBLISHED_AT } from "./fake-feed.ts";

let dir: string;
let feed: FakeFeed;

beforeEach(async () => {
  dir = mkdtempSync(join(tmpdir(), "kanz-updater-"));
  feed = await fakeFeed(join(dir, "feed"));
});

afterEach(async () => {
  vi.useRealTimers();
  vi.unstubAllEnvs();
  await feed.close();
  rmSync(dir, { recursive: true, force: true });
});

interface Rig {
  readonly updater: Updater;
  readonly states: UpdateState[];
  readonly appImage: string;
  readonly profile: string;
  readonly cache: string;
  /** What `install` relaunched into. */
  readonly installed: string[];
}

/** An updater as `main.ts` makes one for an AppImage, on the fake feed unless `env` says. */
function rig(version: string, settings: object | null = null, options: Partial<Options> = {}): Rig {
  const profile = join(dir, "profile");
  const cache = join(dir, "cache");
  const apps = join(dir, "Apps");
  mkdirSync(apps, { recursive: true });
  mkdirSync(profile, { recursive: true });
  const appImage = join(apps, `Kanz-${version}-x86_64.AppImage`);
  if (!existsSync(appImage))
    writeFileSync(appImage, `#!/bin/sh\necho ${version}\n`, { mode: 0o755 });
  // electron-updater's AppImage updater reads it.
  vi.stubEnv("APPIMAGE", appImage);
  if (settings) writeFileSync(join(profile, "updates.json"), JSON.stringify(settings));
  const installed: string[] = [];
  const updater = new Updater({
    version,
    arch: "x64",
    env: { KANZ_UPDATE_FEED: feed.url },
    settingsFile: join(profile, "updates.json"),
    logFile: join(profile, "updates.log"),
    unsupported: null,
    cache,
    engine: () =>
      prepare(
        new AppImageUpdater(null, engineApp({ version, userData: profile, cache })),
        new NodeHttp(),
      ),
    fetch: (url, init) => fetch(url, init),
    install: async ({ file }): Promise<InstallOutcome> => {
      installed.push(replaceAppImage(file, appImage));
      return { outcome: "relaunch" };
    },
    ...options,
  });
  const states: UpdateState[] = [];
  updater.onState((state) => states.push(state));
  return { updater, states, appImage, profile, cache, installed };
}

async function until(updater: Updater, kind: UpdateState["kind"], timeout = 15_000) {
  const deadline = Date.now() + timeout;
  for (;;) {
    const state = updater.state();
    if (state.kind === kind) return state;
    if (Date.now() > deadline)
      throw new Error(`gave up waiting for ${kind}: ${JSON.stringify(state)}`);
    await sleep(10);
  }
}

const pending = (cache: string) => {
  const folder = join(cache, CACHE_NAME, "pending");
  return existsSync(folder) ? readdirSync(folder).filter((name) => name.endsWith(".AppImage")) : [];
};
const log = (profile: string) => {
  try {
    return readFileSync(join(profile, "updates.log"), "utf8");
  } catch {
    return "";
  }
};
const kinds = (states: UpdateState[]) => [...new Set(states.map((state) => state.kind))];

/** What the button's popover shows of a release the fake feed published. */
const about = (tag: string): UpdateRelease => {
  const version = tag.replace(/^v/, "");
  const file = join(dir, "feed", tag, `Kanz-${version}-x86_64.AppImage`);
  return {
    version,
    notes: `### Added\n\n- the notes of ${version}`,
    publishedAt: PUBLISHED_AT,
    size: readFileSync(file).length,
    page: `https://github.com/timscave/kanz/releases/tag/${encodeURIComponent(tag)}`,
  };
};

/** What electron-updater reads of a manifest, for these files. */
function manifestFor(version: string, files: Record<string, Buffer>) {
  const entries = Object.entries(files).map(([url, bytes]) => ({
    url,
    sha512: createHash("sha512").update(bytes).digest("base64"),
    size: bytes.length,
  }));
  return {
    version,
    files: entries,
    path: entries[0]?.url ?? "",
    sha512: entries[0]?.sha512 ?? "",
    releaseDate: PUBLISHED_AT,
  };
}

/** The manifest the fake feed serves for this machine's AppImage of `tag`. */
const manifestOf = (tag: string) => {
  const version = tag.replace(/^v/, "");
  const name = `Kanz-${version}-x86_64.AppImage`;
  return manifestFor(version, { [name]: readFileSync(join(dir, "feed", tag, name)) });
};

/** A check that finds an update, then Download, then the file: `ready`. */
async function downloaded(updater: Updater) {
  await updater.check();
  await until(updater, "available");
  updater.download();
  return until(updater, "ready");
}

/** A port on 127.0.0.1 that nothing listens on: a machine with no network. */
async function closedPort(): Promise<number> {
  const server = createServer();
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const { port } = server.address() as { port: number };
  await new Promise<void>((done) => server.close(() => done()));
  return port;
}

describe("an update", () => {
  it("is found, downloaded with its sha512 matched, and ready", async () => {
    feed.publish("v0.2.0");
    const served = feed.publish("v0.2.1");
    const { updater, states, cache } = rig("0.2.0");

    const checked = await updater.check();
    expect(checked).toEqual({ ok: true, state: { kind: "available", ...about("v0.2.1") } });
    const ready = await downloaded(updater);
    expect(ready).toEqual({ kind: "ready", ...about("v0.2.1") });
    expect(kinds(states)).toEqual(["checking", "available", "downloading", "ready"]);
    const downloading = states.filter((state) => state.kind === "downloading");
    const size = about("v0.2.1").size;
    expect(downloading[0]).toMatchObject({ percent: 0, transferred: 0, total: size });
    expect(downloading.at(-1)).toMatchObject({ transferred: size, total: size });
    expect(pending(cache)).toEqual(["Kanz-0.2.1-x86_64.AppImage"]);
    const file = join(cache, CACHE_NAME, "pending", "Kanz-0.2.1-x86_64.AppImage");
    expect(readFileSync(file)).toEqual(readFileSync(served.appImage));
    // The list, the chosen release's manifest and its file: nothing else.
    expect(feed.requests).toEqual([
      "/repos/timscave/kanz/releases",
      `/timscave/kanz/releases/download/v0.2.1/latest-linux.yml`,
      `/timscave/kanz/releases/download/v0.2.1/${served.appImage.split("/").at(-1)}`,
    ]);
  });

  it("is found and downloaded at the old address after the organization is renamed", async () => {
    const served = feed.publish("v0.2.1");
    feed.move("renamed");
    const { updater } = rig("0.2.0");

    const checked = await updater.check();
    expect(checked).toEqual({ ok: true, state: { kind: "available", ...about("v0.2.1") } });
    expect(await downloaded(updater)).toEqual({ kind: "ready", ...about("v0.2.1") });
    const files = ["latest-linux.yml", served.appImage.split("/").at(-1)];
    expect(feed.requests).toEqual([
      "/repos/timscave/kanz/releases",
      MOVED_LIST,
      ...files.flatMap((name) => [
        `/timscave/kanz/releases/download/v0.2.1/${name}`,
        `/renamed/kanz/releases/download/v0.2.1/${name}`,
      ]),
    ]);
  });

  it("waits for Download: nothing is downloaded until it is asked", async () => {
    const served = feed.publish("v0.2.1");
    const { updater, states, cache } = rig("0.2.0");
    await updater.check();
    await sleep(200);
    expect(updater.state()).toEqual({ kind: "available", ...about("v0.2.1") });
    expect(kinds(states)).toEqual(["checking", "available"]);
    expect(pending(cache)).toEqual([]);
    const file = `/timscave/kanz/releases/download/v0.2.1/${served.appImage.split("/").at(-1)}`;
    expect(feed.requests).not.toContain(file);
    // Nor does another check, or Retry, which has nothing to retry.
    expect(await updater.check()).toEqual({ ok: true, state: updater.state() });
    updater.retry();
    expect(feed.requests).not.toContain(file);

    updater.download();
    await until(updater, "ready");
    expect(feed.requests.filter((path) => path === file)).toHaveLength(1);
    // A second Download, once it is ready, does nothing.
    updater.download();
    expect(feed.requests.filter((path) => path === file)).toHaveLength(1);
  });

  it("turned off while available is disabled, with nothing downloaded", async () => {
    feed.publish("v0.2.1");
    const { updater, cache } = rig("0.2.0");
    await updater.check();
    await until(updater, "available");
    updater.setEnabled(false);
    expect(updater.state()).toEqual({ kind: "disabled" });
    updater.download();
    expect(updater.state()).toEqual({ kind: "disabled" });
    expect(pending(cache)).toEqual([]);
  });

  it("is installed on Restart to update: the file is replaced", async () => {
    feed.publish("v0.2.1");
    const { updater, appImage, installed } = rig("0.2.0");
    await downloaded(updater);

    expect(await updater.restart()).toEqual({ ok: true });
    const into = join(dir, "Apps", "Kanz-0.2.1-x86_64.AppImage");
    expect(installed).toEqual([into]);
    expect(existsSync(appImage)).toBe(false);
    expect(readFileSync(into, "utf8")).toContain("echo 0.2.1");
    expect(updater.state()).toEqual({ kind: "installing", ...about("v0.2.1") });
  });

  it("with a wrong sha512 is an error with Retry, and the file is deleted", async () => {
    feed.publish("v0.2.1", { damaged: true });
    const { updater, cache, profile } = rig("0.2.0");
    await updater.check();
    updater.download();
    const error = await until(updater, "error");
    expect(error).toEqual({
      kind: "error",
      ...about("v0.2.1"),
      stage: "download",
      message: "The download was damaged: its sha512 did not match",
    });
    expect(pending(cache)).toEqual([]);
    expect(log(profile)).toContain("sha512");

    // Retry checks and downloads again, with no second Download.
    const before = feed.requests.length;
    updater.retry();
    await until(updater, "error");
    expect(feed.requests.slice(before).map((path) => path.split("/").at(-1))).toEqual([
      "releases",
      expect.stringMatching(/^latest-linux/),
      "Kanz-0.2.1-x86_64.AppImage",
    ]);
    // The next timed check finds it again, and waits for Download.
    const after = feed.requests.length;
    await updater.check();
    expect(updater.state()).toMatchObject({ kind: "available" });
    expect(feed.requests.length).toBe(after + 2);
  });

  it("whose Retry has no answer is still there to retry, with why", async () => {
    feed.publish("v0.2.1", { damaged: true });
    const { updater, states } = rig("0.2.0");
    await updater.check();
    updater.download();
    await until(updater, "error");
    const before = states.length;
    feed.failList(503);
    updater.retry();
    await until(updater, "error");
    expect(kinds(states.slice(before))).toEqual(["checking", "error"]);
    expect(updater.state()).toEqual({
      kind: "error",
      ...about("v0.2.1"),
      stage: "download",
      message: "The download failed: GitHub is not answering (503)",
    });
    // Back online, Retry downloads it.
    feed.failList(null);
    feed.publish("v0.2.2");
    updater.retry();
    expect(await until(updater, "ready")).toMatchObject({ version: "0.2.2" });
  });

  it("downloaded survives a restart of the app: the next launch goes straight to ready", async () => {
    const served = feed.publish("v0.2.1");
    const first = rig("0.2.0");
    await downloaded(first.updater);
    const file = `/timscave/kanz/releases/download/v0.2.1/${served.appImage.split("/").at(-1)}`;
    expect(feed.requests.filter((path) => path === file)).toHaveLength(1);

    // With no Download: the cache has the file, whose sha512 electron-updater checks again.
    const second = rig("0.2.0");
    await second.updater.check();
    expect(await until(second.updater, "ready")).toEqual({ kind: "ready", ...about("v0.2.1") });
    expect(feed.requests.filter((path) => path === file)).toHaveLength(1);
  });

  it("in the cache but changed since is downloaded again, on Download only", async () => {
    const served = feed.publish("v0.2.1");
    const first = rig("0.2.0");
    await downloaded(first.updater);
    const name = served.appImage.split("/").at(-1) ?? "";
    const kept = join(first.cache, CACHE_NAME, "pending", name);
    const bytes = readFileSync(kept);
    bytes[0] = (bytes[0] ?? 0) ^ 0xff;
    writeFileSync(kept, bytes);

    // electron-updater's record still names the file and its sha512, but the file is not it.
    const second = rig("0.2.0");
    await second.updater.check();
    await sleep(100);
    expect(second.updater.state().kind).toBe("available");
    expect(await cached(second.cache, manifestOf("v0.2.1"))).toBe(false);
    second.updater.download();
    expect(await until(second.updater, "ready")).toMatchObject({ kind: "ready" });
    expect(readFileSync(kept)).toEqual(readFileSync(served.appImage));
  });

  it("is never one at or below the running version", async () => {
    feed.publish("v0.2.0");
    feed.publish("v0.1.1");
    const { updater, states } = rig("0.2.0");
    const answer = await updater.check();
    expect(answer).toEqual({ ok: true, state: { kind: "idle", checkedAt: expect.any(String) } });
    expect(kinds(states)).toEqual(["checking", "idle"]);
    expect(feed.requests).toEqual(["/repos/timscave/kanz/releases"]);
  });
});

describe("with updates off", () => {
  it("no request leaves the app, at start-up, on its timers or on Check now", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "setInterval", "clearTimeout", "clearInterval"] });
    feed.publish("v0.2.1");
    const { updater, states } = rig("0.2.0", { enabled: false });
    expect(updater.state()).toEqual({ kind: "disabled" });
    updater.start();
    await vi.advanceTimersByTimeAsync(FIRST_CHECK_MS + 3 * EVERY_MS);
    updater.resumed();
    expect(await updater.check()).toEqual({ ok: false, message: "Checking for updates is off" });
    updater.retry();
    expect(feed.requests).toEqual([]);
    expect(states).toEqual([]);
  });

  it("KANZ_UPDATES=off holds them off whatever the file says, and the toggle with it", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "setInterval", "clearTimeout", "clearInterval"] });
    feed.publish("v0.2.1");
    const { updater } = rig(
      "0.2.0",
      { enabled: true },
      {
        env: { KANZ_UPDATE_FEED: feed.url, KANZ_UPDATES: "off" },
      },
    );
    expect(updater.settings()).toEqual({
      enabled: false,
      forcedOff: true,
    });
    updater.start();
    await vi.advanceTimersByTimeAsync(FIRST_CHECK_MS + EVERY_MS);
    expect(updater.setEnabled(true)).toEqual({
      enabled: false,
      forcedOff: true,
    });
    expect(await updater.check()).toMatchObject({ ok: false });
    expect(feed.requests).toEqual([]);
  });

  it("turning them off cancels and deletes a download; turning them on checks at once", async () => {
    feed.publish("v0.2.1");
    const { updater, cache, profile } = rig("0.2.0");
    await downloaded(updater);
    expect(updater.setEnabled(false)).toMatchObject({ enabled: false });
    expect(updater.state()).toEqual({ kind: "disabled" });
    expect(pending(cache)).toEqual([]);
    expect(JSON.parse(readFileSync(join(profile, "updates.json"), "utf8"))).toEqual({
      enabled: false,
    });
    expect(await updater.restart()).toMatchObject({ ok: false, reason: "failed" });

    const before = feed.requests.length;
    updater.setEnabled(true);
    await until(updater, "available");
    expect(feed.requests[before]).toBe("/repos/timscave/kanz/releases");
  });
});

describe("a check", () => {
  it("runs 10 s after the window shows, then every 4 hours, and on resume after that", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "setInterval", "clearTimeout", "clearInterval"] });
    const asked: string[] = [];
    const { updater } = rig("0.2.0", null, {
      fetch: async (url) => {
        asked.push(url);
        return new Response("[]", { status: 200 });
      },
    });
    updater.resumed();
    updater.start();
    await vi.advanceTimersByTimeAsync(FIRST_CHECK_MS - 1);
    expect(asked).toHaveLength(0);
    await vi.advanceTimersByTimeAsync(1);
    expect(asked).toEqual([`${feed.url}/repos/timscave/kanz/releases?per_page=50`]);
    // Just checked: resuming does not ask again.
    updater.resumed();
    await vi.advanceTimersByTimeAsync(0);
    expect(asked).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(EVERY_MS);
    expect(asked).toHaveLength(2);
    updater.stop();
    await vi.advanceTimersByTimeAsync(EVERY_MS);
    expect(asked).toHaveLength(2);
  });

  it("without a network is back in idle, shows nothing and logs one line", async () => {
    const port = await closedPort();
    const { updater, states, profile } = rig("0.2.0", null, {
      env: { KANZ_UPDATE_FEED: `http://127.0.0.1:${port}` },
    });
    const answer = await updater.check();
    expect(answer).toEqual({ ok: false, message: "No network" });
    expect(updater.state()).toEqual({ kind: "idle", checkedAt: null });
    expect(kinds(states)).toEqual(["checking", "idle"]);
    expect(log(profile).trim().split("\n")).toHaveLength(1);
    expect(log(profile)).toContain("check failed: No network");
  });

  it("refused by GitHub's rate limit is silent too, and says so to Check now", async () => {
    feed.failList(403);
    const { updater, states } = rig("0.2.0");
    expect(await updater.check()).toEqual({
      ok: false,
      message: "GitHub's limit on checks was reached: try again in an hour",
    });
    expect(kinds(states)).toEqual(["checking", "idle"]);
  });

  it("asked twice at once is one check", async () => {
    feed.publish("v0.2.1");
    const { updater } = rig("0.2.0");
    const [first, second] = await Promise.all([updater.check(), updater.check()]);
    expect(first).toEqual(second);
    expect(feed.requests.filter((path) => path.endsWith("/releases"))).toHaveLength(1);
  });
});

describe("an install it cannot update", () => {
  it("is unsupported for good and never asks", async () => {
    feed.publish("v0.2.1");
    const { updater } = rig("0.2.0", null, { unsupported: "the AppImage's folder is read-only" });
    updater.start();
    expect(await updater.check()).toEqual({
      ok: false,
      message: "the AppImage's folder is read-only",
    });
    updater.setEnabled(false);
    updater.setEnabled(true);
    expect(updater.state()).toEqual({
      kind: "unsupported",
      reason: "the AppImage's folder is read-only",
    });
    updater.stop();
    expect(feed.requests).toEqual([]);
  });

  it("is an architecture with no packages, or a feed that is not loopback", async () => {
    expect(rig("0.2.0", null, { arch: "arm64" }).updater.state()).toEqual({
      kind: "unsupported",
      reason: "no updates are built for arm64",
    });
    const remote = rig("0.2.0", null, { env: { KANZ_UPDATE_FEED: "https://example.com" } });
    expect(remote.updater.state().kind).toBe("unsupported");
  });
});

describe("the file of a manifest", () => {
  const info = manifestFor("0.2.1", {
    "Kanz-0.2.1-x86_64.AppImage": Buffer.from("appimage"),
    "Kanz-0.2.1-amd64.deb": Buffer.from("a .deb, a little longer"),
  });

  it("is the one a package type downloads, whose size the popover shows", () => {
    expect(fileFor(info, "AppImage")?.url).toBe("Kanz-0.2.1-x86_64.AppImage");
    expect(fileFor(info, "deb")?.size).toBe("a .deb, a little longer".length);
    expect(fileFor({ ...info, files: [] }, "deb")).toBeNull();
  });

  it("is in the cache only with electron-updater's record of it and the sha512 of the manifest", async () => {
    const cache = join(dir, "cache");
    const pending = join(cache, CACHE_NAME, "pending");
    mkdirSync(pending, { recursive: true });
    const record = (fileName: unknown) =>
      writeFileSync(join(pending, "update-info.json"), JSON.stringify({ fileName, sha512: "x" }));
    expect(await cached(cache, info)).toBe(false);
    record("Kanz-0.2.1-x86_64.AppImage");
    expect(await cached(cache, info)).toBe(false);
    writeFileSync(join(pending, "Kanz-0.2.1-x86_64.AppImage"), "appimage");
    expect(await cached(cache, info)).toBe(true);
    // Another version's manifest, a file not in it, a name with a folder, a broken record.
    const other = manifestFor("0.2.2", { "Kanz-0.2.1-x86_64.AppImage": Buffer.from("new") });
    expect(await cached(cache, other)).toBe(false);
    for (const name of [
      "Kanz-0.2.1-arm64.AppImage",
      "../pending/Kanz-0.2.1-x86_64.AppImage",
      "",
      7,
    ]) {
      record(name);
      expect(await cached(cache, info)).toBe(false);
    }
    writeFileSync(join(pending, "update-info.json"), "{");
    expect(await cached(cache, info)).toBe(false);
  });
});

describe("the feed", () => {
  it("is GitHub, or a loopback address over http for the tests", () => {
    expect(feedFrom({})).toBe(GITHUB);
    expect(feedFrom({ KANZ_UPDATE_FEED: "http://127.0.0.1:4321" })).toEqual({
      api: "http://127.0.0.1:4321",
      downloads: "http://127.0.0.1:4321",
      loopback: "http://127.0.0.1:4321",
    });
    expect(feedFrom({ KANZ_UPDATE_FEED: "http://[::1]:80/" }).loopback).toBe("http://[::1]:80");
    for (const refused of [
      "https://127.0.0.1:4321",
      "http://localhost:4321",
      "http://127.0.0.2:4321",
      "http://127.0.0.1",
      "http://127.0.0.1:0",
      "http://127.0.0.1:70000",
      "http://127.0.0.1:4321/path",
      "http://example.com:80",
      "file:///tmp/feed",
    ]) {
      expect(() => feedFrom({ KANZ_UPDATE_FEED: refused }), refused).toThrow("KANZ_UPDATE_FEED");
    }
  });

  it("lets a request, or a redirect, go to https or to the test feed only", () => {
    expect(allowedUrl("https://api.github.com/repos/timscave/kanz/releases", GITHUB)).toBe(true);
    expect(allowedUrl("https://release-assets.githubusercontent.com/x", GITHUB)).toBe(true);
    expect(allowedUrl("http://github.com/timscave/kanz/releases", GITHUB)).toBe(false);
    expect(allowedUrl("http://127.0.0.1:4321/x", GITHUB)).toBe(false);
    const test = feedFrom({ KANZ_UPDATE_FEED: "http://127.0.0.1:4321" });
    expect(allowedUrl("http://127.0.0.1:4321/x", test)).toBe(true);
    expect(allowedUrl("http://127.0.0.1:4322/x", test)).toBe(false);
    expect(allowedUrl("not a url", test)).toBe(false);
  });
});

describe("the classifier of silent errors", () => {
  const coded = (code: string) => Object.assign(new Error(`connect ${code}`), { code });

  it("names each failure the design lists", () => {
    expect(checkFailure(new TypeError("fetch failed", { cause: coded("ENETUNREACH") }))).toBe(
      "No network",
    );
    expect(checkFailure(new Error("net::ERR_INTERNET_DISCONNECTED"))).toBe("No network");
    expect(checkFailure(new TypeError("fetch failed", { cause: coded("ENOTFOUND") }))).toBe(
      "GitHub could not be found: is there a network?",
    );
    expect(checkFailure(new Error("net::ERR_NAME_NOT_RESOLVED"))).toBe(
      "GitHub could not be found: is there a network?",
    );
    expect(checkFailure(new DOMException("The operation timed out.", "TimeoutError"))).toBe(
      "GitHub did not answer in time",
    );
    expect(checkFailure(new HttpStatus(403))).toBe(
      "GitHub's limit on checks was reached: try again in an hour",
    );
    expect(checkFailure(new HttpStatus(429))).toMatch(/limit/);
    expect(checkFailure(new HttpStatus(502))).toBe("GitHub is not answering (502)");
    expect(checkFailure(Object.assign(new Error("x"), { statusCode: 503 }))).toBe(
      "GitHub is not answering (503)",
    );
    expect(checkFailure(new Error("something else\nwith a stack"))).toBe("something else");
  });

  it("tells a damaged download from a lost one", () => {
    expect(
      downloadFailure(Object.assign(new Error("sha512"), { code: "ERR_CHECKSUM_MISMATCH" })),
    ).toBe("The download was damaged: its sha512 did not match");
    expect(downloadFailure(coded("ECONNRESET"))).toBe("The download failed: No network");
  });
});
