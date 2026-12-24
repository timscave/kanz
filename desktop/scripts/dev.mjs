/*
 * `npm run dev`: builds the server, the page and the shell, and opens the app with its data in
 * `.dev-home/`. Arguments go to Electron, but for:
 *
 *   --smoke   opens the app without a screen, checks it and exits (scripts/smoke.mjs)
 *   --e2e     the same with the released server, used as a person would (scripts/e2e.mjs)
 *   --fake    a stand-in for the server and the page (fake/): only the shell is built
 */
import { createRequire } from "node:module";
import { join } from "node:path";
import { cargoTarget, desktop, install, root, run } from "./run.mjs";

const args = process.argv.slice(2);
const fake = args.includes("--fake");
const smoke = args.includes("--smoke");
const e2e = args.includes("--e2e");
const rest = args.filter((arg) => !["--fake", "--smoke", "--e2e"].includes(arg));
const profile = e2e ? "release" : "debug";

const env = fake
  ? { KANZ_BINARY: join(desktop, "fake/kanz.mjs"), KANZ_UI: join(desktop, "fake/page") }
  : { KANZ_BINARY: join(cargoTarget, profile, "kanz"), KANZ_UI: join(root, "ui/dist") };

if (!fake) {
  // The page first: the server has it built in.
  install(join(root, "ui"));
  run("npm", ["run", "build"], { cwd: join(root, "ui") });
  run("cargo", ["build", "--locked", "-p", "kanz", ...(e2e ? ["--release"] : [])]);
}
install(desktop);
run("npm", ["run", "build"], { cwd: desktop });

// Downloads Electron the first time.
const electron = createRequire(import.meta.url)("electron");
if (e2e) {
  run(process.execPath, [join(desktop, "scripts/e2e.mjs")], { env });
} else if (smoke) {
  run(process.execPath, [join(desktop, "scripts/smoke.mjs"), ...(fake ? ["--fake"] : [])], { env });
} else {
  const home = join(root, ".dev-home");
  // A profile of its own, so that it runs beside an installed Kanz.
  run(electron, [desktop, `--user-data-dir=${join(home, "electron")}`, ...rest], {
    env: { ...env, KANZ_DATA_DIR: process.env.KANZ_DATA_DIR || join(home, "data") },
  });
}
