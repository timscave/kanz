import { act, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { MemoryRouter } from "react-router";
import { beforeAll, expect, test } from "vitest";
import { median, withinBudget } from "../test/budget";
import { largeBudget } from "../test/large";
import type { Network } from "../test/Network";
import { mockModule } from "../test/page";
import { useAmount, usePreview, useRead } from ".";
import { StoreContext } from "./context";
import { Rules } from "./rules";
import { Store } from "./Store";

const FRAME = 16;
/** What the server has for a read. The page has no more. */
const READ = 5;
/** Of the second and a half from a cold start to Home. */
const LOAD = 100;

const CATEGORY = "Category 7 of the budget";
let network: Network;
let bytes: Uint8Array;
beforeAll(async () => {
  network = await largeBudget();
  bytes = new TextEncoder().encode(JSON.stringify({ ...network.now(), today: "2026-12-15" }));
  const cells = (network.now().snapshot as { category_months: unknown[] }).category_months;
  expect(cells.length).toBeGreaterThan(3500);
}, 60_000);

const newRules = async () => Rules.start(await mockModule());
const newStore = async () => new Store(await newRules(), network, bytes);

/** The median of what the steps take, without the first ones, which warm the code up. */
function each(count: number, step: (at: number) => void): number {
  const times = Array.from({ length: count + 5 }, (_, at) => {
    const before = performance.now();
    step(at);
    return performance.now() - before;
  });
  return median(times.slice(5));
}

test("loading five years", async () => {
  await withinBudget(`Loading ${Math.round(bytes.length / 1024)} KB`, LOAD, async () => {
    const rules = await newRules();
    const before = performance.now();
    rules.load(bytes);
    return performance.now() - before;
  });
});

test.each([
  ["get_month", {}],
  ["get_month", { month: "2022-03" }],
  ["get_overview", {}],
  ["get_category", { category: CATEGORY }],
  ["get_setup", {}],
  ["list_goals", {}],
  ["spending_report", {}],
  ["income_report", {}],
  ["search", { text: "category" }],
])("%s %j", async (name, input) => {
  const rules = await newRules();
  rules.load(bytes);
  const question = { read: { name, input } };
  expect(rules.ask(question)).toHaveProperty("ok");
  await withinBudget(`${name} ${JSON.stringify(input)}, read`, READ, async () =>
    each(20, () => void rules.ask(question)),
  );
});

/** Every category of the month as a row, the overview, and a form with its preview. */
function Budget() {
  const month = useRead("get_month", { month: "2026-12" }).data;
  const overview = useRead("get_overview", {}).data;
  const [typed, setTyped] = useState("");
  const { amount } = useAmount(typed);
  const { result } = usePreview("assign", amount && { category: CATEGORY, amount: typed });
  return (
    <>
      <h1>{overview?.ready_to_assign.text}</h1>
      <input aria-label="Amount" value={typed} onChange={(event) => setTyped(event.target.value)} />
      <output aria-label="Preview">{result?.effect.ready_to_assign.after.text}</output>
      <ul>
        {month?.groups.flatMap((group) =>
          group.categories.map((one) => (
            <li key={one.id}>
              {one.name} {one.assigned.text} {one.available.text}
            </li>
          )),
        )}
      </ul>
    </>
  );
}

async function openBudget() {
  const store = await newStore();
  render(
    <StoreContext value={store}>
      <MemoryRouter>
        <Budget />
      </MemoryRouter>
    </StoreContext>,
  );
  return store;
}

test("a keystroke in a form with a preview", async () => {
  await openBudget();
  const field = screen.getByLabelText("Amount");
  await withinBudget("A keystroke in a form with a preview", FRAME, async () =>
    each(40, (at) => {
      fireEvent.change(field, { target: { value: `${at + 1}+0.5` } });
    }),
  );
  expect(screen.getByLabelText("Preview").textContent).not.toBe("");
});

test("a write, shown", async () => {
  await withinBudget("A write, shown on 60 categories", FRAME, async () => {
    const store = await openBudget();
    const time = each(15, (at) => {
      act(() => void store.run("assign", { category: CATEGORY, amount: 1000 + at }));
    });
    expect(screen.getByText(/^Category 7 .* 1 019\.00/)).toBeDefined();
    store.close();
    document.body.replaceChildren();
    return time;
  });
});
