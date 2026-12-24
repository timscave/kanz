import fc from "fast-check";
import { describe, expect, it } from "vitest";
import { MINIMUM, restore } from "../src/window-state.ts";

const laptop = { x: 0, y: 0, width: 1920, height: 1080 };
const right = { x: 1920, y: 0, width: 2560, height: 1440 };

describe("the window's place", () => {
  it("is 1280 by 800 the first time, and after a file that cannot be read", () => {
    const first = { width: 1280, height: 800, maximized: false };
    expect(restore(null, [laptop])).toEqual(first);
    expect(restore("nonsense", [laptop])).toEqual(first);
    expect(restore({ width: "wide", x: null }, [laptop])).toEqual(first);
  });

  it("comes back as it was left", () => {
    const left = { x: 2000, y: 100, width: 1500, height: 900, maximized: true };
    expect(restore(left, [laptop, right])).toEqual(left);
  });

  it("forgets a place on a screen that is gone and keeps the size", () => {
    const left = { x: 2000, y: 100, width: 1500, height: 900, maximized: false };
    expect(restore(left, [laptop])).toEqual({ width: 1500, height: 900, maximized: false });
  });

  it("always opens with a title bar that can be reached, no smaller than the minimum", () => {
    const side = fc.integer({ min: -10_000, max: 10_000 });
    const saved = fc.record({ x: side, y: side, width: side, height: side });
    fc.assert(
      fc.property(saved, (state) => {
        const { x, y, width, height } = restore(state, [laptop, right]);
        expect(width).toBeGreaterThanOrEqual(MINIMUM.width);
        expect(width).toBeLessThanOrEqual(right.width);
        expect(height).toBeGreaterThanOrEqual(MINIMUM.height);
        expect(height).toBeLessThanOrEqual(right.height);
        if (x === undefined || y === undefined) return;
        const on = [laptop, right].some(
          (screen) =>
            x + width >= screen.x + 100 &&
            x <= screen.x + screen.width - 100 &&
            y >= screen.y &&
            y <= screen.y + screen.height - 40,
        );
        expect(on).toBe(true);
      }),
    );
  });
});
