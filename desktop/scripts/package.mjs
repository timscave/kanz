/*
 * `npm run package`: builds the page, the release binary and the shell, then the AppImage and the
 * .deb in out/, with the command `kanz` as a file beside them. The packages run where the binary does, so build them on the oldest distribution
 * they are for. Arguments go to electron-builder.
 *
 * KANZ_PACKAGE_BIN and KANZ_PACKAGE_UI name a binary and a built page to take as they are.
 * KANZ_PACKAGE_VERSION gives the packages another version, in a folder of that name in out/. It is for
 * update-smoke.sh.
 */
import { copyFileSync, existsSync, readFileSync, rmSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { cargoTarget, desktop, install, root, run } from "./run.mjs";

let { KANZ_PACKAGE_BIN: binary, KANZ_PACKAGE_UI: page } = process.env;
const { KANZ_PACKAGE_VERSION: version } = process.env;
const out = version ? `out/${version}` : "out";
if (!page) {
  install(join(root, "ui"));
  run("npm", ["run", "build"], { cwd: join(root, "ui") });
  page = join(root, "ui/dist");
}
if (!binary) {
  // After the page, which the server has built in.
  run("cargo", ["build", "--release", "--locked", "-p", "kanz"]);
  binary = join(cargoTarget, "release/kanz");
}

// Nothing left of an earlier build gets into this one.
for (const dir of ["dist", out]) rmSync(join(desktop, dir), { recursive: true, force: true });
install(desktop);
run("npm", ["run", "build"], { cwd: desktop });

// electron-builder reads both from desktop/, even when they start with `/`.
const local = (path) => relative(desktop, resolve(path));
const other = version
  ? [`-c.extraMetadata.version=${version}`, `-c.directories.output=${out}`]
  : [];
const builder = ["electron-builder", "--linux", "--publish", "never", ...other];
run("npx", [...builder, ...process.argv.slice(2)], {
  cwd: desktop,
  env: { KANZ_PACKAGE_BIN: local(binary), KANZ_PACKAGE_UI: local(page) },
});

// A source that electron-builder cannot find is only a warning to it.
const resources = join(desktop, out, "linux-unpacked/resources");
const missing = ["bin/kanz", "ui/index.html", "icon.png"].filter(
  (part) => !existsSync(join(resources, part)),
);
if (missing.length > 0) {
  console.error(`package: the packages have no ${missing.join(", ")}`);
  process.exit(1);
}

// The command alone, which `kanz update` downloads on a computer without a screen.
const { version: own } = JSON.parse(readFileSync(join(desktop, "package.json"), "utf8"));
copyFileSync(join(resources, "bin/kanz"), join(desktop, out, `kanz-${version ?? own}-x86_64`));
