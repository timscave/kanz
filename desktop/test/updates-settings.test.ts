/** The setting in `updates.json`, the AppImage's swap on Restart to update, and the command after it. */
import {
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import fc from "fast-check";
import { afterEach, describe, expect, it } from "vitest";
import { destinationFor, replaceAppImage } from "../src/updates/appimage.ts";
import { bringCommand } from "../src/updates/command.ts";
import { effective, parseEnabled, readEnabled, writeEnabled } from "../src/updates/settings.ts";

const dirs: string[] = [];
const scratch = () => {
  const dir = mkdtempSync(join(tmpdir(), "kanz-updates-"));
  dirs.push(dir);
  return dir;
};
afterEach(() => {
  for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true });
});

describe("the settings file", () => {
  it("has them on when it is missing", () => {
    expect(readEnabled(join(scratch(), "updates.json"))).toBe(true);
  });

  it("has them on when it is corrupt, or says something else than off", () => {
    for (const text of ["", "{", "null", "[]", '"on"', "42", "\u0000", '{"enabled":"no"}']) {
      expect(parseEnabled(text), text).toBe(true);
    }
    expect(parseEnabled('{"enabled":false,"extra":1}')).toBe(false);
  });

  it("reads anything as on or off", () => {
    fc.assert(
      fc.property(fc.oneof(fc.string(), fc.json()), (text) => {
        expect(typeof parseEnabled(text)).toBe("boolean");
      }),
    );
  });

  it("is written whole, and read back", () => {
    const file = join(scratch(), "profile/updates.json");
    writeEnabled(file, false);
    expect(JSON.parse(readFileSync(file, "utf8"))).toEqual({ enabled: false });
    expect(readEnabled(file)).toBe(false);
    // No temporary file is left beside it.
    expect(readdirSync(join(file, ".."))).toEqual(["updates.json"]);
    expect(statSync(file).mode & 0o777).toBe(0o600);
  });

  it("is held off by KANZ_UPDATES=off, whatever it says", () => {
    expect(effective(true, { KANZ_UPDATES: "off" })).toEqual({ enabled: false, forcedOff: true });
    expect(effective(true, {})).toEqual({ enabled: true, forcedOff: false });
    expect(effective(false, { KANZ_UPDATES: "on" })).toEqual({ enabled: false, forcedOff: false });
  });
});

describe("installing an AppImage", () => {
  const download = (dir: string, version: string) => {
    const file = join(dir, "cache/pending", `Kanz-${version}-x86_64.AppImage`);
    mkdirSync(join(file, ".."), { recursive: true });
    writeFileSync(file, `#!/bin/sh\necho ${version}\n`);
    return file;
  };

  it("takes the new name when the old one held a version, and keeps a name that did not", () => {
    const update = "/c/Kanz-0.2.1-x86_64.AppImage";
    expect(destinationFor("/a/Kanz-0.2.0-x86_64.AppImage", update)).toBe(
      "/a/Kanz-0.2.1-x86_64.AppImage",
    );
    expect(destinationFor("/a/Kanz.AppImage", update)).toBe("/a/Kanz.AppImage");
    expect(destinationFor("/a/Kanz-0.2.1-x86_64.AppImage", update)).toBe(
      "/a/Kanz-0.2.1-x86_64.AppImage",
    );
  });

  it("replaces the file and removes the old name", () => {
    const apps = join(scratch(), "Apps");
    mkdirSync(apps);
    const old = join(apps, "Kanz-0.2.0-x86_64.AppImage");
    writeFileSync(old, "old", { mode: 0o755 });

    const into = replaceAppImage(download(join(apps, ".."), "0.2.1"), old);
    expect(into).toBe(join(apps, "Kanz-0.2.1-x86_64.AppImage"));
    expect(readFileSync(into, "utf8")).toContain("0.2.1");
    expect(statSync(into).mode & 0o777).toBe(0o755);
    expect(readdirSync(apps)).toEqual(["Kanz-0.2.1-x86_64.AppImage"]);
  });

  it("keeps a name with no version", () => {
    const dir = scratch();
    const old = join(dir, "Kanz.AppImage");
    writeFileSync(old, "old", { mode: 0o755 });
    expect(replaceAppImage(download(dir, "0.2.1"), old)).toBe(old);
    expect(readFileSync(old, "utf8")).toContain("0.2.1");
  });

  it("leaves the old file in place when the copy fails", () => {
    const dir = scratch();
    const old = join(dir, "Kanz-0.2.0-x86_64.AppImage");
    writeFileSync(old, "old");
    expect(() => replaceAppImage(join(dir, "gone.AppImage"), old)).toThrow();
    expect(readFileSync(old, "utf8")).toBe("old");
    expect(readdirSync(dir)).toEqual(["Kanz-0.2.0-x86_64.AppImage"]);
  });
});

describe("the command of someone who has the AppImage", () => {
  const program = (dir: string, name: string, says: string) => {
    const file = join(dir, name);
    writeFileSync(file, `#!/bin/sh\necho "${says}"\n`, { mode: 0o755 });
    return file;
  };

  it("is brought to the app's version when it is older", async () => {
    const dir = scratch();
    const command = program(dir, "kanz", "kanz 0.3.0");
    const binary = program(dir, "new", "kanz 0.4.0");
    expect(await bringCommand(command, binary, "0.4.0")).toBe(true);
    expect(readFileSync(command, "utf8")).toContain("0.4.0");
    expect(statSync(command).mode & 0o777).toBe(0o755);
    expect(readdirSync(dir).sort()).toEqual(["kanz", "new"]);
    expect(await bringCommand(command, binary, "0.4.0")).toBe(false);
  });

  it("is left alone when it is newer, another program, a link, someone else's or not there", async () => {
    const dir = scratch();
    const binary = program(dir, "new", "kanz 0.4.0");
    const newer = program(dir, "newer", "kanz 0.5.0");
    const other = program(dir, "other", "something 0.1.0");
    const older = program(dir, "older", "kanz 0.3.0");
    const link = join(dir, "link");
    symlinkSync(older, link);
    for (const file of [newer, other, link, join(dir, "missing")]) {
      expect(await bringCommand(file, binary, "0.4.0"), file).toBe(false);
    }
    expect(await bringCommand(older, binary, "0.4.0", (process.getuid?.() ?? 0) + 1)).toBe(false);
    expect(readFileSync(older, "utf8")).toContain("0.3.0");
  });
});
