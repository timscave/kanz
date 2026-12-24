import { screen } from "@testing-library/react";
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
  for (const scene of scenes) {
    await router.navigate(scene);
    await screen.findByRole("heading", { level: 1, name: /December 2026|Spending/ });
  }
});
