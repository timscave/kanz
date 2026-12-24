/* What dev.mjs and package.mjs share. */
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { homedir } from "node:os";
import { delimiter, join, resolve } from "node:path";

export const desktop = resolve(import.meta.dirname, "..");
export const root = resolve(desktop, "..");
export const cargoTarget = resolve(root, process.env.CARGO_TARGET_DIR ?? "target");

// rustup's default directory, for shells that do not have it on PATH.
const cargoBin = join(process.env.CARGO_HOME ?? join(homedir(), ".cargo"), "bin");
const PATH = `${process.env.PATH}${delimiter}${cargoBin}`;

/** Runs a command and ends this script when it fails. */
export function run(command, args, { cwd = root, env = {} } = {}) {
  const done = spawnSync(command, args, {
    cwd,
    stdio: "inherit",
    env: { ...process.env, PATH, ...env },
  });
  if (done.error) console.error(`${command}: ${done.error.message}`);
  if (done.status !== 0) process.exit(done.status ?? 1);
}

export function install(dir) {
  if (!existsSync(join(dir, "node_modules"))) run("npm", ["ci"], { cwd: dir });
}
