// @vitest-environment node

import { readdirSync, readFileSync } from "node:fs";
import { expect, test } from "vitest";
import tokens from "../../../docs/design/tokens.json";

const read = (name: string) => readFileSync(new URL(`../${name}`, import.meta.url), "utf8");
const layerOf = (file: string, selector: string) => {
  const at = read(file).indexOf(`${selector} {`);
  return Number(/z-index: (\d+)/.exec(read(file).slice(at))?.[1]);
};

/** The table is in docs/architecture/ui.md. A modal is over all of these, as the browser's dialog. */
test("what lies over what", () => {
  const drawer = layerOf("parts/Drawer.css", ".drawer-place:not([hidden])");
  const popover = layerOf("parts/Popover.css", ".popover");
  const notice = layerOf("parts/Notice.css", ".notice");
  const options = layerOf("parts/Options.css", ".options");
  expect([drawer, popover, notice, options]).toEqual([3, 4, 5, 6]);
  const inPage = readdirSync(new URL("../screens", import.meta.url), {
    recursive: true,
    encoding: "utf8",
  })
    .filter((name) => name.endsWith(".css"))
    .flatMap((name) => [...read(`screens/${name}`).matchAll(/z-index: (\d+)/g)])
    .map(([, layer]) => Number(layer));
  expect(inPage.length).toBeGreaterThan(3);
  expect(Math.max(...inPage)).toBeLessThan(drawer);
});

test("a panel leaves nothing of its motion, which would misplace the list of a field in it", () => {
  const css = read("parts/Panel.css");
  expect(css).toMatch(/@keyframes panel-opens \{\s*from \{[^}]*\}\s*\}/);
  for (const name of ["Panel", "Drawer", "Modal", "Popover", "Dialog"]) {
    const own = read(`parts/${name}.css`).replace(/@keyframes [\s\S]*?\}\s*\}/, "");
    expect(own).not.toMatch(
      /(?:^|[\s;])(?:transform|filter|backdrop-filter|contain|will-change|perspective):/,
    );
    expect(own).not.toMatch(/forwards|both|animation-fill-mode/);
  }
});

test("a drawer is as wide as the design says, and the page beside it has 640 px at least", () => {
  const base = read("styles/base.css");
  const wide = (name: string) => Number(new RegExp(`--${name}: (\\d+)px`).exec(base)?.[1]);
  expect(wide("sidebar")).toBe(tokens.layout.sidebar);
  expect(wide("drawer")).toBe(tokens.layout.drawer);
  const from = Number(/@media \(min-width: (\d+)px\)/.exec(read("parts/Drawer.css"))?.[1]);
  expect(from - wide("sidebar") - wide("drawer")).toBe(640);
  expect(read("parts/Modal.tsx")).toContain(`width?: ${tokens.layout.modal.join(" | ")};`);
});
