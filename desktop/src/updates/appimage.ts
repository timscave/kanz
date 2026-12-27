/**
 * Installing an AppImage update: the downloaded file takes the place of `$APPIMAGE`. The app that
 * runs keeps the old file's inode, so it goes on until it starts again.
 */
import { chmodSync, copyFileSync, renameSync, rmSync } from "node:fs";
import { basename, dirname, join } from "node:path";

/** Where the new file goes: its own name if the old name held a version, else the old name. */
export function destinationFor(current: string, downloaded: string): string {
  const name = basename(current);
  const next = basename(downloaded);
  return /\d+\.\d+\.\d+/.test(name) && name !== next ? join(dirname(current), next) : current;
}

/** Copies a program over another in one step, so that nobody sees half a file. */
export function putInPlace(from: string, to: string): void {
  const temporary = join(dirname(to), `.${basename(to)}.part`);
  try {
    copyFileSync(from, temporary);
    chmodSync(temporary, 0o755);
    renameSync(temporary, to);
  } catch (error) {
    rmSync(temporary, { force: true });
    throw error;
  }
}

/**
 * Puts `downloaded` (whose sha512 electron-updater has matched) in the place of `current`, and gives
 * the file to start.
 */
export function replaceAppImage(downloaded: string, current: string): string {
  const destination = destinationFor(current, downloaded);
  putInPlace(downloaded, destination);
  if (destination !== current) rmSync(current, { force: true });
  return destination;
}
