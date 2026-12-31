// @vitest-environment node

import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";
import tokens from "../../../docs/design/tokens.json";

const SOURCE = fileURLToPath(new URL("..", import.meta.url));
const read = (name: string) => readFileSync(join(SOURCE, name), "utf8");
const files = readdirSync(SOURCE, { recursive: true, encoding: "utf8" });

/** Every rule of the stylesheets but the tokens', with its selector on one line. */
const rules = files
  .filter((name) => name.endsWith(".css") && !/tokens\.css$/.test(name))
  .flatMap((name) =>
    [
      ...read(name)
        .replace(/\/\*.*?\*\//gs, "")
        .matchAll(/([^{};]+)\{([^{}]*)\}/g),
    ].map(([, selector = "", body = ""]) => ({
      selector: selector.trim().replace(/\s+/g, " "),
      body,
    })),
  );
const where = (has: RegExp) =>
  rules.filter(({ body }) => has.test(body)).map(({ selector }) => selector);

test("nothing is in capitals", () => {
  expect(rules.length).toBeGreaterThan(500);
  expect(where(/text-transform/)).toEqual([]);
});

test("only the name of the app and what is typed in a terminal have wider spacing", () => {
  expect(where(/letter-spacing: 0?\.[0-9]/).sort()).toEqual([
    ".about-server ~ div .token",
    ".brand",
    ".command",
    ".first-run .how-to-get-it .token",
  ]);
});

/** Another place for blue is another meaning. The mark has its blue dot, and is drawn in `Mark.tsx`. */
test("blue is ready to assign, the field being typed in and the focus", () => {
  expect(where(/var\(--blue\)/).sort()).toEqual(
    [
      ".header-figures .ready, .header-figures .ready b",
      ".strip-bars .ready",
      ".strip-names .ready",
      ".assigned input:focus",
      ".field:focus-within",
      // The same, where the gallery shows it.
      ".in-focus .field",
      ".search-line input",
      ".checkbox input:focus-visible + i",
      ".segmented:has(:focus-visible)",
      ":focus-visible",
    ].sort(),
  );
  const drawn = files.filter(
    (name) => /\.tsx$/.test(name) && !/\.test\./.test(name) && read(name).includes("--blue"),
  );
  expect(drawn).toEqual([join("parts", "Mark.tsx")]);
});

test("the gallery draws the focus of a field as the field does", () => {
  const drawn = (of: string) => rules.find(({ selector }) => selector === of)?.body.trim();
  expect(drawn(".in-focus .field")).toBeDefined();
  expect(drawn(".in-focus .field")).toBe(drawn(".field:focus-within"));
});

const HELD = ["Fields.css", "Select.css", "Options.css"];
test.each(HELD)("the fields keep to the scale of sizes and radii, %s", (name) => {
  const off = [...read(join("parts", name)).matchAll(/(?:font-size|border-radius): ([^;]+);/g)]
    .map(([, value = ""]) => value)
    .filter((value) => !/^(?:(?:0|50%|var\(--(?:size|radius)-[a-z]+\)) ?)+$/.test(value));
  expect(off).toEqual([]);
});

test("a field, one of a few and the options of a list are as high as a control", () => {
  const high = where(/(?:^|\s)height: var\(--control\)/);
  expect(high).toEqual(expect.arrayContaining([".field", ".segmented", ".option"]));
  const others = rules
    .filter(({ selector, body }) => selector.startsWith(".field") && /(?:^|\s)height:/.test(body))
    .map(({ selector }) => selector);
  expect(others.sort()).toEqual([".field", ".field.amount.look-big"]);
});

test("an icon has the same colours and shape on the current screen", () => {
  expect(
    rules.map(({ selector }) => selector).filter((one) => /aria-current.*icon/.test(one)),
  ).toEqual([]);
});

test("figures are in the condensed face, but in a sentence, a date or a count", () => {
  const words = where(/tabular-nums/).filter(
    (selector) =>
      !rules.some((rule) => rule.selector === selector && rule.body.includes("var(--cond)")),
  );
  expect(words.sort()).toEqual(
    [
      // In a title, which is in the condensed face already.
      ".band-title b",
      ".home-title b",
      // An amount in a sentence goes with the sentence.
      ".figure p b",
      ".hint b",
      ".says b",
      ".setup-columns .row-words",
      ".update-facts",
      // Dates, times and counts.
      ".change-time",
      ".conflict-when",
      ".home-line span",
      ".transaction-day",
      // The amounts among these have the face in a rule of their own.
      ".field",
      ".group-words, .group-figure",
      ".month-column",
    ].sort(),
  );
});

test("the page brings each weight of its two faces, and waits for them", () => {
  const faces = [
    ...read("styles/fonts.css").matchAll(/font-family: "([^"]+)";\s*font-weight: (\d+);/g),
  ].map(([, family, weight]) => `${weight} ${family}`);
  const { text, cond } = tokens.font;
  expect(faces).toEqual(
    [text, cond].flatMap(({ family, weights }) => weights.map((weight) => `${weight} ${family}`)),
  );
  const start = read("main.tsx");
  for (const { family, weights } of [text, cond]) {
    expect(start).toContain(
      `...[${weights.join(", ")}].map((weight) => \`\${weight} 16px "${family}"\`)`,
    );
  }
});
