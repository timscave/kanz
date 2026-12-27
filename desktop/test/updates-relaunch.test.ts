/**
 * Starting the new version (`relaunch.ts`): a detached `sh` that waits for the app to end, then
 * becomes the new app with the arguments given, none of them parsed by a shell.
 */
import { type StdioOptions, spawn } from "node:child_process";
import {
  chmodSync,
  closeSync,
  existsSync,
  mkdtempSync,
  openSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { relaunchCommand } from "../src/updates/relaunch.ts";

let dir: string;
let started: string;
let program: string;

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "kanz-relaunch-"));
  started = join(dir, "started");
  // The new app: writes what it was started with, one argument a line.
  program = join(dir, "new app");
  writeFileSync(
    program,
    `#!/bin/sh\nprintf '%s\\n' "$@" >'${started}'\nls /proc/$$/fd >'${started}.fds'\n` +
      `printf '%s' "\${APPIMAGE_EXTRACT_AND_RUN-unset}" >'${started}.env'\n`,
  );
  chmodSync(program, 0o755);
});

afterEach(() => {
  rmSync(dir, { recursive: true, force: true });
});

/** Runs the command like `relaunch` does, and answers when it has ended. */
function run(
  command: ReturnType<typeof relaunchCommand>,
  stdio: StdioOptions = "ignore",
): Promise<void> {
  return new Promise((done, fail) => {
    const child = spawn(command.program, command.args, { stdio, env: command.env });
    child.once("error", fail);
    child.once("close", () => done());
  });
}

const ARGS = ["--no-sandbox", "--remote-debugging-port=9223", "a b", `it's "quoted"`, "$HOME;`id`"];

describe("relaunchCommand", () => {
  it("passes the program and its arguments as they are, never inside the script", () => {
    const { program: sh, args } = relaunchCommand({
      pid: 42,
      execPath: "/opt/My App/kanz-desktop",
      args: ARGS,
    });
    expect(sh).toBe("/bin/bash");
    expect(args[0]).toBe("-c");
    expect(args.slice(2)).toEqual(["42", "100", "/opt/My App/kanz-desktop", ...ARGS]);
    expect(args[1]).not.toContain("kanz-desktop");
    expect(args[1]).not.toContain("quoted");
  });

  it("starts the program with the arguments, with nothing parsed", async () => {
    // No process of that number: nothing to wait for.
    await run(relaunchCommand({ pid: 2 ** 22 + 1, execPath: program, args: ARGS }));
    expect(readFileSync(started, "utf8")).toBe(`${ARGS.join("\n")}\n`);
  });

  it("has the environment this app has, and what it is given besides", () => {
    const plain = relaunchCommand({ pid: 42, execPath: program, args: [] });
    expect(plain.env).toEqual(process.env);
    const given = relaunchCommand({
      pid: 42,
      execPath: program,
      args: [],
      env: { APPIMAGE_EXTRACT_AND_RUN: "1" },
    });
    expect(given.env).toEqual({ ...process.env, APPIMAGE_EXTRACT_AND_RUN: "1" });
  });

  it("starts the program with that environment (an AppImage run with --appimage-extract-and-run)", async () => {
    await run(
      relaunchCommand({
        pid: 2 ** 22 + 1,
        execPath: program,
        args: [],
        env: { APPIMAGE_EXTRACT_AND_RUN: "1" },
      }),
    );
    expect(readFileSync(`${started}.env`, "utf8")).toBe("1");
    await run(relaunchCommand({ pid: 2 ** 22 + 1, execPath: program, args: [] }));
    expect(readFileSync(`${started}.env`, "utf8")).toBe(
      process.env.APPIMAGE_EXTRACT_AND_RUN ?? "unset",
    );
  });

  it("hands on no descriptor of this process", async () => {
    // As the keepalive pipe and the listening socket of an app are: open, and not close-on-exec.
    const leaked = openSync(join(dir, "leaked"), "w");
    try {
      await run(relaunchCommand({ pid: 2 ** 22 + 1, execPath: program, args: [] }), [
        "ignore",
        "ignore",
        "ignore",
        leaked,
      ]);
    } finally {
      closeSync(leaked);
    }
    // Only the one we leaked matters: a shell keeps its own script open on some descriptor.
    const open = readFileSync(`${started}.fds`, "utf8").split("\n").filter(Boolean);
    expect(open).not.toContain("3");
  });

  it("starts nothing before the app has ended", async () => {
    const app = spawn("sleep", ["1"], { stdio: "ignore" });
    const ended = new Promise<number>((done) => app.once("close", () => done(Date.now())));
    const finished = run(relaunchCommand({ pid: app.pid ?? 0, execPath: program, args: [] }));
    await sleep(400);
    expect(existsSync(started)).toBe(false);
    const end = await ended;
    await finished;
    expect(existsSync(started)).toBe(true);
    expect(statSync(started).mtimeMs).toBeGreaterThanOrEqual(end - 5);
  });

  it("does not wait for ever for a process that stays", async () => {
    const stays = spawn("sleep", ["30"], { stdio: "ignore" });
    try {
      const before = Date.now();
      await run(relaunchCommand({ pid: stays.pid ?? 0, execPath: program, args: [], ticks: 3 }));
      expect(existsSync(started)).toBe(true);
      expect(Date.now() - before).toBeLessThan(5000);
    } finally {
      stays.kill();
    }
  });
});
