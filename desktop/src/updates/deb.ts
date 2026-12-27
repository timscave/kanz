/**
 * Installing a .deb update (docs/architecture/updates.md, "The .deb and pkexec"). electron-updater's
 * `DebUpdater` checks and downloads; this installs, with one command and never through a shell:
 *
 *     pkexec --disable-internal-agent /usr/bin/apt-get install -y <file>
 *
 * The file is first copied into a folder that only this user can write, and its sha512 is checked
 * there against the manifest's: what `apt-get` reads as root is what was checked.
 */
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { chmod, copyFile, lstat, mkdtemp, realpath, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import type { Downloaded, InstallOutcome } from "./updater.ts";

export const PKEXEC = "/usr/bin/pkexec";
export const APT_GET = "/usr/bin/apt-get";

/** pkexec's exit when the user dismissed the password dialog. */
export const DISMISSED = 126;
/** pkexec's exit when the user is not authorized, or no authentication agent answers. */
export const NOT_AUTHORIZED = 127;

/** Keep no more of `apt-get`'s stderr than this: only its last line is shown. */
const STDERR_LIMIT = 64 * 1024;

/** The release's page on GitHub, where the .deb can be downloaded by hand. */
export const releasePage = (tag: string): string =>
  `https://github.com/timscave/kanz/releases/tag/${encodeURIComponent(tag)}`;

export interface DebOptions {
  /** `process.getuid()`: who may own the file and its folders. */
  readonly uid: number;
  /** Whether the app runs as root (a container): `apt-get` then runs directly. `uid === 0`. */
  readonly root?: boolean;
  /** The folder the private copy is made in: `os.tmpdir()`. */
  readonly scratch?: string;
  /** Stand-ins for the tests. */
  readonly pkexec?: string;
  readonly aptGet?: string;
}

/** The file's sha512, base64, as electron-updater's manifests have it. */
export function sha512Of(file: string): Promise<string> {
  return new Promise((done, fail) => {
    const hash = createHash("sha512");
    createReadStream(file)
      .on("error", fail)
      .on("data", (chunk) => hash.update(chunk))
      .on("end", () => done(hash.digest("base64")));
  });
}

const STICKY = 0o1000;
const GROUP_OR_OTHERS_WRITE = 0o022;

/**
 * Why another user could change `file` or its folders, or null when only `uid` (and root) can.
 * Each folder up to `/` is owned by `uid` or root, and no one else can write it unless it is
 * sticky (`/tmp`), where no one else can rename what is ours. `file` is absolute and real.
 */
export async function unsafePlace(file: string, uid: number): Promise<string | null> {
  const stat = await lstat(file);
  if (!stat.isFile()) return `${file} is not a plain file`;
  if (stat.uid !== uid || (stat.mode & GROUP_OR_OTHERS_WRITE) !== 0) {
    return `${file} can be changed by another user`;
  }
  for (let folder = dirname(file); ; folder = dirname(folder)) {
    const at = await lstat(folder);
    const owned = at.uid === uid || at.uid === 0;
    const shared = (at.mode & GROUP_OR_OTHERS_WRITE) !== 0 && (at.mode & STICKY) === 0;
    if (!at.isDirectory() || !owned || shared) return `${folder} can be changed by another user`;
    if (folder === dirname(folder)) return null;
  }
}

const asRoot = (options: DebOptions): boolean => options.root ?? options.uid === 0;

/** The one command, as a program and its arguments: no shell. */
export function command(
  file: string,
  options: DebOptions,
): { readonly program: string; readonly args: readonly string[] } {
  const aptGet = options.aptGet ?? APT_GET;
  const install = ["install", "-y", file];
  if (asRoot(options)) return { program: aptGet, args: install };
  return {
    program: options.pkexec ?? PKEXEC,
    args: ["--disable-internal-agent", aptGet, ...install],
  };
}

interface Exit {
  readonly code: number | null;
  readonly stderr: string;
}

function run(program: string, args: readonly string[]): Promise<Exit> {
  return new Promise((done, fail) => {
    const child = spawn(program, args, {
      shell: false,
      stdio: ["ignore", "ignore", "pipe"],
      // pkexec gives apt-get an environment of its own; as root, this is it.
      env: { ...process.env, DEBIAN_FRONTEND: "noninteractive" },
    });
    let stderr = "";
    child.stderr.setEncoding("utf8");
    child.stderr.on("data", (chunk: string) => {
      stderr = (stderr + chunk).slice(-STDERR_LIMIT);
    });
    child.on("error", fail);
    child.on("close", (code) => done({ code, stderr }));
  });
}

/** The last line that says something. */
export function lastLine(text: string): string | null {
  const lines = text.split("\n").map((line) => line.trim());
  return lines.findLast((line) => line !== "") ?? null;
}

/**
 * Installs `update` and says what came of it: `relaunch` when `apt-get` installed it, `cancelled`
 * when the user dismissed the password dialog (nothing else is run), and `failed` otherwise.
 */
export async function installDeb(update: Downloaded, options: DebOptions): Promise<InstallOutcome> {
  let folder: string | null = null;
  try {
    // Real paths, as checked: `mkdtemp` makes the folder 0700.
    folder = await mkdtemp(join(await realpath(options.scratch ?? tmpdir()), "kanz-update-"));
    const file = join(folder, basename(update.file));
    await copyFile(update.file, file);
    // The copy takes the download's mode, which a umask of 002 leaves writable by the group.
    await chmod(file, 0o600);
    const unsafe = await unsafePlace(file, options.uid);
    if (unsafe !== null) return { outcome: "failed", message: `Not installed: ${unsafe}` };
    if ((await sha512Of(file)) !== update.sha512) {
      return {
        outcome: "failed",
        message: "Not installed: the downloaded file no longer matches its sha512",
      };
    }
    const { program, args } = command(file, options);
    let exit: Exit;
    try {
      exit = await run(program, args);
    } catch (error) {
      const why = error instanceof Error ? error.message : String(error);
      return { outcome: "failed", message: `Could not start ${basename(program)}: ${why}` };
    }
    if (exit.code === 0) return { outcome: "relaunch" };
    // Through pkexec, 126 and 127 are its own; as root, they would be apt-get's.
    if (!asRoot(options)) {
      if (exit.code === DISMISSED) return { outcome: "cancelled" };
      if (exit.code === NOT_AUTHORIZED) {
        return {
          outcome: "failed",
          message: "Could not get permission to install",
          releasePage: releasePage(update.tag),
        };
      }
    }
    return {
      outcome: "failed",
      message:
        lastLine(exit.stderr) ??
        `apt-get failed (${exit.code === null ? "stopped by a signal" : `exit ${exit.code}`})`,
    };
  } catch (error) {
    return { outcome: "failed", message: error instanceof Error ? error.message : String(error) };
  } finally {
    if (folder !== null) await rm(folder, { recursive: true, force: true });
  }
}
