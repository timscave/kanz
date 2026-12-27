/**
 * The command `kanz` of someone who has the AppImage. An AppImage puts nothing on the PATH, so the guide
 * has them take the command out of it, to `~/.local/bin/kanz`. It would stay behind at each update, so
 * the app brings it to its own version when it starts.
 */
import { execFile } from "node:child_process";
import { lstatSync } from "node:fs";
import { promisify } from "node:util";
import { compareVersions } from "../version.ts";
import { putInPlace } from "./appimage.ts";

const ask = promisify(execFile);

/**
 * Copies `binary` over `command` when that is an older `kanz` of this user, and says whether it did. Any
 * other file, a link, or one that is as new already is left alone.
 */
export async function bringCommand(
  command: string,
  binary: string,
  version: string,
  uid = process.getuid?.(),
): Promise<boolean> {
  try {
    const file = lstatSync(command);
    if (!file.isFile() || file.uid !== uid) return false;
    const { stdout } = await ask(command, ["--version"], { timeout: 5000 });
    const [, has] = /^kanz (\S+)\s*$/.exec(stdout) ?? [];
    if (has === undefined || compareVersions(has, version) >= 0) return false;
    putInPlace(binary, command);
    return true;
  } catch {
    // There is none, or it is not ours to replace.
    return false;
  }
}
