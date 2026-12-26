/** Against the stand-in for `kanz serve`, as real processes. */
import { type ChildProcess, spawn } from "node:child_process";
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  alive,
  ensureServer,
  healthy,
  type Options,
  readServerInfo,
  type Server,
  type ServerInfo,
} from "../src/server.ts";

const binary = resolve(import.meta.dirname, "../fake/kanz.mjs");

let root: string;
let options: Options;
const servers: Server[] = [];
const others: ChildProcess[] = [];

const ensure = async (changes: Partial<Options> = {}) => {
  const server = await ensureServer({ ...options, ...changes });
  servers.push(server);
  return server;
};

/** The version of the stand-in: the app's. */
const { version } = JSON.parse(
  readFileSync(resolve(import.meta.dirname, "../package.json"), "utf8"),
) as { version: string };

function serveApart(pretended = version, program = binary): ChildProcess {
  const other = spawn(program, ["serve", "--data-dir", options.data], {
    stdio: "ignore",
    env: { ...process.env, KANZ_FAKE_VERSION: pretended },
  });
  others.push(other);
  return other;
}

function script(name: string, text: string): string {
  const path = join(root, name);
  writeFileSync(path, `#!/bin/sh\n${text}\n`, { mode: 0o755 });
  return path;
}

/** A stand-in that ends only by force. */
function stubbornBinary(): string {
  const path = join(root, "stubborn.mjs");
  writeFileSync(
    path,
    `#!/usr/bin/env node
await import(${JSON.stringify(binary)});
process.removeAllListeners("SIGTERM");
process.on("SIGTERM", () => {});\n`,
    { mode: 0o755 },
  );
  return path;
}

beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), "kanz-desktop-"));
  const data = join(root, "data");
  mkdirSync(data);
  options = {
    binary,
    version,
    data,
    log: join(root, "app/serve.log"),
    record: join(root, "app/record"),
  };
});

afterEach(async () => {
  vi.unstubAllEnvs();
  for (const server of servers.splice(0)) await server.stop();
  for (const other of others.splice(0)) other.kill("SIGKILL");
  rmSync(root, { recursive: true, force: true });
});

describe("a server the app starts", () => {
  it("answers, and is stopped", async () => {
    const server = await ensure();
    expect(server.owned).toBe(true);
    expect(await healthy(server.info)).toBe(true);
    await server.stop();
    expect(alive(server.info.pid)).toBe(false);
    expect(readServerInfo(options.data)).toBeNull();
  });

  it("replaces one that was killed and left its server.json behind", async () => {
    const first = await ensure();
    const ended = new Promise((done) => first.onExit(done));
    process.kill(first.info.pid, "SIGKILL");
    await ended;
    expect(first.gone()).toBe(true);
    expect(readServerInfo(options.data)?.pid).toBe(first.info.pid);
    const second = await ensure();
    expect(second.info.token).not.toBe(first.info.token);
  });

  it("is killed when it does not stop in time", async () => {
    const stubborn = stubbornBinary();
    const server = await ensure({ binary: stubborn, stopMs: 200 });
    await server.stop();
    expect(alive(server.info.pid)).toBe(false);
  });

  it("is still the app's to stop after the app that started it was killed", async () => {
    const first = await ensure();
    const again = await ensure();
    expect(again.info).toEqual(first.info);
    expect(again.owned).toBe(true);
    await again.stop();
    expect(alive(first.info.pid)).toBe(false);
  });

  it("inherits none of the app's open files", async () => {
    // As Chromium does, and Node does not: a descriptor that a new process gets.
    const app = spawn(
      "bash",
      [
        "-c",
        `exec 42</dev/null; exec "$0" "$@"`,
        process.execPath,
        "--input-type=module",
        "-e",
      ].concat(
        `import { ensureServer } from ${JSON.stringify(resolve(import.meta.dirname, "../src/server.ts"))};
         const { info } = await ensureServer(${JSON.stringify(options)});
         console.log(info.pid);
         process.exit();`,
      ),
      { stdio: ["ignore", "pipe", "inherit"] },
    );
    const [pid] = await app.stdout.toArray();
    const open = readdirSync(`/proc/${Number(pid)}/fd`);
    await ensure();
    expect(open).toContain("2");
    expect(open).not.toContain("42");
  });

  it("writes its log and its record for the owner only", async () => {
    await ensure();
    expect(statSync(options.record).mode & 0o077).toBe(0);
    expect(statSync(options.log).mode & 0o077).toBe(0);
  });
});

describe("a server that somebody else started", () => {
  it("is used and left running", async () => {
    const other = serveApart();
    await expect.poll(() => readServerInfo(options.data)?.pid, { timeout: 5000 }).toBe(other.pid);
    const server = await ensure();
    expect(server.owned).toBe(false);
    expect(server.info.pid).toBe(other.pid);
    await server.stop();
    expect(await healthy(server.info)).toBe(true);
  });

  it("is waited for when it holds the data directory and is not ready", async () => {
    writeFileSync(join(options.data, "slow"), "");
    const other = serveApart();
    await expect
      .poll(() => statSync(join(options.data, "kanz.lock"), { throwIfNoEntry: false }), {
        timeout: 5000,
      })
      .toBeDefined();
    // Its own attempt exits with 3.
    const server = await ensure();
    expect(server.info.pid).toBe(other.pid);
    expect(server.owned).toBe(false);
  });
});

describe("a server of another version", () => {
  const served = (other: ChildProcess) =>
    expect.poll(() => readServerInfo(options.data)?.pid, { timeout: 5000 }).toBe(other.pid);

  it("gives way when it is older", async () => {
    const old = serveApart("0.0.9");
    await served(old);
    const server = await ensure();
    expect(old.exitCode).toBe(0);
    expect(server.info.version).toBe(version);
    expect(server.owned).toBe(true);
    expect(await healthy(server.info)).toBe(true);
  });

  it("is ended by force when it is older and does not stop", async () => {
    const stubborn = serveApart("0.0.9", stubbornBinary());
    await served(stubborn);
    const server = await ensure({ stopMs: 200 });
    expect(stubborn.signalCode).toBe("SIGKILL");
    expect(server.info.version).toBe(version);
  });

  it("is left alone when it is newer, and the app says what to do", async () => {
    const other = serveApart("99.10.0");
    await served(other);
    await expect(ensure()).rejects.toThrow(/Kanz 99\.10\.0 has your budget.*open Kanz again/);
    expect(await healthy(readServerInfo(options.data) as ServerInfo)).toBe(true);
    expect(other.exitCode).toBeNull();
  });

  it("is stopped again when the app started it and it is newer", async () => {
    // An update replaced the binary under an app that is open.
    vi.stubEnv("KANZ_FAKE_VERSION", "99.10.0");
    await expect(ensure()).rejects.toThrow(/Kanz 99\.10\.0 has your budget.*open Kanz again/);
    expect(readServerInfo(options.data)).toBeNull();
    expect(existsSync(join(options.data, "kanz.lock"))).toBe(false);
    expect(existsSync(options.record)).toBe(false);
  });

  it("is not stopped when its pid is another program here", async () => {
    // As from a container with pids of its own: what answers and the file agree on the number.
    const other = spawn("sleep", ["60"]);
    others.push(other);
    const answering = createServer((_request, response) => {
      response.end(JSON.stringify({ app: "kanz", version: "0.0.9", pid: other.pid }));
    });
    await new Promise<void>((ready) => answering.listen(0, "127.0.0.1", ready));
    try {
      const { port } = answering.address() as AddressInfo;
      const info = { pid: other.pid, url: `http://127.0.0.1:${port}`, token: "t" };
      writeFileSync(
        join(options.data, "server.json"),
        JSON.stringify({ ...info, version: "0.0.9" }),
      );
      writeFileSync(join(options.data, "kanz.lock"), "");
      await expect(ensure()).rejects.toThrow("cannot be stopped from here");
      expect(other.signalCode).toBeNull();
      expect(alive(other.pid as number)).toBe(true);
    } finally {
      answering.close();
    }
  });

  it("ends as one new server when several notice it at once", async () => {
    const old = serveApart("0.0.9");
    await served(old);
    const all = await Promise.all(
      [1, 2, 3, 4].map((app) =>
        ensure({ log: join(root, `app${app}/log`), record: join(root, `app${app}/record`) }),
      ),
    );
    expect(new Set(all.map((server) => server.info.pid)).size).toBe(1);
    expect(all.filter((server) => server.owned)).toHaveLength(1);
    expect(all[0]?.info.version).toBe(version);
    expect(old.exitCode).toBe(0);
  });
});

describe("the service", () => {
  const service = (does: string) =>
    writeFileSync(join(options.data, "service.json"), JSON.stringify({ does }));
  /** It is no child of the test, so it is stopped by its number. */
  const stopService = async () => {
    const info = readServerInfo(options.data);
    if (!info) return;
    process.kill(info.pid);
    await expect.poll(() => alive(info.pid)).toBe(false);
  };

  it("is started when nothing runs, and closing the app leaves it running", async () => {
    service("starts");
    try {
      const server = await ensure();
      expect(server.owned).toBe(false);
      await server.stop();
      expect(await healthy(server.info)).toBe(true);
      // Nor is it the app's own at the next launch.
      const next = await ensure();
      expect(next.info).toEqual(server.info);
      expect(next.owned).toBe(false);
    } finally {
      await stopService();
    }
  });

  it("is started again when it is older, and is not the app's own then", async () => {
    const old = serveApart("0.0.9");
    await expect.poll(() => readServerInfo(options.data)?.pid, { timeout: 5000 }).toBe(old.pid);
    service("starts");
    try {
      const server = await ensure();
      expect(old.exitCode).toBe(0);
      expect(server.info.version).toBe(version);
      expect(server.owned).toBe(false);
      await server.stop();
      expect(await healthy(server.info)).toBe(true);
    } finally {
      await stopService();
    }
  });

  it("does not keep the budget closed when it never answers", async () => {
    service("silent");
    const server = await ensure({ serviceMs: 100 });
    expect(server.owned).toBe(true);
  });

  it("says why when it is refused", async () => {
    service("refuses");
    await expect(ensure()).rejects.toThrow("It was refused. Do this.");
  });
});

describe("server.json", () => {
  const write = (info: unknown) =>
    writeFileSync(
      join(options.data, "server.json"),
      typeof info === "string" ? info : JSON.stringify(info),
    );

  it("counts only when it is whole", () => {
    for (const text of ["", '{"pid": 1', "null", '{"pid": 1, "url": "u", "token": ""}']) {
      write(text);
      expect(readServerInfo(options.data)).toBeNull();
    }
  });

  it("counts for nothing in a copy of the folder", async () => {
    const first = await ensure();
    const copy = join(root, "copy");
    cpSync(options.data, copy, { recursive: true });
    // The stand-in has its number in the lock, where the real one has none.
    rmSync(join(copy, "kanz.lock"));
    const app = { data: copy, record: join(root, "copy.record") };
    expect(readServerInfo(copy)).toBeNull();
    const own = await ensure(app);
    expect(own.owned).toBe(true);
    expect(own.info.pid).not.toBe(first.info.pid);
    await own.stop();
    expect(await healthy(first.info)).toBe(true);

    // The first one is from before the file said its folder.
    const { folder: _, ...before } = first.info;
    writeFileSync(join(copy, "server.json"), JSON.stringify(before));
    writeFileSync(join(options.data, "server.json"), JSON.stringify(before));
    expect((await ensure(app)).info.pid).not.toBe(first.info.pid);
    expect((await ensure()).info.pid).toBe(first.info.pid);
  });

  it("is not believed when its process is gone or something else answers there", async () => {
    const running = await ensure();
    expect(await healthy({ ...running.info, pid: 2 ** 22 + 1 })).toBe(false);
    expect(await healthy({ ...running.info, pid: process.pid })).toBe(false);
    expect(await healthy({ ...running.info, url: `${running.info.url}/v1` })).toBe(false);
    expect(await healthy({ ...running.info, url: "nonsense" })).toBe(false);
  });
});

describe("a server that does not start", () => {
  it("is reported in its own words", async () => {
    writeFileSync(join(options.data, "broken"), "");
    await expect(ensure()).rejects.toThrow("broken on purpose");
    await expect(ensure({ binary: join(root, "missing") })).rejects.toThrow("No such file");
  });

  it("is given up on when it never answers", async () => {
    const silent = script("silent", "exec sleep 60");
    await expect(ensure({ binary: silent, startMs: 200 })).rejects.toThrow("did not answer");
  });

  it("is given up on when another holds the directory and never answers", async () => {
    const refused = script("refused", "echo 'held by pid 1' >&2; exit 3");
    await expect(ensure({ binary: refused, startMs: 200 })).rejects.toThrow("held by pid 1");
  });
});
