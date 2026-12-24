// @vitest-environment node

import { fileURLToPath } from "node:url";
import fc from "fast-check";
import { expect, test } from "vitest";
import { checkDirectory, colourLiterals } from "./check-colours.mjs";

const literals = (file, source) => colourLiterals(file, source).map((found) => found.literal);

test("only the tokens file has colour literals", () => {
  expect(checkDirectory(fileURLToPath(new URL("../src", import.meta.url)))).toEqual([]);
});

test("finds literals in CSS", () => {
  const css = `a { color: #fff; border: 1px solid red; }
b { background: rgb(0 0 0 / 50%) }
c { box-shadow: 0 0 2px oklch(0.5 0 0), 0 0 var(--x, #1E2430) }`;
  expect(literals("x.css", css)).toEqual(["#fff", "red", "rgb(", "oklch(", "#1E2430"]);
});

test("finds literals in code", () => {
  const tsx = `const a = { color: "white", backgroundColor: 'hsl(0 0% 0%)' };
const b = <path fill="tomato" stroke={"#12B981"} />;
const url = "http://x/y"; const c = "#abc";`;
  expect(literals("x.tsx", tsx)).toEqual(["white", "hsl(", "tomato", "#12B981", "#abc"]);
});

test("leaves variables, keywords, comments and prose alone", () => {
  const css = `/* red #fff */
.red:hover { white-space: nowrap; color: var(--line-red); fill: currentColor }
a { background: color-mix(in srgb, var(--ink) 10%, transparent) }`;
  expect(literals("x.css", css)).toEqual([]);
  const tsx = `// #123 red
/* #fff */
const a = <p>Pick the red one, issue #18</p>;
const b = <path stroke="currentColor" fill="none" />;`;
  expect(literals("x.tsx", tsx)).toEqual([]);
});

test("catches any hex colour, on its line", () => {
  const digit = fc.constantFrom(..."0123456789abcdefABCDEF");
  const hex = fc
    .constantFrom(3, 4, 6, 8)
    .chain((n) => fc.string({ unit: digit, minLength: n, maxLength: n }));
  fc.assert(
    fc.property(hex, fc.nat(5), (value, line) => {
      const source = `${"\n".repeat(line)}a { color: #${value}; }`;
      expect(colourLiterals("x.css", source)).toEqual([{ line: line + 1, literal: `#${value}` }]);
    }),
  );
});
