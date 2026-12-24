/** Where the budget's data, the `kanz` binary and the page are. */
import { existsSync } from "node:fs";
import { isAbsolute, join } from "node:path";

type Env = Readonly<Record<string, string | undefined>>;

/** The data directory, by the rule of `kanz serve` (docs/architecture/server.md). */
export function dataDir(env: Env): string {
  if (env.KANZ_DATA_DIR) return env.KANZ_DATA_DIR;
  if (env.XDG_DATA_HOME && isAbsolute(env.XDG_DATA_HOME)) return join(env.XDG_DATA_HOME, "kanz");
  if (env.HOME) return join(env.HOME, ".local/share/kanz");
  throw new Error("Set KANZ_DATA_DIR or HOME: there is nowhere to keep the budget.");
}

export interface Install {
  readonly packaged: boolean;
  /** Electron's `process.resourcesPath`. */
  readonly resources: string;
  /** `desktop/` in a checkout. */
  readonly app: string;
}

export function serverBinary(env: Env, install: Install, exists = existsSync): string {
  if (install.packaged) return join(install.resources, "bin/kanz");
  if (env.KANZ_BINARY) return env.KANZ_BINARY;
  const release = join(install.app, "../target/release/kanz");
  return exists(release) ? release : join(install.app, "../target/debug/kanz");
}

export function pageDir(env: Env, install: Install): string {
  if (install.packaged) return join(install.resources, "ui");
  return env.KANZ_UI || join(install.app, "../ui/dist");
}

export function windowIcon(install: Install): string {
  return install.packaged
    ? join(install.resources, "icon.png")
    : join(install.app, "build/icons/512x512.png");
}
