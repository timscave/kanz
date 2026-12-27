/**
 * Finding the `kanz serve` of a data directory, or starting one. The contract is in
 * docs/architecture/server.md.
 */
import { type ChildProcess, execFile, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import {
  closeSync,
  existsSync,
  mkdirSync,
  openSync,
  readdirSync,
  readFileSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { get } from "node:http";
import { dirname, join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { compareVersions } from "./version.ts";

export interface ServerInfo {
  readonly pid: number;
  readonly url: string;
  readonly token: string;
  readonly version: string;
  /** The data directory it has, as the system knows it. A server from before this says nothing. */
  readonly folder?: string;
}

export interface Server {
  readonly info: ServerInfo;
  /** Whether this app started it, and so stops it. */
  readonly owned: boolean;
  /** Calls `listener` with the server's last words when it ends, if this process started it. */
  onExit(listener: (said: string) => void): void;
  /** Whether its process is no longer there. */
  gone(): boolean;
  /** Stops an owned server and waits for it to end. Leaves any other alone. */
  stop(): Promise<void>;
}

export interface Options {
  readonly binary: string;
  /** The app's own. An older server is replaced, and a newer one is left alone. */
  readonly version: string;
  readonly data: string;
  /** Where a started server's stderr goes. */
  readonly log: string;
  /**
   * Holds the hash of the last started server's token, so that a server left behind by an app that
   * was killed is known as the app's own and stopped by the next one.
   */
  readonly record: string;
  readonly startMs?: number;
  readonly stopMs?: number;
  /** How long the service may take to answer before the app starts a server of its own. */
  readonly serviceMs?: number;
}

const START_MS = 30_000;
const STOP_MS = 5_000;
const SERVICE_MS = 10_000;
/** With the restart of an old one, which may take its time to stop. */
const BRING_MS = 60_000;
const POLL_MS = 15;
/** `kanz serve` found another server on the data directory. */
const ALREADY_SERVED = 3;

/** A folder by its device and its number there: a copy of it has another one. */
function known(folder: string): string {
  const { dev, ino } = statSync(folder, { bigint: true });
  return `${dev}:${ino}`;
}

/** The server that `server.json` names. A copy of the folder of a server has the file too: null then. */
export function readServerInfo(data: string): ServerInfo | null {
  try {
    const info = JSON.parse(readFileSync(join(data, "server.json"), "utf8")) as ServerInfo;
    const complete =
      Number.isInteger(info.pid) &&
      info.pid > 0 &&
      typeof info.url === "string" &&
      typeof info.token === "string" &&
      info.token !== "" &&
      typeof info.version === "string";
    return complete && (info.folder === undefined || info.folder === known(data)) ? info : null;
  } catch {
    return null;
  }
}

export function alive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    // Another user's process, which is alive.
    return (error as NodeJS.ErrnoException).code === "EPERM";
  }
}

/** Whether the server of this address answers there. Another one may have its port by now. */
export async function healthy(info: ServerInfo, timeoutMs = 2000): Promise<boolean> {
  if (!alive(info.pid)) return false;
  return new Promise((resolve) => {
    const no = () => resolve(false);
    try {
      get(`${info.url}/health`, { signal: AbortSignal.timeout(timeoutMs) }, (response) => {
        let text = "";
        response.setEncoding("utf8");
        response.on("data", (chunk: string) => {
          text += chunk;
        });
        response.on("error", no);
        response.on("end", () => {
          try {
            const { app, pid } = JSON.parse(text);
            resolve(response.statusCode === 200 && app === "kanz" && pid === info.pid);
          } catch {
            no();
          }
        });
      }).on("error", no);
    } catch {
      no();
    }
  });
}

const hash = (token: string) => createHash("sha256").update(token).digest("hex");

function read(path: string): string {
  try {
    return readFileSync(path, "utf8").trim();
  } catch {
    return "";
  }
}

/**
 * Whether the process has the lock file of the data directory open, as every server does. In a
 * container a server may have another pid than the one it is known by here.
 */
function hasOpen(data: string, pid: number): boolean {
  try {
    const lock = statSync(join(data, "kanz.lock"), { bigint: true });
    const files = `/proc/${pid}/fd`;
    return readdirSync(files).some((name) => {
      // One that was closed in the meantime is not there.
      const file = statSync(join(files, name), { bigint: true, throwIfNoEntry: false });
      return file?.dev === lock.dev && file.ino === lock.ino;
    });
  } catch {
    return false;
  }
}

/** Asks a server to stop, and ends it by force when it takes too long. */
async function end(info: ServerInfo, data: string, stopMs: number): Promise<void> {
  // Asked first: once the server is gone its pid may belong to another program.
  if (!(await healthy(info)) || !hasOpen(data, info.pid)) return;
  try {
    process.kill(info.pid, "SIGTERM");
    const deadline = Date.now() + stopMs;
    while (alive(info.pid) && Date.now() < deadline) await sleep(POLL_MS);
    if (alive(info.pid)) process.kill(info.pid, "SIGKILL");
  } catch {
    // It ended between the question and the signal.
  }
}

/** What the binary refused with `--json`, as a person reads it. */
function inWords(said: string): string {
  try {
    const { message, next } = JSON.parse(said);
    return [message, next].filter(Boolean).join(" ");
  } catch {
    return said.trim();
  }
}

/**
 * Has the service of `kanz service install` serve this data directory, in the version of the binary or
 * a newer one. False when there is none, when it cannot start, or when another server has the
 * directory. Only the binary knows systemd.
 */
async function bringService({ binary, data }: Options): Promise<boolean> {
  if (!existsSync(join(data, "service.json"))) return false;
  return new Promise((resolve, reject) => {
    const args = ["service", "bring", "--json", "--data-dir", data];
    execFile(binary, args, { timeout: BRING_MS }, (error, said, why) => {
      if (error) {
        const reason = inWords(why) || error.message;
        return reject(new Error(`The service of Kanz cannot be used.\n${reason}`));
      }
      try {
        resolve(JSON.parse(said).service === true);
      } catch {
        resolve(false);
      }
    });
  });
}

/** Waits for the service to answer, and gives up after a while. */
async function serviceAnswers({ data, serviceMs = SERVICE_MS }: Options): Promise<void> {
  const deadline = Date.now() + serviceMs;
  while (Date.now() < deadline) {
    const info = readServerInfo(data);
    if (info && (await healthy(info))) return;
    await sleep(POLL_MS);
  }
}

/**
 * Makes way for a server of this version: the only place where a server that something else started is
 * stopped. `ensureServer` then starts the new one, or finds the one that another program started in
 * the meantime. The service is started again by systemd, and is the new one itself: true then.
 */
async function replace(old: ServerInfo, options: Options, stopMs: number): Promise<boolean> {
  if (await bringService(options)) return true;
  await end(old, options.data, stopMs);
  if (await healthy(old)) {
    throw new Error(
      `The older Kanz ${old.version} has your budget, and it cannot be stopped from here. Stop it where it runs, such as in its container. Then try again.`,
    );
  }
  return false;
}

const newer = (server: string, app: string) =>
  `Kanz ${server} has your budget, and this window is the older ${app}. Close it and open Kanz again. If this page comes back, install the newest Kanz.`;

const lastWords = (log: string) => read(log).slice(-2000);

function found(info: ServerInfo, owned: boolean, data: string, stopMs: number): Server {
  return {
    info,
    owned,
    onExit: () => {},
    gone: () => !alive(info.pid),
    async stop() {
      if (owned) await end(info, data, stopMs);
    },
  };
}

interface Child {
  readonly process: ChildProcess;
  readonly ended: Promise<void>;
  over: boolean;
  failure?: string;
}

/**
 * Closes what the server would inherit, then becomes the server, with the same pid. Chromium leaves
 * its pipes and sockets open to a new process, and a server that outlives an app that was killed
 * would hold them, so the app's helper processes would never see it go.
 */
const LAUNCH = `for fd in /proc/self/fd/*; do
  fd=\${fd##*/}; [ "$fd" -gt 2 ] && eval "exec $fd>&-"
done
exec "$0" "$@"`;

function launch({ binary, data, log }: Options): Child {
  mkdirSync(dirname(log), { recursive: true });
  const stderr = openSync(log, "w", 0o600);
  const started = spawn("bash", ["-c", LAUNCH, binary, "serve", "--data-dir", data], {
    stdio: ["ignore", "ignore", stderr],
  });
  closeSync(stderr);
  const child: Child = {
    process: started,
    over: false,
    ended: new Promise((resolve) => {
      started.once("exit", () => {
        child.over = true;
        resolve();
      });
      started.once("error", (error) => {
        child.failure = error.message;
        child.over = true;
        resolve();
      });
    }),
  };
  return child;
}

async function terminate(child: Child, stopMs: number): Promise<void> {
  if (child.over) return;
  child.process.kill("SIGTERM");
  const kill = setTimeout(() => child.process.kill("SIGKILL"), stopMs);
  await child.ended;
  clearTimeout(kill);
}

/** The running server of the data directory, or a new one. Throws with a message for a person. */
export async function ensureServer(options: Options): Promise<Server> {
  const startMs = options.startMs ?? START_MS;
  const stopMs = options.stopMs ?? STOP_MS;
  const deadline = Date.now() + startMs;
  let askedService = false;
  /** What an attempt said when another server had the data directory. */
  let held = "";
  for (;;) {
    const running = readServerInfo(options.data);
    const age = running ? compareVersions(running.version, options.version) : 0;
    // One that does not say its folder has to have the lock of this one before it is used.
    const isHere = running?.folder !== undefined || age !== 0;
    if (running && (isHere || hasOpen(options.data, running.pid)) && (await healthy(running))) {
      if (age > 0) throw new Error(newer(running.version, options.version));
      if (age === 0) {
        return found(running, read(options.record) === hash(running.token), options.data, stopMs);
      }
      if (Date.now() > deadline) {
        throw new Error(
          `Kanz ${running.version} has your budget and comes back when it is stopped.`,
        );
      }
      if (await replace(running, options, stopMs)) {
        askedService = true;
        await serviceAnswers(options);
        continue;
      }
    } else if (!askedService) {
      askedService = true;
      if (await bringService(options)) {
        await serviceAnswers(options);
        // When it did not come, the app starts a server of its own: the budget can be used.
        continue;
      }
    }
    const child = launch(options);
    while (!child.over) {
      const info = readServerInfo(options.data);
      if (info && info.pid === child.process.pid && (await healthy(info))) {
        // An update puts another binary under an app that is open.
        if (compareVersions(info.version, options.version) > 0) {
          await terminate(child, stopMs);
          throw new Error(newer(info.version, options.version));
        }
        writeFileSync(options.record, `${hash(info.token)}\n`, { mode: 0o600 });
        return {
          info,
          owned: true,
          onExit: (listener) => void child.ended.then(() => listener(lastWords(options.log))),
          gone: () => child.over,
          stop: () => terminate(child, stopMs),
        };
      }
      if (Date.now() > deadline) {
        await terminate(child, stopMs);
        throw new Error(
          `The server did not answer within ${startMs / 1000} seconds.\n${lastWords(options.log) || held}`,
        );
      }
      await sleep(POLL_MS);
    }
    const said = child.failure ?? lastWords(options.log);
    // The other server is starting or stopping, so its server.json is about to appear or go.
    if (child.process.exitCode !== ALREADY_SERVED || Date.now() > deadline) {
      throw new Error(`The server stopped while starting.\n${said}`);
    }
    held = said;
    await sleep(100);
  }
}
