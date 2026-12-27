/**
 * The setting of the updates: `updates.json` in Electron's profile, `{ "enabled": true }`. It is read
 * before any update code is made, so "off" holds from the start.
 */
import { mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import type { UpdateSettings } from "./types.ts";

export const SETTINGS_FILE = "updates.json";

type Env = Readonly<Record<string, string | undefined>>;

/** Whether the text of the file has updates on. They are, unless it says that they are not. */
export function parseEnabled(text: string | null): boolean {
  try {
    const parsed: unknown = text === null ? null : JSON.parse(text);
    return (parsed as { enabled?: unknown } | null)?.enabled !== false;
  } catch {
    return true;
  }
}

export function readEnabled(file: string): boolean {
  try {
    return parseEnabled(readFileSync(file, "utf8"));
  } catch {
    return true;
  }
}

/** The setting that holds: the one of the file, unless `KANZ_UPDATES=off`, which the tests set. */
export function effective(stored: boolean, env: Env): UpdateSettings {
  const forcedOff = env.KANZ_UPDATES === "off";
  return { enabled: stored && !forcedOff, forcedOff };
}

/** Writes the file whole: to a temporary one beside it, then renamed over it. */
export function writeEnabled(file: string, enabled: boolean): void {
  mkdirSync(dirname(file), { recursive: true });
  const temporary = join(dirname(file), `.${basename(file)}.${process.pid}.tmp`);
  writeFileSync(temporary, `${JSON.stringify({ enabled })}\n`, { mode: 0o600 });
  renameSync(temporary, file);
}
