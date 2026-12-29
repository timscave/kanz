// Lays the app over the mocks: `node scripts/compare.mjs [--scene | --frame] <mock> …`.
//
//   (nothing)  the screen the mock shows, with the sample budget
//   --scene    the same mock made of the shared parts, from the gallery
//   --frame    the screen, with the page area left out
//
// Both are drawn at 1280x800 and scale 1.5 by the same Chromium (`KANZ_CHROMIUM`, or
// /usr/bin/chromium) with the bundled font. `ui/compare/` gets `<mock>.app.png`, `<mock>.mock.png`,
// `<mock>.diff.png` with the pixels that differ in red, and the share of them is printed.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { extname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { chromium } from "playwright-core";
import { build } from "vite";

const UI = fileURLToPath(new URL("..", import.meta.url));
const MOCKS = join(UI, "../docs/design/mocks");
const OUT = join(UI, "compare");
const APP = join(OUT, "app");
const WINDOW = { width: 1280, height: 800 };
const SIDEBAR = 240;

/** The address of the screen of a mock, by its name or the first word of it. */
const SCREENS = {
  home: "/?open=cover-18",
  budget: "/budget/2026-12",
  search: "/budget/2026-12",
  spending: "/spending",
  goals: "/goals",
  reports: "/reports",
  history: "/history",
  account: "/accounts/1",
  loan: "/accounts/75",
  settings: "/settings",
  "settings-cats": "/settings/categories",
  "settings-apps": "/settings/apps",
  first: "/",
  "goals-open": "/goals?open=74",
  "goals-change": "/goals?open=74&change=yes",
  "goals-new": "/goals?open=new",
  "loan-pay": "/accounts/75?open=payment",
  "loan-flexible": "/accounts/370",
  "loan-lent": "/accounts/447",
  "reports-group": "/reports?group=15",
  "reports-cat": "/reports?category=18",
  "reports-income": "/reports?show=income",
  "history-open": "/history?open=667",
  "history-queued": "/history?open=667",
  "spending-open": "/spending?open=502",
  "spending-uncat": "/spending?show=needs_category",
  "account-reconcile": "/accounts/1?open=reconcile",
  "account-differs": "/accounts/1?open=reconcile",
  "settings-connect": "/settings?open=connect",
  "settings-connecting": "/settings?open=connect",
  "settings-disconnect": "/settings?open=disconnect",
  conflicts: "/conflicts",
  "conflicts-open": "/conflicts?open=14",
  "conflicts-several": "/conflicts?open=16",
  "conflicts-only-here": "/conflicts?open=8",
  "conflicts-needs-both": "/conflicts?open=11",
  "conflicts-theirs": "/conflicts?open=14",
  "conflicts-refused": "/conflicts?open=17",
  "conflicts-unreadable": "/conflicts?open=9",
  "conflicts-settled-elsewhere": "/conflicts?open=14",
  "home-conflict": "/?open=conflict-14",
};

/** What comes before the `#`: a budget that was not started, or how the sample follows a main server. */
const BUDGETS = {
  "first-run": "?new",
  "first-run-connect": "?new",
  "settings-copy": "?sync=connected",
  "settings-offline": "?sync=offline-queue",
  "settings-attention": "?sync=revoked&queued=3",
  "settings-disconnect": "?sync=offline-queue",
  "history-queued": "?sync=offline-queue",
  "settings-connect-replace-queue": "?sync=other-budget&queued=3&conflicts=2",
  "conflicts-settled-elsewhere": "?sync=connected&conflicts=7&elsewhere=14",
  "conflicts-empty": "?sync=connected&conflicts=1",
  "home-conflict": "?sync=connected&conflicts=1",
};
const budgetOf = (name) =>
  BUDGETS[name] ?? (name.startsWith("conflicts") ? "?sync=connected&conflicts=7" : "");

const choose = async (page, name, text) => {
  await page.getByRole("combobox", { name, exact: true }).fill(text);
  await page.keyboard.press("Enter");
};
const payMore = (page) => page.getByRole("textbox", { name: "Pay more each month" }).fill("500.00");
const count = (page) => page.getByRole("textbox", { name: "Real balance" }).fill("1\u202f920.00");

const connect = async (page, file) => {
  await page.getByRole("textbox", { name: "The file from the main server" }).fill(file);
  await page.keyboard.press("Enter");
};

/** What a person did to reach the state of a mock. */
const eatingOut = (page) => page.getByRole("button", { name: /^Eating out/ });
/** As with Tab: a browser that is asked to focus a row brings it to the middle first. */
const onEatingOut = (page) => eatingOut(page).evaluate((row) => row.focus({ preventScroll: true }));
const STEPS = {
  search: async (page) => {
    await page.keyboard.press("Control+k");
    await page.keyboard.type("ca");
  },
  "budget-open": (page) => eatingOut(page).click(),
  "budget-assign": async (page) => {
    await onEatingOut(page);
    await page.keyboard.press("a");
    await page.getByRole("textbox", { name: "Amount to assign" }).press("End");
  },
  "budget-move": async (page) => {
    await onEatingOut(page);
    await page.keyboard.press("m");
    await page.getByRole("combobox").fill("Vacation");
    await page.keyboard.press("Enter");
  },
  "budget-overspent": (page) => page.getByRole("button", { name: /^Overspent/ }).click(),
  "budget-folded": async (page) => {
    const folded = "Health,Car,Home,Subscriptions,Giving,Education,Parents,Pets,Taxes,Tech";
    for (const name of folded.split(",")) {
      await page.getByRole("button", { name, exact: true, expanded: true }).click();
    }
    await page.evaluate(() => {
      document.activeElement.blur();
      document.querySelector(".page").scrollTop = 0;
    });
  },
  "budget-figures": async (page) => {
    await page.getByRole("radio", { name: "Figures" }).check({ force: true });
    await page.getByRole("textbox", { name: "Assigned to Groceries" }).focus();
    await page.keyboard.press("End");
  },
  "goals-change": (page) => choose(page, "Due", "Feb 2028"),
  "goals-new": async (page) => {
    await choose(page, "Group", "Kids");
    await page.getByRole("textbox", { name: "Amount" }).fill("3 000.00");
    await choose(page, "Due", "Jun 2027");
    await choose(page, "Name", "Summer camp");
  },
  loan: payMore,
  "loan-pay": async (page) => {
    await payMore(page);
    await page.getByRole("textbox", { name: "Amount" }).fill("500.00");
  },
  "loan-flexible": (page) =>
    page.getByRole("textbox", { name: "Pay a set amount instead" }).fill("3 000.00"),
  // The field takes the focus with its text selected, which the mock does not draw.
  "spending-open": (page) => page.getByRole("textbox", { name: "Amount" }).press("End"),
  "spending-add": async (page) => {
    await page.getByRole("button", { name: "Marché central" }).first().waitFor();
    if (!scene) {
      await page.keyboard.press("n");
      await page.getByRole("textbox", { name: "Amount" }).fill("45.00");
    }
    await page.getByRole("combobox", { name: "Title" }).fill("Caf");
  },
  "conflicts-theirs": (page) => page.getByRole("button", { name: "Keep theirs" }).click(),
  "conflicts-empty": async (page) => {
    await page.getByRole("button", { name: /^Changed −84.00/ }).click();
    await page.getByRole("button", { name: "Keep mine" }).click();
    await page.getByText("Nothing to settle").waitFor();
  },
  "conflicts-settled-elsewhere": (page) =>
    page.getByRole("heading", { name: "This conflict was settled elsewhere." }).waitFor(),
  "first-run-connect": async (page) => {
    await page.getByRole("button", { name: "My budget is on another computer" }).click();
    await page.getByRole("textbox", { name: "The file from the main server" }).fill("laptop.kanz");
  },
  "settings-connect-refused": (page) => connect(page, "/media/usb/holiday.pdf"),
  "settings-connecting": (page) => connect(page, "/media/usb/slow.kanz"),
  "settings-connect-replace": (page) => connect(page, "/media/usb/other.kanz"),
  "settings-connect-replace-queue": (page) => connect(page, "/media/usb/other.kanz"),
  "account-reconcile": count,
  "account-differs": async (page) => {
    await count(page);
    await page.keyboard.press("Enter");
    await page.getByRole("button", { name: "Check again" }).waitFor();
  },
};

const args = process.argv.slice(2);
const names = args.filter((arg) => !arg.startsWith("--"));
const scene = args.includes("--scene");
const frame = args.includes("--frame");
if (names.length === 0) {
  console.error("Name the mocks to compare, such as: node scripts/compare.mjs home budget");
  process.exit(2);
}

const TYPES = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".css": "text/css",
  ".woff2": "font/woff2",
  ".wasm": "application/wasm",
};
const fontCss = [400, 500, 600, 700]
  .map((weight) => {
    const name = `barlow-semi-condensed-latin-${weight}-normal.woff2`;
    const file = join(UI, "node_modules/@fontsource/barlow-semi-condensed/files", name);
    const data = readFileSync(file).toString("base64");
    return `@font-face{font-family:"Barlow Semi Condensed";font-weight:${weight};src:url(data:font/woff2;base64,${data})}`;
  })
  .join("\n");

/** The app and the mocks from the disk, the mocks' font from the bundled one, and nothing else. */
async function serve(route) {
  const url = new URL(route.request().url());
  if (url.protocol === "file:") return route.continue();
  if (url.host === "app") {
    const path = url.pathname === "/" ? "/index.html" : url.pathname;
    try {
      const body = readFileSync(join(APP, path));
      return route.fulfill({ body, contentType: TYPES[extname(path)] ?? "image/svg+xml" });
    } catch {
      return route.fulfill({ status: 404, body: "" });
    }
  }
  if (url.host === "fonts.googleapis.com") {
    return route.fulfill({ body: fontCss, contentType: "text/css" });
  }
  console.error(`a request left the machine: ${url}`);
  return route.abort();
}

/** Compares two pictures in the browser, which can read them already. */
const compare = async ([one, two, until]) => {
  const pixels = async (data) => {
    const image = await createImageBitmap(await (await fetch(data)).blob());
    const canvas = new OffscreenCanvas(image.width, image.height);
    const context = canvas.getContext("2d");
    context.drawImage(image, 0, 0);
    return { canvas, context, image: context.getImageData(0, 0, image.width, image.height) };
  };
  const [a, b] = [await pixels(one), await pixels(two)];
  const { width, height } = a.image;
  const out = a.context.createImageData(width, height);
  let different = 0;
  let all = 0;
  for (let at = 0; at < a.image.data.length; at += 4) {
    const x = (at / 4) % width;
    if (x >= until) continue;
    all += 1;
    const far = [0, 1, 2].some((c) => Math.abs(a.image.data[at + c] - b.image.data[at + c]) > 24);
    if (far) different += 1;
    const pale = 255 - (255 - b.image.data[at + 1]) / 5;
    out.data.set(far ? [220, 20, 20, 255] : [pale, pale, pale, 255], at);
  }
  a.context.putImageData(out, 0, 0);
  const blob = await a.canvas.convertToBlob({ type: "image/png" });
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return { share: different / all, picture: btoa(binary) };
};

await build({
  root: UI,
  mode: "mock",
  logLevel: "error",
  build: { outDir: APP, emptyOutDir: true },
});
mkdirSync(OUT, { recursive: true });

const browser = await chromium.launch({
  executablePath: process.env.KANZ_CHROMIUM ?? "/usr/bin/chromium",
});
try {
  /** Each picture has a browser of its own: what one screen remembers is not there for the next. */
  const open = async () => {
    const context = await browser.newContext({ viewport: WINDOW, deviceScaleFactor: 1.5 });
    await context.route("**/*", serve);
    return context.newPage();
  };

  const shoot = async (address, file, step) => {
    const page = await open();
    page.on("pageerror", (error) => console.error(`the page failed: ${error}`));
    await page.goto(address);
    await page.locator("h1").first().waitFor();
    await page.evaluate(() => document.fonts.ready);
    await step?.(page);
    // Two frames: what measures itself has drawn again.
    await page.evaluate(
      () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))),
    );
    const picture = await page.screenshot({ path: join(OUT, file), caret: "hide" });
    await page.context().close();
    return `data:image/png;base64,${picture.toString("base64")}`;
  };

  const lay = async (name) => {
    const at = scene
      ? `/gallery/${name}`
      : (SCREENS[name] ??
        SCREENS[name.replace(/-[a-z]+(-queue)?$/, "")] ??
        SCREENS[name.split("-")[0]]);
    if (at === undefined) throw new Error(`No screen is known for the mock ${name}`);
    const app = await shoot(`http://app/${budgetOf(name)}#${at}`, `${name}.app.png`, STEPS[name]);
    const mock = await shoot(pathToFileURL(join(MOCKS, `${name}.html`)).href, `${name}.mock.png`);
    const page = await open();
    const until = (frame ? SIDEBAR : WINDOW.width) * 1.5;
    const { share, picture } = await page.evaluate(compare, [app, mock, until]);
    await page.context().close();
    writeFileSync(join(OUT, `${name}.diff.png`), Buffer.from(picture, "base64"));
    console.log(`${name}: ${(share * 100).toFixed(2)} % of the pixels differ`);
  };

  // A few at a time, so that the machine has something left.
  const waiting = [...names];
  const lane = async () => {
    for (let name = waiting.shift(); name; name = waiting.shift()) await lay(name);
  };
  await Promise.all([lane(), lane(), lane()]);
} finally {
  await browser.close();
}
