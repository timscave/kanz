import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { createMemoryRouter } from "react-router";
import { beforeAll, beforeEach, expect, test } from "vitest";
import { App } from "../../App";
import { routes } from "../../routes";
import { Rules } from "../../store/rules";
import { Store } from "../../store/Store";
import type { Loaded } from "../../store/server";
import { median, withinBudget } from "../../test/budget";
import { largeBudget } from "../../test/large";
import type { Network } from "../../test/Network";
import { mockModule } from "../../test/page";

const FRAME = 16;
/** Up to here a person takes an answer as immediate. */
const AT_ONCE = 100;
const CATEGORY = "Category 7 of the budget";

let network: Network;
let loaded: Loaded;
beforeAll(async () => {
  network = await largeBudget();
  loaded = network.loaded("2026-12-15");
}, 60_000);
beforeEach(() => localStorage.clear());

/** Budget in the whole app, on five years of 60 categories. */
async function open() {
  const store = new Store(await Rules.start(await mockModule()), network, loaded);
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
  const form = within(screen.getByRole("dialog"));
  expect(form.getByText(/^Leaves .* in Category 7 of the budget\.$/)).toBeDefined();
});

test("an arrow that the drawer follows, and a form on the row", async () => {
  await open();
  const row = screen.getByRole("button", { name: new RegExp(`^${CATEGORY}`) });
  await act(async () => void fireEvent.click(row));
  row.focus();
  /** How long it takes until what the key brings is drawn. */
  const pressing = async (key: string, drawn: () => boolean) => {
    const before = performance.now();
    await act(async () => void fireEvent.keyDown(document.activeElement as Element, { key }));
    const took = performance.now() - before;
    expect(drawn()).toBe(true);
    return took;
  };
  const opened = () => document.querySelector(".drawer h2")?.textContent;
  await withinBudget("An arrow with a category open", AT_ONCE, async () => {
    const walk: number[] = [];
    for (let at = 0; at < 15; at += 1) {
      const was = opened();
      const key = at % 2 === 0 ? "ArrowDown" : "ArrowUp";
      walk.push(await pressing(key, () => opened() !== was));
    }
    return median(walk.slice(3));
  });
  await withinBudget("Opening a form on a row", AT_ONCE, async () => {
    const form: number[] = [];
    for (let at = 0; at < 15; at += 1) {
      form.push(await pressing("a", () => document.querySelector(".popover") !== null));
      await pressing("Escape", () => document.querySelector(".popover") === null);
    }
    return median(form.slice(3));
  });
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
