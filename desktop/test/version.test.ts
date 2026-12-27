import fc from "fast-check";
import { describe, expect, it } from "vitest";
import { compareVersions } from "../src/version.ts";

describe("versions", () => {
  it("are in the order they came out", () => {
    const inOrder = [
      "0.9.0",
      "0.9.10",
      "0.10.0-alpha",
      "0.10.0-rc.2",
      "0.10.0-rc.2.1",
      "0.10.0-rc.10",
      "0.10.0-rc.x",
      "0.10.0",
      "1.0.0",
      "10.0.0",
    ];
    for (const [i, a] of inOrder.entries()) {
      for (const [j, b] of inOrder.entries()) {
        expect(Math.sign(compareVersions(a, b)), `${a} and ${b}`).toBe(Math.sign(i - j));
      }
    }
  });

  it("are compared as numbers", () => {
    const numbers = fc.tuple(fc.nat(200), fc.nat(200), fc.nat(200));
    fc.assert(
      fc.property(numbers, numbers, (a, b) => {
        const at = a.findIndex((number, index) => number !== b[index]);
        const expected = at < 0 ? 0 : (a[at] as number) - (b[at] as number);
        const found = compareVersions(a.join("."), b.join("."));
        expect(Math.sign(found)).toBe(Math.sign(expected));
      }),
    );
  });

  it("are not older when they cannot be read", () => {
    for (const text of ["", "1", "0.1", "new"]) {
      expect(compareVersions(text, "0.2.0")).toBe(0);
      expect(compareVersions("0.2.0", text)).toBe(0);
    }
  });
});
