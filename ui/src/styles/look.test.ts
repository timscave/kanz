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
    ".about-file .token",
    ".brand",
    ".command",
    ".first-run .how-to-get-it .token",
  ]);
});

const sources = files.filter((name) => /\.tsx$/.test(name) && !/\.test\./.test(name));

test("every button is as high as a field, and no screen has a size of its own for one", () => {
  const button = rules.find(({ selector }) => selector === ".button")?.body ?? "";
  expect(button).toContain("height: var(--control)");
  const sized = rules.filter(
    ({ selector, body }) =>
      /\.button(?![-\w])/.test(selector) &&
      selector !== ".button" &&
      /(^|[\s;])(height|min-height|padding|padding-block|font-size|border-radius):/.test(body),
  );
  // The plus of Add transaction in a small page is a square.
  expect(sized.map(({ selector }) => selector)).toEqual([".header-tools .button.main"]);
});

test("a button that cannot be used has a ground and no outline, whatever its look", () => {
  const css = read("parts/Button.css");
  const off = '.button:is(:disabled, [aria-disabled="true"])';
  const body = rules.find(({ selector }) => selector === off)?.body ?? "";
  expect(body).toContain("border-color: transparent");
  expect(body).toContain("background: var(--fill)");
  expect(body).toContain("color: var(--off)");
  // It is after the looks and what they do under the pointer, and weighs as much as they do.
  expect(css.indexOf(`${off} {`)).toBeGreaterThan(css.lastIndexOf(":active"));
});

/** The tests of the page have no layout, so this holds the rules that put them there. */
test("the bar of a folded group stands on the middle of its name", () => {
  const of = (name: string) => rules.find(({ selector }) => selector === name)?.body ?? "";
  expect(of(".group-heading")).toContain("align-items: center");
  expect(of(".group-heading.folded")).toContain("align-content: end");
  const moved = rules.filter(
    ({ selector, body }) =>
      /\.folded|^\.track$/.test(selector) &&
      /(align-self|margin(-top|-bottom|-block)?):/.test(body),
  );
  expect(moved).toEqual([]);
  expect(of(".group-heading.folded")).not.toContain("align-items");
});

test("what deletes is on a line of its own", () => {
  const of = (pattern: RegExp) => sources.flatMap((name) => read(name).match(pattern) ?? []).length;
  expect(of(/look="danger"/g)).toBeGreaterThan(3);
  // The gallery has one more that cannot be used.
  expect(of(/<Actions apart>\s*<Button\s+look="danger"/g)).toBe(of(/look="danger"/g) - 1);
});

test("no button has an amount after a comma", () => {
  const has = sources.filter((name) =>
    /<Button\b(?:(?!<\/Button>)[\s\S])*, (?:\{|\$\{)[\w.]+text\}/.test(read(name)),
  );
  expect(has).toEqual([]);
});

test("a row that opens answers the pointer, paler than the selected one", () => {
  const ground = (selector: string) =>
    /--row-ground: var\((--\w+)\)/.exec(
      rules.find((rule) => rule.selector === selector)?.body ?? "",
    )?.[1];
  expect(ground(".row.opens:not(.selected):hover")).toBe("--hover");
  expect(ground(".row.selected")).toBe("--side");
});

test("hover and press take the time of the tokens, which is none with less motion", () => {
  const own = rules.filter(
    ({ body }) => /transition(-duration)?:/.test(body) && !/var\(--motion-/.test(body),
  );
  // The ring of an update that is downloaded, which has a rule of its own for less motion.
  expect([...new Set(own.map(({ selector }) => selector))]).toEqual([".update-ring-done"]);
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
      ".home-when",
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
