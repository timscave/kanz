import { existsSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { dataDir, pageDir, serverBinary, windowIcon } from "../src/paths.ts";

const checkout = { packaged: false, resources: "/r", app: "/src/desktop" };
const installed = { packaged: true, resources: "/opt/Kanz/resources", app: "/a.asar" };

describe("the data directory", () => {
  it("follows the server's order", () => {
    const all = { KANZ_DATA_DIR: "/k", XDG_DATA_HOME: "/x", HOME: "/h" };
    expect(dataDir(all)).toBe("/k");
    expect(dataDir({ ...all, KANZ_DATA_DIR: "" })).toBe("/x/kanz");
    expect(dataDir({ XDG_DATA_HOME: "relative", HOME: "/h" })).toBe("/h/.local/share/kanz");
    expect(() => dataDir({})).toThrow("KANZ_DATA_DIR");
  });
});

describe("the binary and the page", () => {
  it("are the bundled ones in a package, whatever the environment says", () => {
    const env = { KANZ_BINARY: "/b", KANZ_UI: "/u" };
    expect(serverBinary(env, installed)).toBe("/opt/Kanz/resources/bin/kanz");
    expect(pageDir(env, installed)).toBe("/opt/Kanz/resources/ui");
  });

  it("come from the environment or the source tree in development", () => {
    expect(serverBinary({ KANZ_BINARY: "/b" }, checkout)).toBe("/b");
    expect(serverBinary({}, checkout, () => true)).toBe("/src/target/release/kanz");
    expect(serverBinary({}, checkout, () => false)).toBe("/src/target/debug/kanz");
    expect(pageDir({ KANZ_UI: "/u" }, checkout)).toBe("/u");
    expect(pageDir({}, checkout)).toBe("/src/ui/dist");
  });
});

describe("the icon", () => {
  const app = resolve(import.meta.dirname, "..");

  it("has a PNG of every size Linux desktops use", () => {
    for (const size of [16, 32, 48, 64, 128, 256, 512]) {
      const bytes = readFileSync(join(app, `build/icons/${size}x${size}.png`));
      expect([bytes.readUInt32BE(16), bytes.readUInt32BE(20)]).toEqual([size, size]);
    }
  });

  it("is the window's too", () => {
    expect(existsSync(windowIcon({ ...checkout, app }))).toBe(true);
    expect(windowIcon(installed)).toBe("/opt/Kanz/resources/icon.png");
  });
});
