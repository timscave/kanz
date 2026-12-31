import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { beforeAll, expect, test } from "vitest";
import type { TransactionView } from "../../store";
import { StoreContext } from "../../store/context";
import { Rules } from "../../store/rules";
import { Store } from "../../store/Store";
import { median, withinBudget } from "../../test/budget";
import { largeBudget } from "../../test/large";
import type { Network } from "../../test/Network";
import { mockModule, openApp } from "../../test/page";
import { TransactionForm } from "./TransactionForm";
import { TransactionList } from "./TransactionList";

const FRAME = 16;
/** Up to here a person takes an answer as immediate. */
const AT_ONCE = 100;
const LINES = 30_000;
/** What a frame of a quick scroll moves: ten lines, or 18 600 px a second. */
const STEP = 310;
const NONE: ReadonlySet<number> = new Set();

const line = (id: number): TransactionView => ({
  id,
  account: { id: 1, name: "Current" },
  amount: { milli: -1_234_567_890, text: "−1\u202f234\u202f567.89" },
  date: `2026-12-${String(28 - Math.floor(id / (LINES / 28))).padStart(2, "0")}`,
  date_text: "Tue 8",
  day_text: "Tue 8",
  kind: "normal",
  lines: [{ amount: { milli: -1, text: "" }, category: { id: 2, name: "Groceries" }, memo: "" }],
  needs_category: false,
  title: `Title ${id}`,
  untitled: false,
});
const lines = Array.from({ length: LINES }, (_, id) => line(id));
const months = [{ month: "2026-12", name: "December", title: "December 2026", count: LINES }];

let network: Network;
beforeAll(async () => {
  network = await largeBudget();
}, 60_000);

async function show(element: React.ReactNode) {
  const store = new Store(await Rules.start(await mockModule()), network, network.loaded());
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

test("a keystroke in the form, over five years and 300 titles", async () => {
  await show(<TransactionForm onClose={() => {}} />);
  const type = (field: HTMLElement, text: (at: number) => string) => () =>
    Promise.resolve(each(30, (at) => fireEvent.change(field, { target: { value: text(at) } })));
  const amount = screen.getByRole("textbox", { name: "Amount" });
  await withinBudget(
    "A key in the amount",
    FRAME,
    type(amount, (at) => `120+${at}`),
  );
  const title = screen.getByRole("combobox", { name: "Title" });
  const names = (at: number) => "title".slice(0, (at % 5) + 1);
  await withinBudget("A key in the title", FRAME, type(title, names));
});

test("a transaction that opens, the next one with an arrow, and a new one", async () => {
  await openApp("/spending");
  await screen.findByText("44 transactions");
  const titled = () => document.querySelector(".drawer h2")?.textContent;
  const timed = async (step: () => void, isDrawn: () => boolean) => {
    const before = performance.now();
    await act(async () => step());
    await waitFor(() => expect(isDrawn()).toBe(true));
    return performance.now() - before;
  };
  const all = async (step: () => Promise<number>) => {
    const times: number[] = [];
    for (let at = 0; at < 15; at += 1) times.push(await step());
    return median(times.slice(3));
  };
  const key = (name: string) => () =>
    void fireEvent.keyDown(document.activeElement ?? document.body, { key: name });
  const row = screen.getByRole("button", { name: /^Today.*Marché central/ });

  await withinBudget("Opening a transaction", AT_ONCE, () =>
    all(async () => {
      const took = await timed(
        () => void fireEvent.click(row),
        () => titled() === "Marché central",
      );
      await timed(key("Escape"), () => titled() === undefined);
      return took;
    }),
  );

  await timed(
    () => void fireEvent.click(row),
    () => titled() === "Marché central",
  );
  row.focus();
  let isDown = false;
  await withinBudget("The next transaction with an arrow", AT_ONCE, () =>
    all(() => {
      isDown = !isDown;
      const next = isDown ? "Pharmacie Atlas" : "Marché central";
      return timed(key(isDown ? "ArrowDown" : "ArrowUp"), () => titled() === next);
    }),
  );

  const isAdding = () => screen.queryByRole("dialog", { name: "New transaction" }) !== null;
  await withinBudget("Opening a new transaction", AT_ONCE, () =>
    all(async () => {
      const took = await timed(key("n"), isAdding);
      const dialog = within(screen.getByRole("dialog"));
      await act(async () => void fireEvent.click(dialog.getByRole("button", { name: "Cancel" })));
      await waitFor(() => expect(isAdding()).toBe(false));
      return took;
    }),
  );
});
