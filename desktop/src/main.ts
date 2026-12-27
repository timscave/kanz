/** The Electron main process: one window onto the server of this data directory. */
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  app,
  BrowserWindow,
  dialog,
  Menu,
  protocol,
  screen,
  session,
  shell,
  WebContentsView,
} from "electron";
import { Connection, type State } from "./connection.ts";
import { menu } from "./menu.ts";
import { dataDir, type Install, pageDir, serverBinary, windowIcon } from "./paths.ts";
import { APP_URL, handle, isApp } from "./protocol.ts";
import { ensureServer, healthy } from "./server.ts";
import { RETRY_URL, statusPage } from "./status-page.ts";
import type { Updates } from "./updates/app.ts";
import { isReleasePage } from "./updates/routes.ts";
import { restore } from "./window-state.ts";

const CHECK_EVERY = 2000;
/** A page slower than this is shown before it has drawn anything. */
const SHOW_ANYWAY = 3000;
/** A page that crashes again this soon is not loaded again by itself. */
const CRASHED_AGAIN = 10_000;

const install: Install = {
  packaged: app.isPackaged,
  resources: process.resourcesPath,
  app: app.getAppPath(),
};

let window: BrowserWindow | null = null;
let cover: WebContentsView | null = null;
let crashedAt = 0;
let crashed = false;
let quitting = false;

/** The updater, which is loaded once the window shows. */
let updates: Updates | null = null;
const updater = Promise.withResolvers<Updates["updater"]>();
updater.promise.catch(() => {});

const userFile = (name: string) => join(app.getPath("userData"), name);

const connection = new Connection({
  connect: async () =>
    ensureServer({
      binary: serverBinary(process.env, install),
      version: app.getVersion(),
      data: dataDir(process.env),
      log: userFile("serve.log"),
      record: userFile("server-record"),
    }),
  healthy,
  changed: render,
});

function stretch(): void {
  if (!cover || !window) return;
  const [width = 0, height = 0] = window.getContentSize();
  cover.setBounds({ x: 0, y: 0, width, height });
}

/** Lays a status page over the app's page, which keeps what was typed on it. */
function show(title: string, message: string): void {
  if (!window) return;
  if (!cover) {
    cover = new WebContentsView({ webPreferences: { sandbox: true, spellcheck: false } });
    cover.setBackgroundColor("#ffffff");
    window.contentView.addChildView(cover);
    stretch();
  }
  void cover.webContents.loadURL(statusPage(title, message)).catch(() => {});
  cover.webContents.focus();
  window.show();
}

function uncover(): void {
  if (!cover || !window) return;
  window.contentView.removeChildView(cover);
  cover.webContents.close();
  cover = null;
  window.webContents.focus();
}

function tryAgain(): void {
  if (crashed) {
    crashed = false;
    uncover();
    window?.webContents.reload();
  }
  connection.retry();
}

function render(state: State): void {
  if (state.kind === "failed") {
    console.error(`kanz-desktop: ${state.message}`);
    show("Your budget could not be opened", state.message);
  } else if (state.kind === "connected" && !crashed) {
    uncover();
  }
}

function savedState(): unknown {
  try {
    return JSON.parse(readFileSync(userFile("window.json"), "utf8"));
  } catch {
    return null;
  }
}

function saveState(of: BrowserWindow): void {
  try {
    const state = { ...of.getNormalBounds(), maximized: of.isMaximized() };
    writeFileSync(userFile("window.json"), JSON.stringify(state));
  } catch (error) {
    console.error(`kanz-desktop: the window's place was not saved: ${error}`);
  }
}

async function loadUpdates(): Promise<void> {
  try {
    const { startUpdates } = await import("./updates/app.ts");
    updates ??= startUpdates();
    updater.resolve(updates.updater);
  } catch (error) {
    // The budget opens without it.
    console.error(`kanz-desktop: the updater did not start: ${error}`);
    updater.reject(error);
  }
}

function createWindow(): void {
  const { maximized, ...bounds } = restore(
    savedState(),
    screen.getAllDisplays().map((display) => display.workArea),
  );
  const created = new BrowserWindow({
    ...bounds,
    title: "Kanz",
    icon: windowIcon(install),
    backgroundColor: "#ffffff",
    show: false,
    webPreferences: {
      contextIsolation: true,
      sandbox: true,
      nodeIntegration: false,
      // It would download its dictionaries.
      spellcheck: false,
    },
  });
  window = created;
  created.setMenuBarVisibility(false);

  const fallback = setTimeout(() => created.show(), SHOW_ANYWAY);
  created.once("ready-to-show", () => created.show());
  created.once("show", () => {
    clearTimeout(fallback);
    // Not before: it would show the window.
    if (maximized) created.maximize();
    void loadUpdates();
  });
  created.on("page-title-updated", (event) => event.preventDefault());
  created.on("resize", stretch);
  created.on("close", () => saveState(created));
  created.on("closed", () => {
    clearTimeout(fallback);
    window = null;
    cover = null;
  });
  created.webContents.on("render-process-gone", () => {
    if (quitting) return;
    const again = Date.now() - crashedAt < CRASHED_AGAIN;
    crashedAt = Date.now();
    if (!again) return created.webContents.reload();
    crashed = true;
    show("The window stopped working", "Your budget is safe. Everything you saved is kept.");
  });
  // The page asks for its data at once, and those requests wait for the server.
  void created.loadURL(APP_URL).catch(() => {});
}

/**
 * Holds for every page there is: it stays on `kanz://app`, reaches nothing else and asks nothing. Only
 * the page of a release opens, in the browser.
 */
function confine(): void {
  app.on("web-contents-created", (_event, contents) => {
    contents.setWindowOpenHandler(({ url }) => {
      if (isReleasePage(url)) void shell.openExternal(url);
      return { action: "deny" };
    });
    contents.on("will-navigate", (event) => {
      const covering = contents === cover?.webContents;
      if (!covering && isApp(event.url)) return;
      event.preventDefault();
      if (covering && event.url === RETRY_URL) setImmediate(tryAgain);
    });
  });
  const urls = ["http://*/*", "https://*/*", "ws://*/*", "wss://*/*", "file:///*"];
  session.defaultSession.webRequest.onBeforeRequest({ urls }, (_details, callback) =>
    callback({ cancel: true }),
  );
  const allowed = (permission: string) => permission === "clipboard-sanitized-write";
  session.defaultSession.setPermissionRequestHandler((_contents, permission, callback) =>
    callback(allowed(permission)),
  );
  session.defaultSession.setPermissionCheckHandler((_contents, permission) => allowed(permission));
}

let choosing: Promise<string | null> | undefined;

/**
 * Asks for the file of a main server. The page gets its path and the server reads it. One dialog at a
 * time: who asks again meanwhile gets what that one gives.
 */
function chooseFile(): Promise<string | null> {
  const ask = async () => {
    if (!window) return null;
    const { canceled, filePaths } = await dialog.showOpenDialog(window, {
      title: "Choose the file from the main server",
      properties: ["openFile"],
      filters: [
        { name: "Kanz", extensions: ["kanz"] },
        { name: "All files", extensions: ["*"] },
      ],
    });
    return canceled ? null : (filePaths[0] ?? null);
  };
  choosing ??= ask().finally(() => {
    choosing = undefined;
  });
  return choosing;
}

/** An export is a download of the page's, and Electron asks where to keep it. */
function serveDownloads(): void {
  session.defaultSession.on("will-download", (_event, item) => {
    item.setSaveDialogOptions({
      title: "Save",
      defaultPath: join(app.getPath("downloads"), item.getFilename()),
    });
  });
}

function start(): void {
  protocol.registerSchemesAsPrivileged([
    {
      scheme: "kanz",
      privileges: {
        standard: true,
        secure: true,
        supportFetchAPI: true,
        stream: true,
        codeCache: true,
      },
    },
  ]);
  // Before Electron is ready: the two start side by side.
  connection.start();

  app.on("second-instance", () => {
    if (!window) return;
    if (window.isMinimized()) window.restore();
    window.show();
    window.focus();
  });
  app.on("window-all-closed", () => app.quit());
  app.on("will-quit", (event) => {
    event.preventDefault();
    if (quitting) return;
    quitting = true;
    // A launch from here on is a new app and not a nudge to this closing one.
    app.releaseSingleInstanceLock();
    void connection.close().finally(() => {
      updates?.quit();
      app.exit(0);
    });
  });
  for (const signal of ["SIGINT", "SIGTERM"] as const) process.on(signal, () => app.quit());

  void app.whenReady().then(() => {
    protocol.handle("kanz", (request) =>
      handle(request, {
        root: pageDir(process.env, install),
        server: () => connection.server(),
        unreachable: () => void connection.check(),
        chooseFile,
        version: app.getVersion(),
        updates: () => updater.promise,
      }),
    );
    confine();
    serveDownloads();
    Menu.setApplicationMenu(Menu.buildFromTemplate(menu(!app.isPackaged)));
    createWindow();
    render(connection.state);
    setInterval(() => void connection.check(), CHECK_EVERY);
  });
}

if (app.requestSingleInstanceLock()) start();
else app.quit();
