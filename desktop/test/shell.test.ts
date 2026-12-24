import type { MenuItemConstructorOptions } from "electron";
import fc from "fast-check";
import { describe, expect, it } from "vitest";
import { menu } from "../src/menu.ts";
import { RETRY_URL, statusPage } from "../src/status-page.ts";

describe("the menu", () => {
  const items = (development: boolean) =>
    menu(development).flatMap(({ submenu }) => submenu as MenuItemConstructorOptions[]);

  it("leaves Ctrl Z and Ctrl Shift Z to the page", () => {
    for (const { role, accelerator } of items(true)) {
      expect(role).not.toMatch(/undo|redo|editMenu/i);
      expect(accelerator ?? "").not.toMatch(/z$/i);
    }
  });

  it("reloads in development only", () => {
    const roles = (development: boolean) => items(development).map(({ role }) => role);
    expect(roles(true)).toContain("reload");
    expect(roles(false)).not.toContain("reload");
    expect(roles(false)).not.toContain("toggleDevTools");
    expect(roles(false)).toContain("zoomIn");
  });
});

describe("the status page", () => {
  const html = (url: string) => decodeURIComponent(url.slice(url.indexOf(",") + 1));

  it("says what happened and offers another try", () => {
    const page = html(statusPage("No budget", "The disk is full."));
    expect(page).toContain("The disk is full.");
    expect(page).toContain(`href="${RETRY_URL}"`);
  });

  it("shows the server's words as words", () => {
    fc.assert(
      fc.property(fc.string({ unit: "grapheme" }), (said) => {
        const page = html(statusPage("t", `<img>${said}`));
        expect(page).not.toContain("<img>");
        expect(page.match(/<\/p>/g)).toHaveLength(1);
      }),
    );
  });
});
