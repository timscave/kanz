/**
 * Starting the new version after Restart to update, once this app has quit. Not `app.relaunch`:
 * on Linux Electron makes its relauncher with `PR_SET_NO_NEW_PRIVS`, and what it starts has it
 * too. A setuid program then gets nothing from its bit. The new AppImage could not mount itself
 * (`fusermount`), so the app closed and never came back; a new .deb app could not ask for its next
 * update (`pkexec`).
 *
 * This starts it from the app's own process instead, as a detached `bash` that waits for the app to
 * end (as the relauncher does) and then becomes the new app, with the arguments and the
 * environment this one has (and what `options.env` adds), and none of its file descriptors: a socket this app listens on (a
 * debugging port) or the AppImage's keepalive pipe would otherwise be held by the new app, which
 * could then neither listen there nor let the old image unmount.
 */
import { spawn } from "node:child_process";

/** How long the new app waits for this one to end, in tenths of a second. */
export const WAIT_TICKS = 100;

/**
 * Run by `bash` (the app needs it already), as `dash` cannot close a descriptor above 9. `$0` is
 * the pid to wait for, `$1` the number of tenths of a second to wait at most (a process
 * that is gone but not yet reaped still answers `kill -0`), and the rest is the program and its
 * arguments, which reach it as they are: nothing here is interpolated into the script.
 */
const SCRIPT = `for fd in /proc/self/fd/*; do
  fd=\${fd##*/}; [ "$fd" -gt 2 ] && eval "exec $fd>&-"
done
n=0
while [ "$n" -lt "$1" ] && kill -0 "$0" 2>/dev/null; do n=$((n + 1)); sleep 0.1; done
shift
exec "$@"`;

export interface Relaunch {
  /** The process to wait for: this app. */
  readonly pid: number;
  /** The new app's executable: the new AppImage, or the .deb's Electron binary. */
  readonly execPath: string;
  /** Its arguments: this app's own. */
  readonly args: readonly string[];
  /** Added to this app's environment, which it otherwise has as it is. */
  readonly env?: Readonly<Record<string, string>>;
  readonly ticks?: number;
}

/** The program, arguments and environment that start the new app once `pid` has ended. */
export function relaunchCommand(options: Relaunch): {
  program: string;
  args: string[];
  env: NodeJS.ProcessEnv;
} {
  const ticks = options.ticks ?? WAIT_TICKS;
  return {
    program: "/bin/bash",
    args: ["-c", SCRIPT, String(options.pid), String(ticks), options.execPath, ...options.args],
    env: { ...process.env, ...options.env },
  };
}

/** Starts it, and lets go of it: it outlives this process. */
export function relaunch(options: Relaunch): void {
  const { program, args, env } = relaunchCommand(options);
  const child = spawn(program, args, { detached: true, stdio: "ignore", env });
  child.once("error", (error) => {
    console.error(`kanz-desktop: the new version did not start: ${error.message}`);
  });
  child.unref();
}
