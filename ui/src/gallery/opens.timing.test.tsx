import { act, fireEvent, screen } from "@testing-library/react";
import { beforeEach, test } from "vitest";
import { median, withinBudget } from "../test/budget";
import { openApp } from "../test/page";

/** Up to here a person takes an answer as immediate. */
const AT_ONCE = 100;
beforeEach(() => localStorage.clear());

/** How long it takes until what `open` brings is drawn, and has the focus. */
async function opening(open: () => void, name: string | RegExp, role = "dialog") {
  const times: number[] = [];
  for (let at = 0; at < 15; at += 1) {
    const before = performance.now();
    await act(async () => open());
    times.push(performance.now() - before);
    const opened = screen.getByRole(role, { name });
    if (!opened.contains(document.activeElement)) throw new Error("It has no focus.");
    await act(async () => {
      if (fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" })) {
        opened.dispatchEvent(new Event("cancel", { cancelable: true }));
      }
    });
  }
  return median(times.slice(3));
}

/** Budget made of the parts, with every category of the sample. */
test("a drawer, a popover on its row, and a modal over it", async () => {
  await openApp("/gallery/drawer");
  const row = await screen.findByRole("button", { name: /^Groceries/ });
  await withinBudget("Opening a drawer", AT_ONCE, () =>
    opening(() => void fireEvent.click(row), "Groceries", "region"),
  );
  await act(async () => void fireEvent.click(row));
  const move = screen.getByRole("button", { name: "Move money" });
  await withinBudget("Opening a popover", AT_ONCE, () =>
    opening(() => void fireEvent.click(move), "Move money to Groceries"),
  );
  const add = screen.getByRole("button", { name: "Add a transaction" });
  await withinBudget("Opening a modal", AT_ONCE, () =>
    opening(() => void fireEvent.click(add), "New transaction"),
  );
});
