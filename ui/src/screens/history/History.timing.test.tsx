import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { expect, test } from "vitest";
import { median, withinBudget } from "../../test/budget";
import { openApp } from "../../test/page";

test("a keystroke in the search over the changes", async () => {
  await openApp("/history");
  const field = await screen.findByRole("searchbox", { name: "Search the changes" });
  await waitFor(() => expect(document.querySelectorAll("[data-row]").length).toBeGreaterThan(20));
  await withinBudget("A keystroke in the search of History", 16, async () => {
    const times = Array.from({ length: 35 }, (_, at) => {
      const before = performance.now();
      fireEvent.change(field, { target: { value: "clothing".slice(0, (at % 7) + 1) } });
      return performance.now() - before;
    });
    // What is typed is looked for a moment later, which is not part of the keystroke.
    act(() => void fireEvent.change(field, { target: { value: "" } }));
    return median(times.slice(5));
  });
});

test("the arrows bring another change to the drawer", async () => {
  await openApp("/history?open=667");
  await waitFor(() => expect(document.querySelectorAll("[data-row]").length).toBeGreaterThan(20));
  await screen.findByRole("button", { name: "Undo this change" });
  act(() => document.querySelector<HTMLElement>("[data-row][aria-current]")?.focus());
  await withinBudget("Another change in the drawer of History", 50, async () => {
    const times: number[] = [];
    for (let at = 0; at < 12; at += 1) {
      const before = performance.now();
      await act(async () => {
        fireEvent.keyDown(document.activeElement ?? document.body, { key: "ArrowDown" });
      });
      times.push(performance.now() - before);
    }
    return median(times.slice(2));
  });
  expect(document.querySelector("section.drawer")).not.toBeNull();
});
