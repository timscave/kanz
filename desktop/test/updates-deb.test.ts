/**
 * The .deb's install (`deb.ts`), with a stand-in `pkexec` and `apt-get`: nothing here asks for a
 * password, runs as root or reaches the network. The last part drives the updater with the real
 * electron-updater `DebUpdater` against the fake feed, as `main.ts` makes it for a .deb.
 */
import { createHash } from "node:crypto";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { DebUpdater } from "electron-updater";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  APT_GET,
  command,
  type DebOptions,
  installDeb,
  lastLine,
  PKEXEC,
  releasePage,
  sha512Of,
  unsafePlace,
} from "../src/updates/deb.ts";
import type { UpdateState } from "../src/updates/types.ts";
import {
  CACHE_NAME,
  type Downloaded,
  engineApp,
  prepare,
  sha512For,
  Updater,
} from "../src/updates/updater.ts";
import { type FakeFeed, fakeFeed, NodeHttp, PUBLISHED_AT } from "./fake-feed.ts";

const uid = process.getuid?.() ?? 1000;

let dir: string;

beforeEach(() => {
  // Real, as `installDeb` resolves it.
  dir = realpathSync(mkdtempSync(join(tmpdir(), "kanz-deb-")));
});

afterEach(() => {
  rmSync(dir, { recursive: true, force: true });
});

interface Stand {
  readonly options: DebOptions;
  /** Each `pkexec` and `apt-get` call's arguments, one line a call. */
  pkexecCalls(): string[];
  aptGetCalls(): string[];
  /** The bytes `apt-get` was given. */
  installed(): Buffer | null;
  /** What `pkexec` does: exit with a code, or run `apt-get` as `run`. */
  pkexec(code: number | "run"): void;
  /** `apt-get`'s exit, and what it writes to stderr. */
  aptGet(code: number, stderr?: string): void;
}

/**
 * A stand-in `pkexec` and `apt-get` in `<dir>/bin`. `pkexec` records its arguments, then exits as
 * told or runs the rest of them, as the real one does once the password is given. `apt-get`
 * records its arguments and keeps a copy of the file it was given.
 */
function standIns(): Stand {
  const bin = join(dir, "bin");
  mkdirSync(bin, { recursive: true });
  const at = (name: string) => join(bin, name);
  writeFileSync(
    at("pkexec"),
    `#!/bin/sh
printf '%s\\n' "$*" >> '${at("pkexec.calls")}'
code=$(cat '${at("pkexec.exit")}')
[ "$code" = run ] || exit "$code"
[ "$1" = --disable-internal-agent ] || exit 99
shift
exec "$@"
`,
    { mode: 0o755 },
  );
  writeFileSync(
    at("apt-get"),
    `#!/bin/sh
printf '%s\\n' "$*" >> '${at("apt-get.calls")}'
[ "$1 $2" = "install -y" ] && cp "$3" '${at("installed.deb")}'
cat '${at("apt-get.stderr")}' >&2
exit "$(cat '${at("apt-get.exit")}')"
`,
    { mode: 0o755 },
  );
  const lines = (name: string) =>
    existsSync(at(name)) ? readFileSync(at(name), "utf8").trim().split("\n") : [];
  const stand: Stand = {
    options: { uid, root: false, pkexec: at("pkexec"), aptGet: at("apt-get"), scratch: dir },
    pkexecCalls: () => lines("pkexec.calls"),
    aptGetCalls: () => lines("apt-get.calls"),
    installed: () => (existsSync(at("installed.deb")) ? readFileSync(at("installed.deb")) : null),
    pkexec: (code) => writeFileSync(at("pkexec.exit"), `${code}\n`),
    aptGet: (code, stderr = "") => {
      writeFileSync(at("apt-get.exit"), `${code}\n`);
      writeFileSync(at("apt-get.stderr"), stderr);
    },
  };
  stand.pkexec("run");
  stand.aptGet(0);
  return stand;
}

const sha512 = (bytes: Buffer) => createHash("sha512").update(bytes).digest("base64");

/** A downloaded .deb in a pending folder, as electron-updater leaves it. */
function downloaded(version = "0.2.1"): Downloaded {
  const pending = join(dir, "cache", CACHE_NAME, "pending");
  mkdirSync(pending, { recursive: true });
  const file = join(pending, `Kanz-${version}-amd64.deb`);
  const bytes = Buffer.from(`!<arch>\nkanz-desktop ${version}\n`);
  writeFileSync(file, bytes);
  return { file, version, tag: `v${version}`, sha512: sha512(bytes) };
}

/** The private copies `installDeb` made, which it must remove. */
const copies = () => readdirSync(dir).filter((name) => name.startsWith("kanz-update-"));

describe("the command", () => {
  it("is pkexec on apt-get, with the file as one argument and no shell", () => {
    const file = "/tmp/kanz-update-x/Kanz 0.2.1;$(id)-amd64.deb";
    expect(command(file, { uid: 1000 })).toEqual({
      program: PKEXEC,
      args: ["--disable-internal-agent", APT_GET, "install", "-y", file],
    });
    expect([PKEXEC, APT_GET]).toEqual(["/usr/bin/pkexec", "/usr/bin/apt-get"]);
  });

  it("is apt-get itself as root", () => {
    expect(command("/tmp/a.deb", { uid: 0 })).toEqual({
      program: APT_GET,
      args: ["install", "-y", "/tmp/a.deb"],
    });
    expect(command("/tmp/a.deb", { uid: 0, root: false }).program).toBe(PKEXEC);
  });
});

describe("installing a .deb", () => {
  it("runs pkexec once on a checked copy and relaunches when apt-get succeeds", async () => {
    const stand = standIns();
    const update = downloaded();

    expect(await installDeb(update, stand.options)).toEqual({ outcome: "relaunch" });
    const [call, ...more] = stand.pkexecCalls();
    expect(more).toEqual([]);
    const copy = new RegExp(
      `^--disable-internal-agent ${stand.options.aptGet} install -y ${dir}/kanz-update-[^/]+/Kanz-0\\.2\\.1-amd64\\.deb$`,
    );
    expect(call).toMatch(copy);
    expect(stand.aptGetCalls()).toHaveLength(1);
    expect(stand.installed()).toEqual(readFileSync(update.file));
    // The copy is gone; the download stays, as electron-updater's.
    expect(copies()).toEqual([]);
    expect(existsSync(update.file)).toBe(true);
  });

  it("is cancelled when the dialog is dismissed (126): one invocation and nothing else", async () => {
    const stand = standIns();
    stand.pkexec(126);
    expect(await installDeb(downloaded(), stand.options)).toEqual({ outcome: "cancelled" });
    expect(stand.pkexecCalls()).toHaveLength(1);
    expect(stand.aptGetCalls()).toEqual([]);
    expect(copies()).toEqual([]);
  });

  it("fails with the release page when permission is refused (127)", async () => {
    const stand = standIns();
    stand.pkexec(127);
    expect(await installDeb(downloaded(), stand.options)).toEqual({
      outcome: "failed",
      message: "Could not get permission to install",
      releasePage: "https://github.com/timscave/kanz/releases/tag/v0.2.1",
    });
    expect(stand.pkexecCalls()).toHaveLength(1);
    expect(stand.aptGetCalls()).toEqual([]);
  });

  it("fails with the last line of apt-get's stderr when apt-get fails", async () => {
    const stand = standIns();
    stand.aptGet(
      100,
      "Reading package lists...\nE: Unmet dependencies. Try 'apt --fix-broken install'.\n\n",
    );
    expect(await installDeb(downloaded(), stand.options)).toEqual({
      outcome: "failed",
      message: "E: Unmet dependencies. Try 'apt --fix-broken install'.",
    });
    expect(stand.pkexecCalls()).toHaveLength(1);
    expect(stand.aptGetCalls()).toHaveLength(1);
  });

  it("names the exit when apt-get fails saying nothing", async () => {
    const stand = standIns();
    stand.pkexec(1);
    expect(await installDeb(downloaded(), stand.options)).toEqual({
      outcome: "failed",
      message: "apt-get failed (exit 1)",
    });
  });

  it("refuses a file changed since its download was checked, and runs nothing", async () => {
    const stand = standIns();
    const update = downloaded();
    writeFileSync(update.file, "!<arch>\nsomething else\n");
    expect(await installDeb(update, stand.options)).toEqual({
      outcome: "failed",
      message: "Not installed: the downloaded file no longer matches its sha512",
    });
    expect(stand.pkexecCalls()).toEqual([]);
    expect(copies()).toEqual([]);
  });

  it("refuses to copy into a folder that another user can write", async () => {
    const stand = standIns();
    const shared = join(dir, "shared");
    mkdirSync(shared);
    chmodSync(shared, 0o777);
    const outcome = await installDeb(downloaded(), { ...stand.options, scratch: shared });
    expect(outcome).toEqual({
      outcome: "failed",
      message: `Not installed: ${shared} can be changed by another user`,
    });
    expect(stand.pkexecCalls()).toEqual([]);
    expect(readdirSync(shared)).toEqual([]);
  });

  it("as root runs apt-get itself, and its 126 is a failure, not a cancel", async () => {
    const stand = standIns();
    const root = { ...stand.options, root: true };
    expect(await installDeb(downloaded(), root)).toEqual({ outcome: "relaunch" });
    expect(stand.pkexecCalls()).toEqual([]);
    expect(stand.aptGetCalls()).toHaveLength(1);

    stand.aptGet(126, "E: something\n");
    expect(await installDeb(downloaded(), root)).toEqual({
      outcome: "failed",
      message: "E: something",
    });
  });

  it("fails when pkexec cannot be started", async () => {
    const stand = standIns();
    const outcome = await installDeb(downloaded(), {
      ...stand.options,
      pkexec: join(dir, "missing"),
    });
    expect(outcome).toMatchObject({ outcome: "failed", message: /^Could not start missing: / });
  });
});

describe("the place of the copy", () => {
  it("is safe in a private folder under the sticky /tmp", async () => {
    const folder = join(dir, "private");
    mkdirSync(folder, { mode: 0o700 });
    const file = join(folder, "a.deb");
    writeFileSync(file, "x", { mode: 0o600 });
    // tmpdir() may be elsewhere than /tmp; its folders are this user's, root's, or sticky.
    expect(await unsafePlace(file, uid)).toBeNull();
  });

  it("is not a file another user could write, a link, or one in a folder of theirs", async () => {
    const folder = join(dir, "private");
    mkdirSync(folder, { mode: 0o700 });
    const file = join(folder, "a.deb");
    writeFileSync(file, "x", { mode: 0o600 });

    chmodSync(file, 0o664);
    expect(await unsafePlace(file, uid)).toBe(`${file} can be changed by another user`);
    chmodSync(file, 0o600);

    const link = join(folder, "b.deb");
    symlinkSync(file, link);
    expect(await unsafePlace(link, uid)).toBe(`${link} is not a plain file`);

    chmodSync(folder, 0o770);
    expect(await unsafePlace(file, uid)).toBe(`${folder} can be changed by another user`);
    chmodSync(folder, 0o700);

    expect(await unsafePlace(file, uid + 1)).toBe(`${file} can be changed by another user`);
  });
});

describe("the helpers", () => {
  it("hash as the manifests do, and keep the last line that says something", async () => {
    const file = join(dir, "f");
    writeFileSync(file, "hello");
    expect(await sha512Of(file)).toBe(sha512(Buffer.from("hello")));
    expect(lastLine("a\nb\n \n")).toBe("b");
    expect(lastLine("\n\n")).toBeNull();
    expect(releasePage("0.3.0-nightly.20261220")).toBe(
      "https://github.com/timscave/kanz/releases/tag/0.3.0-nightly.20261220",
    );
  });

  it("find a downloaded file's sha512 in the manifest", () => {
    const info = {
      version: "0.2.1",
      releaseDate: "",
      path: "Kanz-0.2.1-x86_64.AppImage",
      sha512: "a",
      files: [
        { url: "Kanz-0.2.1-x86_64.AppImage", sha512: "a" },
        { url: "Kanz-0.2.1-amd64.deb", sha512: "d" },
      ],
    };
    expect(sha512For(info, "/c/pending/Kanz-0.2.1-amd64.deb")).toBe("d");
    expect(sha512For(info, "/c/pending/Kanz-0.2.1-x86_64.AppImage")).toBe("a");
    expect(sha512For(info, "/c/pending/other.deb")).toBeNull();
  });
});

describe("a .deb update, through the updater", () => {
  let feed: FakeFeed;

  beforeEach(async () => {
    feed = await fakeFeed(join(dir, "feed"));
  });

  afterEach(async () => {
    await feed.close();
  });

  /** An updater as `main.ts` makes one for a .deb, with the stand-ins. */
  function rig(version: string, stand: Stand) {
    const profile = join(dir, "profile");
    const cache = join(dir, "cache");
    mkdirSync(profile, { recursive: true });
    const relaunched: string[] = [];
    const updater = new Updater({
      version,
      arch: "x64",
      env: { KANZ_UPDATE_FEED: feed.url },
      settingsFile: join(profile, "updates.json"),
      logFile: join(profile, "updates.log"),
      unsupported: null,
      cache,
      packageType: "deb",
      engine: () =>
        prepare(
          new DebUpdater(null, engineApp({ version, userData: profile, cache })),
          new NodeHttp(),
        ),
      fetch: (url, init) => fetch(url, init),
      install: async (update) => {
        const done = await installDeb(update, stand.options);
        if (done.outcome === "relaunch") relaunched.push(update.version);
        return done;
      },
    });
    const states: UpdateState[] = [];
    updater.onState((state) => states.push(state));
    return { updater, states, cache, relaunched };
  }

  async function until(updater: Updater, kind: UpdateState["kind"], timeout = 15_000) {
    const deadline = Date.now() + timeout;
    for (;;) {
      const state = updater.state();
      if (state.kind === kind) return state;
      if (Date.now() > deadline) {
        throw new Error(`gave up waiting for ${kind}: ${JSON.stringify(state)}`);
      }
      await sleep(10);
    }
  }

  it("downloads the .deb and installs it on Restart to update, then relaunches", async () => {
    const stand = standIns();
    const served = feed.publish("v0.2.1");
    const { updater, cache, relaunched } = rig("0.2.0", stand);
    await updater.check();
    // The size the popover shows is the .deb's, not the AppImage's.
    const size = readFileSync(join(dirname(served.appImage), `Kanz-0.2.1-amd64.deb`)).length;
    expect(await until(updater, "available")).toMatchObject({
      kind: "available",
      version: "0.2.1",
      size,
    });
    expect(size).not.toBe(readFileSync(served.appImage).length);
    updater.download();
    expect(await until(updater, "ready")).toMatchObject({ kind: "ready", version: "0.2.1" });
    const file = join(cache, CACHE_NAME, "pending", `Kanz-0.2.1-amd64.deb`);
    expect(existsSync(file)).toBe(true);
    expect(feed.requests.at(-1)).toBe(
      `/timscave/kanz/releases/download/v0.2.1/Kanz-0.2.1-amd64.deb`,
    );

    expect(await updater.restart()).toEqual({ ok: true });
    expect(relaunched).toEqual(["0.2.1"]);
    expect(stand.pkexecCalls()).toHaveLength(1);
    expect(stand.installed()).toEqual(
      readFileSync(join(dirname(served.appImage), `Kanz-0.2.1-amd64.deb`)),
    );
    expect(updater.state()).toMatchObject({ kind: "installing", version: "0.2.1" });
  });

  it("dismissed (126) is back in ready with cancelled, after one dialog", async () => {
    const stand = standIns();
    stand.pkexec(126);
    feed.publish("v0.2.1");
    const { updater, states, relaunched } = rig("0.2.0", stand);
    await updater.check();
    updater.download();
    await until(updater, "ready");

    expect(await updater.restart()).toEqual({
      ok: false,
      reason: "cancelled",
      message: "Update cancelled",
    });
    expect(stand.pkexecCalls()).toHaveLength(1);
    expect(stand.aptGetCalls()).toEqual([]);
    expect(relaunched).toEqual([]);
    expect(states.slice(-2)).toMatchObject([
      { kind: "installing", version: "0.2.1" },
      { kind: "ready", version: "0.2.1" },
    ]);

    // Restart to update is still there, and asks again.
    stand.pkexec("run");
    expect(await updater.restart()).toEqual({ ok: true });
    expect(stand.pkexecCalls()).toHaveLength(2);
  });

  it("refused (127) or failed in apt-get is an install error, and Retry is ready", async () => {
    const stand = standIns();
    stand.pkexec(127);
    feed.publish("v0.2.1");
    const { updater } = rig("0.2.0", stand);
    await updater.check();
    updater.download();
    await until(updater, "ready");

    const refused = await updater.restart();
    expect(refused).toMatchObject({ ok: false, reason: "failed" });
    expect(updater.state()).toEqual({
      kind: "error",
      version: "0.2.1",
      notes: "### Added\n\n- the notes of 0.2.1",
      publishedAt: PUBLISHED_AT,
      size: expect.any(Number),
      page: releasePage("v0.2.1"),
      stage: "install",
      message: "Could not get permission to install",
      releasePage: releasePage("v0.2.1"),
    });

    updater.retry();
    expect(updater.state()).toMatchObject({ kind: "ready", version: "0.2.1" });
    stand.pkexec("run");
    stand.aptGet(100, "E: Sub-process /usr/bin/dpkg returned an error code (1)\n");
    await updater.restart();
    expect(updater.state()).toMatchObject({
      kind: "error",
      stage: "install",
      message: "E: Sub-process /usr/bin/dpkg returned an error code (1)",
    });
    expect(stand.pkexecCalls()).toHaveLength(2);
  });

  it("refuses a download changed on disk after it was ready, and asks for nothing", async () => {
    const stand = standIns();
    feed.publish("v0.2.1");
    const { updater, cache } = rig("0.2.0", stand);
    await updater.check();
    updater.download();
    await until(updater, "ready");
    writeFileSync(join(cache, CACHE_NAME, "pending", `Kanz-0.2.1-amd64.deb`), "swapped");

    await updater.restart();
    expect(updater.state()).toMatchObject({
      kind: "error",
      stage: "install",
      message: "Not installed: the downloaded file no longer matches its sha512",
    });
    expect(stand.pkexecCalls()).toEqual([]);
  });
});
