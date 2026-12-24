// @vitest-environment node

import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import tokens from "../../../docs/design/tokens.json";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

test("the page's tokens are the design's", () => {
  expect(read("./tokens.css")).toBe(read("../../../docs/design/tokens.css"));
});

test("tokens.css and tokens.json have the same colours", () => {
  const css = Object.fromEntries(
    [...read("./tokens.css").matchAll(/--(\w+):(#[0-9A-F]{6});/g)].map((m) => [m[1], m[2]]),
  );
  expect(css).toEqual(tokens.colour);
});
