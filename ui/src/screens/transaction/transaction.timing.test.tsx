import { fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { beforeAll, expect, test } from "vitest";
import type { TransactionView } from "../../store";
import { StoreContext } from "../../store/context";
import { Rules } from "../../store/rules";
import { Store } from "../../store/Store";
import { median, withinBudget } from "../../test/budget";
import { largeBudget } from "../../test/large";
import type { Network } from "../../test/Network";
import { mockModule } from "../../test/page";
import { TransactionForm } from "./TransactionForm";
import { TransactionList } from "./TransactionList";

const FRAME = 16;
const LINES = 30_000;
/** What a frame of a quick scroll moves: ten lines, or 18 600 px a second. */
const STEP = 310;
const NONE: ReadonlySet<number> = new Set();

const line = (id: number): TransactionView => ({
  id,
  account: { id: 1, name: "Current" },
  amount: { milli: -1_234_567_890, text: "−1\u202f234\u202f567.89" },
  cleared: "cleared",
  date: `2026-12-${String(28 - Math.floor(id / (LINES / 28))).padStart(2, "0")}`,
  date_text: "Tue 8",
  day_text: "Tue 8",
  kind: "normal",
  lines: [{ amount: { milli: -1, text: "" }, category: { id: 2, name: "Groceries" }, memo: "" }],
  memo: "Something for the week",
  needs_category: false,
  title: `Payee ${id}`,
});
const lines = Array.from({ length: LINES }, (_, id) => line(id));
const months = [{ month: "2026-12", name: "December", title: "December 2026", count: LINES }];

let network: Network;
beforeAll(async () => {
  network = await largeBudget();
}, 60_000);

async function show(element: React.ReactNode) {
  const bytes = new TextEncoder().encode(JSON.stringify(network.now()));
  const store = new Store(await Rules.start(await mockModule()), network, bytes);
  return render(
    <StoreContext value={store}>
      <MemoryRouter>{element}</MemoryRouter>
    </StoreContext>,
  );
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

test("scrolling 30 000 transactions", async () => {
  await show(
    <TransactionList
      lines={lines}
      months={months}
      onOpen={() => {}}
      chosen={NONE}
      onChoose={() => {}}
    />,
  );
  const list = screen.getByRole("list", { name: "Transactions" });
  let top = 0;
  list.getBoundingClientRect = () => ({ top: -top }) as DOMRect;
  await withinBudget("A quick scroll in 30 000 transactions, a frame", FRAME, async () =>
    each(60, () => {
      top += STEP;
      fireEvent.scroll(window);
    }),
  );
  expect(screen.getAllByRole("listitem").length).toBeLessThan(80);
});

test("a keystroke in the form, over five years and 300 payees", async () => {
  await show(<TransactionForm onClose={() => {}} />);
  const type = (field: HTMLElement, text: (at: number) => string) => () =>
    Promise.resolve(each(30, (at) => fireEvent.change(field, { target: { value: text(at) } })));
  const amount = screen.getByRole("textbox", { name: "Amount" });
  await withinBudget(
    "A key in the amount",
    FRAME,
    type(amount, (at) => `120+${at}`),
  );
  const payee = screen.getByRole("combobox", { name: "Payee" });
  const names = (at: number) => "payee".slice(0, (at % 5) + 1);
  await withinBudget("A key in the payee", FRAME, type(payee, names));
});
