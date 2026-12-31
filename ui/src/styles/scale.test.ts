// @vitest-environment node

import { readdirSync, readFileSync } from "node:fs";
import { basename } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";

/** These keep sizes of their own for now. The issue that brings one to the scale takes its line away. */
const NOT_YET_HELD = [
  "Button.css", // #305
  "Row.css", // #305
];

const SOURCE = fileURLToPath(new URL("..", import.meta.url));
const tokens = readFileSync(new URL("./tokens.css", import.meta.url), "utf8");
const tokensOf = (kind: string) =>
  [...tokens.matchAll(new RegExp(`--${kind}-[\\w-]+(?=:)`, "g"))].map(([name]) => `var(${name})`);
const SIZES = [...tokensOf("size"), "inherit"];
const RADII = [...tokensOf("radius"), "50%", "0"];
/** Under 15 px. */
const SMALL = ["var(--size-caption)", "var(--size-small)"];

interface Rule {
  readonly selectors: readonly string[];
  readonly body: string;
}

const rulesOf = (css: string): Rule[] =>
  [...css.replace(/\/\*.*?\*\//gs, "").matchAll(/([^{};]+)\{([^{}]*)/g)].map(
    ([, selectors = "", body = ""]) => ({
      // A comma inside of `:is(…)` is not between two selectors.
      selectors: selectors.split(/,(?![^(]*\))/).map((one) => one.trim().replace(/\s+/g, " ")),
      body,
    }),
  );
const valuesOf = (body: string, property: string) =>
  [...body.matchAll(new RegExp(`(?:^|[;\\s])${property}\\s*:\\s*([^;]+)`, "g"))].map(
    ([, value = ""]) => value.trim(),
  );

/** What a stylesheet has outside of the scale, one line each. */
function outside(css: string): string[] {
  const rules = rulesOf(css);
  const small = rules
    .filter(({ body }) => valuesOf(body, "font-size").some((size) => SMALL.includes(size)))
    .flatMap(({ selectors }) => selectors);
  return rules.flatMap(({ selectors, body }) => {
    const at = selectors.join(", ");
    const sizes = valuesOf(body, "font-size");
    const heavy = valuesOf(body, "font-weight").some((weight) => /^([6-9]00|bold)/.test(weight));
    // Small by its own rule, or by the one of what it is in or of what it is a state of.
    const isSmall =
      sizes.length > 0
        ? sizes.some((size) => SMALL.includes(size))
        : selectors.some((one) =>
            small.some((other) => one === other || /^[ :[.]/.test(one.split(other, 2)[1] ?? "")),
          );
    return [
      ...sizes.filter((size) => !SIZES.includes(size)).map((size) => `${at}: font-size ${size}`),
      ...valuesOf(body, "font")
        .filter((font) => font !== "inherit")
        .map((font) => `${at}: font ${font}`),
      ...valuesOf(body, "border-(?:[a-z]+-){0,2}radius")
        .filter((radius) => !radius.split(/[\s/]+/).every((part) => RADII.includes(part)))
        .map((radius) => `${at}: border-radius ${radius}`),
      ...(heavy && isSmall ? [`${at}: heavier than 500 under 15 px`] : []),
    ];
  });
}

const files = readdirSync(SOURCE, { recursive: true, encoding: "utf8" });
const sheets = files.filter((name) => name.endsWith(".css"));

test("every size and radius is on the scale, and small text is not bold", () => {
  expect(sheets.length).toBeGreaterThan(35);
  const found = sheets
    .filter((name) => !NOT_YET_HELD.includes(basename(name)))
    .flatMap((name) =>
      // The weights of the faces are no weights of a text, and `tokens.css` has the scale itself.
      outside(readFileSync(new URL(`../${name}`, import.meta.url), "utf8")).map(
        (what) => `${name}: ${what}`,
      ),
    );
  expect(found).toEqual([]);
});

test("a stylesheet that is not yet held is there, and has something to bring to the scale", () => {
  const done = NOT_YET_HELD.filter((held) => {
    const name = sheets.find((sheet) => basename(sheet) === held);
    return (
      !name || outside(readFileSync(new URL(`../${name}`, import.meta.url), "utf8")).length === 0
    );
  });
  expect(done).toEqual([]);
});

test("no part sets a size or a radius itself", () => {
  const setting = files.filter(
    (name) =>
      name.endsWith(".tsx") &&
      !name.includes(".test.") &&
      /\b(fontSize|borderRadius|font-size)\b/.test(
        readFileSync(new URL(`../${name}`, import.meta.url), "utf8"),
      ),
  );
  expect(setting).toEqual([]);
});

test.each([
  ["a size in pixels", ".a { font-size: 15px; }"],
  ["a size in the short form", ".a { font: 500 15px/1.2 serif; }"],
  ["a token that is not there", ".a { font-size: var(--size-huge); }"],
  ["a radius in pixels", ".a { border-radius: 6px; }"],
  ["one corner of several", ".a { border-radius: 0 0 4px 0; }"],
  ["a corner by its own name", ".a { border-top-left-radius: 4px; }"],
  ["the last line without its semicolon", ".a { color: red; font-size: 1em }"],
  ["a rule inside of another", "@media print { .a { .b { font-size: 9px; } } }"],
  ["a small bold text", ".a { font-size: var(--size-small); font-weight: 600; }"],
  [
    "a bold state of a small text",
    ".a { font-size: var(--size-small); } .a.on { font-weight: 700; }",
  ],
  [
    "a bold word in a small text",
    ".a { font-size: var(--size-caption); } .a b { font-weight: 600; }",
  ],
])("the test finds %s", (_, css) => {
  expect(outside(css)).toHaveLength(1);
});

test("the test takes what is on the scale", () => {
  expect(
    outside(`
      .a { font: inherit; font-size: var(--size-text); font-weight: 700; }
      .a i { border-radius: 50%; }
      .a u { border-radius: 0 var(--radius-bar) var(--radius-bar) 0; }
      .b { font-size: var(--size-small); }
      .b h2 { font-size: var(--size-row); font-weight: 700; }
      .bold { font-weight: 700; }
    `),
  ).toEqual([]);
});
