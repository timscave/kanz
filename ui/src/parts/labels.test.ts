import fc from "fast-check";
import { expect, test } from "vitest";
import { type Label, placeLabels } from "./labels";

/** A strip of parts with a label each, the last one placed at its end. */
const strips = fc
  .array(
    fc.record({
      part: fc.integer({ min: 3, max: 300 }),
      short: fc.integer({ min: 10, max: 90 }),
      more: fc.integer({ min: 0, max: 60 }),
    }),
    { minLength: 1, maxLength: 8 },
  )
  .map((parts) => {
    let left = 0;
    const labels = parts.map(({ part, short, more }, index): Label => {
      const label = { left, right: left + part, short, full: short + more, weight: part };
      left += part + 3;
      return { ...label, last: index === parts.length - 1 };
    });
    return { labels, width: left - 3 };
  });

test("no label is over another or out of the strip", () => {
  fc.assert(
    fc.property(strips, ({ labels, width }) => {
      const drawn = placeLabels(labels, width)
        .flatMap((place, index) => {
          const label = labels[index];
          if (!place || !label) return [];
          return [{ from: place.left, to: place.left + (place.short ? label.short : label.full) }];
        })
        .sort((a, b) => a.from - b.from);
      drawn.forEach(({ from, to }, index) => {
        expect(from).toBeGreaterThanOrEqual(-0.5);
        expect(to).toBeLessThanOrEqual(width + 0.5);
        const next = drawn[index + 1];
        if (next) expect(next.from - to).toBeGreaterThanOrEqual(12);
      });
    }),
  );
});

test("a label with room starts where its part starts, and the last ends where its part ends", () => {
  const labels = [
    { left: 0, right: 200, short: 30, full: 80, weight: 5 },
    { left: 203, right: 300, short: 60, full: 60, weight: 1, last: true },
  ];
  expect(placeLabels(labels, 300)).toEqual([
    { left: 0, short: false },
    { left: 240, short: false },
  ]);
});
