// @vitest-environment node

import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";

const SOURCE = fileURLToPath(new URL("..", import.meta.url));
const files = readdirSync(SOURCE, { recursive: true, encoding: "utf8" })
  .filter((name) => /\.(css|tsx)$/.test(name) && !name.includes(".test."))
  .map((name) => ({ name, text: readFileSync(join(SOURCE, name), "utf8") }));

/** The widths with a name in docs/design/DESIGN.md. Another one is another layout to look at. */
test("layouts change at the widths that have a name, and at no other", () => {
  const asked = files.flatMap(
    ({ text }) => text.match(/^@(media|container) .*width.*(?= \{)/gm) ?? [],
  );
  expect([...new Set(asked)].sort()).toEqual([
    // The figures over the columns of a chart, by the width of the chart.
    "@container (max-width: 420px)",
    "@container page (max-width: 1000px)",
    "@container page (max-width: 700px)",
    "@container page (max-width: 840px)",
    "@container page (min-width: 1000.02px)",
    "@media (max-width: 1079px)",
    // From here on a drawer is beside the page.
    "@media (min-width: 1260px)",
  ]);
});

test("nothing in a screen is a share of the window, which has the sidebar in it", () => {
  const screens = files.filter(({ name }) => /^(screens|gallery)\//.test(name));
  expect(screens.length).toBeGreaterThan(50);
  expect(screens.filter(({ text }) => /\dvw\b/.test(text)).map(({ name }) => name)).toEqual([]);
});
