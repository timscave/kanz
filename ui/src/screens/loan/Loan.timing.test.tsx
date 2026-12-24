import { act, fireEvent, screen } from "@testing-library/react";
import { expect, test } from "vitest";
import { median, withinBudget } from "../../test/budget";
import { openApp } from "../../test/page";

/** What a frame of the screen has. */
const FRAME = 16;
const KEYS = 24;

/** The median of what a key in a field takes until the page is drawn. */
async function typing(field: HTMLElement, base: string): Promise<number> {
  const times: number[] = [];
  for (let at = 0; at < KEYS; at += 1) {
    const value = `${base}${at}`;
    const before = performance.now();
    act(() => void fireEvent.change(field, { target: { value } }));
    times.push(performance.now() - before);
  }
  return median(times.slice(4));
}

test("a key in what more could be paid draws the plan and the curve in a frame", async () => {
  await openApp("/accounts/75");
  const field = await screen.findByRole("textbox", { name: "Pay more each month" });
  await withinBudget("A key in Pay more each month", FRAME, () => typing(field, "5"));
  expect(screen.getByRole("status").textContent).toMatch(/sooner/);
});

test("a key in the amount of a goal shows the new monthly amount in a frame", async () => {
  await openApp("/goals?open=74&change=yes");
  const field = await screen.findByRole("textbox", { name: "Goal" });
  await withinBudget("A key in the amount of a goal", FRAME, () => typing(field, "93"));
  expect(screen.getByRole("status").textContent).toMatch(/a month instead of/);
});
