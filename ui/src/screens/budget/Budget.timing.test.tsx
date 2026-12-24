import { fireEvent, render, screen } from "@testing-library/react";
import { createMemoryRouter } from "react-router";
import { beforeAll, beforeEach, expect, test } from "vitest";
import { App } from "../../App";
import { routes } from "../../routes";
import { Rules } from "../../store/rules";
import { Store } from "../../store/Store";
import { median, withinBudget } from "../../test/budget";
import { largeBudget } from "../../test/large";
import type { Network } from "../../test/Network";
import { mockModule } from "../../test/page";

const FRAME = 16;
const CATEGORY = "Category 7 of the budget";

let network: Network;
let bytes: Uint8Array;
beforeAll(async () => {
  network = await largeBudget();
  bytes = new TextEncoder().encode(JSON.stringify({ ...network.now(), today: "2026-12-15" }));
}, 60_000);
beforeEach(() => localStorage.clear());

/** Budget in the whole app, on five years of 60 categories. */
async function open() {
  const store = new Store(await Rules.start(await mockModule()), network, bytes);
  const router = createMemoryRouter(routes, { initialEntries: ["/budget/2026-12"] });
  render(<App router={router} store={store} />);
  await screen.findByRole("region", { name: "Categories" });
}

/** The median of what the steps take, without the first ones, which warm the code up. */
function each(count: number, step: (at: number) => void): number {
  const times = Array.from({ length: count + 5 }, (_, at) => {
    const before = performance.now();
    step(at);
    return performance.now() - before;
  });
  return median(times.slice(5));
}

test("a key in the form that assigns", async () => {
  await open();
  fireEvent.click(screen.getByRole("button", { name: new RegExp(`^${CATEGORY}`) }));
  fireEvent.click(await screen.findByRole("button", { name: "Assign" }));
  const field = await screen.findByRole("textbox", { name: "Amount to assign" });
  await withinBudget("A key in the form that assigns", FRAME, async () =>
    each(40, (at) => {
      fireEvent.change(field, { target: { value: `${at + 1}+0.5` } });
    }),
  );
  expect(screen.getByText(/^Leaves .* in Category 7 of the budget\.$/)).toBeDefined();
});

test("an amount typed in place, and Enter", async () => {
  await open();
  fireEvent.click(screen.getByRole("radio", { name: "Figures" }));
  const fields = screen.getAllByRole<HTMLInputElement>("textbox", { name: /^Assigned to/ });
  expect(fields).toHaveLength(60);
  const type = (at: number) => {
    const field = fields[at % fields.length] as HTMLInputElement;
    fireEvent.change(field, { target: { value: `${1000 + at}` } });
    return field;
  };
  await withinBudget("A key in Assigned", FRAME, async () => each(30, (at) => void type(at)));
  await withinBudget("Enter in Assigned, shown", FRAME, async () => {
    const times = Array.from({ length: 25 }, (_, at) => {
      const field = type(at);
      field.focus();
      const before = performance.now();
      fireEvent.keyDown(field, { key: "Enter" });
      return performance.now() - before;
    });
    return median(times.slice(5));
  });
  expect(fields[24]?.value).toBe("1\u202f024.00");
});
