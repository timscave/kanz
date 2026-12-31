// @vitest-environment node

import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import tokens from "../../../docs/design/tokens.json";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");
const css = read("./tokens.css");
const dark = read("../../../docs/design/dark.css");

const coloursOf = (text: string) =>
  Object.fromEntries([...text.matchAll(/--([\w-]+):(#[0-9A-F]{6});/g)].map((m) => [m[1], m[2]]));
/** The numbers of the tokens whose names start alike: `--size-row:16px` is `row: 16`. */
const numbersOf = (kind: string, unit: string) =>
  Object.fromEntries(
    [...css.matchAll(new RegExp(`--${kind}-([\\w-]+):(\\d+)${unit};`, "g"))]
      .filter((m) => m[2] !== "0")
      .map((m) => [m[1], Number(m[2])]),
  );

test("the page's tokens are the design's", () => {
  expect(css).toBe(read("../../../docs/design/tokens.css"));
});

test("tokens.css and tokens.json have the same values", () => {
  expect(coloursOf(css)).toEqual(tokens.colour);
  expect(numbersOf("size", "px")).toEqual(tokens.size);
  expect(numbersOf("radius", "px")).toEqual(tokens.radius);
  expect(numbersOf("motion", "ms")).toEqual(tokens.motion);
  expect(css).toContain(`--control:${tokens.layout.control}px;`);
  for (const [name, { family }] of Object.entries({
    text: tokens.font.text,
    cond: tokens.font.cond,
  })) {
    expect(css).toContain(`--${name}:"${family}",`);
  }
});

test("there is a dark value for each colour, and for no other", () => {
  expect(Object.keys(coloursOf(dark)).sort()).toEqual(Object.keys(tokens.colour).sort());
});

test("nothing moves when the system asks for less motion", () => {
  const less = /@media \(prefers-reduced-motion:reduce\)\{\s*:root\{(.*?)\}/s.exec(css)?.[1] ?? "";
  for (const name of Object.keys(tokens.motion)) expect(less).toContain(`--motion-${name}:0ms`);
});

/** The contrast of two colours, as WCAG works it out. */
function contrast(one: string, other: string) {
  const light = (hex: string) => {
    const [r = 0, g = 0, b = 0] = [1, 3, 5].map((at) => {
      const part = Number.parseInt(hex.slice(at, at + 2), 16) / 255;
      return part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const [low = 0, high = 0] = [light(one), light(other)].sort((a, b) => a - b);
  return (high + 0.05) / (low + 0.05);
}

const SIDES = [
  ["light", css],
  ["dark", dark],
] as const;

test.each(SIDES)("what is written on each ground can be read, %s", (_, text) => {
  const colour = coloursOf(text);
  const written = {
    bg: ["ink", "slate", "blue", "red", "needs"],
    side: ["ink", "slate", "red", "needs"],
    hover: ["ink", "slate", "red", "needs"],
    current: ["ink"],
    fill: ["ink", "slate"],
    redfill: ["red"],
    needsfill: ["needs"],
    ink: ["bg"],
  };
  const pale = Object.entries(written).flatMap(([ground, words]) =>
    words
      .filter((word) => contrast(colour[word] ?? "", colour[ground] ?? "") < 4.5)
      .map((word) => `${word} on ${ground}`),
  );
  expect(pale).toEqual([]);
});

/**
 * Paler than second text, and still a text that is read: 4.5 to 1 on the ground of a field, which the
 * walk of the app holds too. On the ground of a field that is switched off 3 to 1 is enough.
 */
test.each(SIDES)(
  "what stands in an empty field can be read, and is not taken for a value, %s",
  (_, text) => {
    const { empty = "", slate = "", bg = "", side = "" } = coloursOf(text);
    expect(contrast(empty, bg)).toBeGreaterThanOrEqual(4.5);
    expect(contrast(empty, side)).toBeGreaterThanOrEqual(3);
    for (const ground of [bg, side]) {
      expect(contrast(empty, ground)).toBeLessThan(contrast(slate, ground) - 0.5);
    }
  },
);
