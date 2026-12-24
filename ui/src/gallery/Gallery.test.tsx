import { render, screen } from "@testing-library/react";
import { createMemoryRouter } from "react-router";
import { expect, test } from "vitest";
import { MockApp } from "../mock/MockApp";
import { routes } from "../routes";

test("the gallery and each of its scenes are drawn", async () => {
  const router = createMemoryRouter(routes, { initialEntries: ["/gallery"] });
  render(<MockApp router={router} />);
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
