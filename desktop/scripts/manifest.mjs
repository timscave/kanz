/*
 * `node scripts/manifest.mjs X.Y.Z <folder>`: writes latest-linux.yml beside the AppImage and the .deb
 * of a release. The updater of the app reads it to know which file to download, and what its sha512 is.
 */
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [version, folder] = process.argv.slice(2);
if (!/^\d+\.\d+\.\d+$/.test(version ?? "") || !folder) {
  console.error("usage: node scripts/manifest.mjs X.Y.Z <folder of the packages>");
  process.exit(2);
}

const files = [`Kanz-${version}-x86_64.AppImage`, `Kanz-${version}-amd64.deb`].map((url) => {
  const bytes = readFileSync(join(folder, url));
  return { url, sha512: createHash("sha512").update(bytes).digest("base64"), size: bytes.length };
});
const [appImage] = files;
const lines = [
  `version: ${version}`,
  "files:",
  ...files.flatMap(({ url, sha512, size }) => [
    `  - url: ${url}`,
    `    sha512: ${sha512}`,
    `    size: ${size}`,
  ]),
  `path: ${appImage.url}`,
  `sha512: ${appImage.sha512}`,
  `releaseDate: "${new Date().toISOString()}"`,
];
writeFileSync(join(folder, "latest-linux.yml"), `${lines.join("\n")}\n`);
