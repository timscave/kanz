import { act, screen } from "@testing-library/react";
import { expect, test } from "vitest";
import { openApp } from "../test/page";

test("the gallery and each of its scenes are drawn", async () => {
  const { router } = await openApp("/gallery");
  await screen.findByRole("heading", { level: 1, name: "Parts" });
  const scenes = screen
    .getAllByRole("link")
    .map((link) => link.getAttribute("href") ?? "")
    .filter((href) => href.startsWith("/gallery/"));
  expect(scenes.length).toBeGreaterThan(5);
  let panels = 0;
  for (const scene of scenes) {
    await act(async () => router.navigate(scene));
    await screen.findByRole("heading", { level: 1, name: /December 2026|Spending|Conflicts/ });
    // One way out: a cross, or Cancel in the foot of a form.
    for (const panel of document.querySelectorAll<HTMLElement>(".drawer, .modal, .popover")) {
      const names = [...panel.querySelectorAll("button")].map(
        (button) => button.getAttribute("aria-label") ?? button.textContent,
      );
      const ways = names.filter((name) => name === "Close" || name === "Cancel");
      expect(ways, scene).toHaveLength(1);
      panels += 1;
    }
  }
  expect(panels).toBeGreaterThan(12);
});
