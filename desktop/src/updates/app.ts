/**
 * The updater in the app: what `updater.ts` needs of Electron. `main.ts` imports it once the window
 * shows, so that opening the app does not wait for it.
 */
import { homedir } from "node:os";
import { join } from "node:path";
import { app, powerMonitor, session } from "electron";
import { AppImageUpdater, DebUpdater } from "electron-updater";
import { getAppCacheDir } from "electron-updater/out/AppAdapter.js";
import {
  ElectronHttpExecutor,
  NET_SESSION_NAME,
} from "electron-updater/out/electronHttpExecutor.js";
import { replaceAppImage } from "./appimage.ts";
import { bringCommand } from "./command.ts";
import { installDeb } from "./deb.ts";
import { relaunch } from "./relaunch.ts";
import { installKind, relaunchEnv } from "./releases.ts";
import { SETTINGS_FILE } from "./settings.ts";
import {
  allowedUrl,
  engineApp,
  feedFrom,
  GITHUB,
  observeInstall,
  prepare,
  Updater,
} from "./updater.ts";

export interface Updates {
  readonly updater: Updater;
  /** Called when the app has nothing left to do: starts the new version if one was installed. */
  quit(): void;
}

export function startUpdates(): Updates {
  const version = app.getVersion();
  const userData = app.getPath("userData");
  const kind = installKind(
    observeInstall({
      env: process.env,
      packaged: app.isPackaged,
      resources: process.resourcesPath,
      version,
    }),
  );
  let feed = GITHUB;
  try {
    feed = feedFrom(process.env);
  } catch {
    // The updater says why it is unsupported.
  }
  // electron-updater's own session: a request, a redirect included, goes only to `https` or to the
  // test feed. The page's session reaches nothing at all.
  const net = session.fromPartition(NET_SESSION_NAME, { cache: false });
  net.webRequest.onBeforeRequest((details, callback) => {
    callback({ cancel: !allowedUrl(details.url, feed) });
  });

  /** The program to start once this app has quit: the new AppImage, or the .deb's same path. */
  let next: string | null = null;
  const cache = getAppCacheDir();
  const updater = new Updater({
    version,
    arch: process.arch,
    env: process.env,
    settingsFile: join(userData, SETTINGS_FILE),
    logFile: join(userData, "updates.log"),
    unsupported: kind.kind === "unsupported" ? kind.reason : null,
    cache,
    packageType: kind.kind === "deb" ? "deb" : "AppImage",
    engine: () => {
      const adapter = engineApp({ version, userData, cache });
      const engine =
        kind.kind === "deb" ? new DebUpdater(null, adapter) : new AppImageUpdater(null, adapter);
      return prepare(engine, new ElectronHttpExecutor());
    },
    fetch: (url, init) => net.fetch(url, init),
    install: async (update) => {
      if (kind.kind === "appimage") {
        next = replaceAppImage(update.file, kind.file);
        app.quit();
        return { outcome: "relaunch" };
      }
      if (kind.kind !== "deb") return { outcome: "failed", message: "nothing to install" };
      const done = await installDeb(update, { uid: process.getuid?.() ?? -1 });
      if (done.outcome === "relaunch") {
        next = process.execPath;
        app.quit();
      }
      return done;
    },
  });

  if (kind.kind === "appimage" && !updater.settings().forcedOff) {
    const command = join(homedir(), ".local/bin/kanz");
    void bringCommand(command, join(process.resourcesPath, "bin/kanz"), version);
  }
  powerMonitor.on("resume", () => updater.resumed());
  updater.start();

  return {
    updater,
    quit() {
      updater.stop();
      if (next === null) return;
      // The same arguments, on the new version. Not `app.relaunch` (relaunch.ts).
      relaunch({
        pid: process.pid,
        execPath: next,
        args: process.argv.slice(1),
        env: relaunchEnv(kind),
      });
    },
  };
}
