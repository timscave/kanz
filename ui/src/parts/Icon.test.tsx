import { readdirSync } from "node:fs";
import { render } from "@testing-library/react";
import { expect, test } from "vitest";
import { ICONS, Icon } from "./Icon";

test("there is a name for each icon of the design, and each is drawn", () => {
  // Vitest runs in ui/.
  const files = readdirSync("../docs/design/icons").map((file) => file.replace(".svg", ""));
  expect([...ICONS].sort()).toEqual(files.sort());
  for (const name of ICONS) {
    const { container } = render(<Icon name={name} />);
    expect(container.querySelector("svg")?.childElementCount, name).toBeGreaterThan(0);
  }
});
