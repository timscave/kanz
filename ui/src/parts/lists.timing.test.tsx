import { fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { test } from "vitest";
import { MANY, TransactionRow } from "../gallery/scenes/SpendingScene";
import { median, withinBudget } from "../test/budget";
import { Select } from "./Select";
import { VirtualList } from "./VirtualList";

const KEYSTROKE = 16;

/** The median of what each step takes, without the first ones, which warm the code up. */
function keystrokes(steps: readonly (() => void)[]): number {
  const times = steps.map((step) => {
    const before = performance.now();
    step();
    return performance.now() - before;
  });
  return median(times.slice(5));
}

const OPTIONS = Array.from({ length: 60 }, (_, id) => ({
  id,
  name: `Category ${id} of the budget`,
  words: "1 000.00",
}));
function Field() {
  const [value, setValue] = useState<string | number>(3);
  return <Select label="Category" options={OPTIONS} value={value} onChange={setValue} />;
}

test("a keystroke in a select list over 60 options", async () => {
  render(<Field />);
  const field = screen.getByRole("combobox");
  field.focus();
  await withinBudget("A keystroke in a select list", KEYSTROKE, async () =>
    keystrokes(
      Array.from({ length: 40 }, (_, at) => () => {
        const value = "category".slice(0, (at % 8) + 1);
        fireEvent.change(field, { target: { value } });
      }),
    ),
  );
});

test("a key in a list of 30 000 transactions", async () => {
  render(
    <VirtualList
      label="Transactions"
      items={MANY}
      keyOf={(item) => item.id}
      row={(item, index) => (
        <TransactionRow one={item} before={MANY[index - 1]} onOpen={() => {}} />
      )}
    />,
  );
  document.querySelector<HTMLElement>('[data-row][tabindex="0"]')?.focus();
  const keys = ["ArrowDown", "ArrowDown", "PageDown", "ArrowUp", "End", "Home"];
  await withinBudget("A key in a list of 30 000 lines", KEYSTROKE, async () =>
    keystrokes(
      Array.from({ length: 60 }, (_, at) => () => {
        const key = keys[at % keys.length] ?? "ArrowDown";
        fireEvent.keyDown(document.activeElement ?? document.body, { key });
      }),
    ),
  );
});
