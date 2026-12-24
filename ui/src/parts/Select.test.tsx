import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { expect, test, vi } from "vitest";
import { Select, type SelectOption } from "./Select";

const OPTIONS: readonly SelectOption[] = [
  { id: 1, name: "Groceries", words: "340.00" },
  { id: 2, name: "Vacation" },
  { id: 3, name: "Car insurance" },
  { id: 4, name: "Café du coin" },
];

function Field({ onNew, start = 1 }: { onNew?: (name: string) => void; start?: number | null }) {
  const [value, setValue] = useState<number | string | null>(start);
  return (
    <>
      <Select label="Category" options={OPTIONS} value={value} onChange={setValue} onNew={onNew} />
      <button type="button">After</button>
    </>
  );
}
const field = () => screen.getByRole<HTMLInputElement>("combobox", { name: "Category" });
const names = () => screen.getAllByRole("option").map((option) => option.textContent);
const lit = () => document.getElementById(field().getAttribute("aria-activedescendant") ?? "");

test("typing filters, the arrows move, Enter takes the lit one", async () => {
  const user = userEvent.setup();
  render(<Field />);
  await user.tab();
  expect(screen.queryByRole("listbox")).toBeNull();
  await user.keyboard("ca");
  expect(names()).toEqual(["Car insurance", "Café du coin", "Vacation"]);
  expect(field().getAttribute("aria-expanded")).toBe("true");
  await user.keyboard("{ArrowDown}");
  expect(lit()?.textContent).toBe("Café du coin");
  expect(lit()?.getAttribute("aria-selected")).toBe("true");
  await user.keyboard("{ArrowUp}{ArrowUp}{Enter}");
  expect(field().value).toBe("Vacation");
  expect(screen.queryByRole("listbox")).toBeNull();
});

test("Down opens the whole list at the chosen one", async () => {
  const user = userEvent.setup();
  render(<Field start={3} />);
  await user.tab();
  await user.keyboard("{ArrowDown}");
  expect(names()).toHaveLength(4);
  expect(lit()?.textContent).toBe("Car insurance");
});

test("Tab takes what was typed for, and goes on", async () => {
  const user = userEvent.setup();
  render(<Field />);
  await user.tab();
  await user.keyboard("vac");
  await user.tab();
  expect(field().value).toBe("Vacation");
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "After" }));
});

test("Esc and leaving change nothing", async () => {
  const user = userEvent.setup();
  render(<Field />);
  await user.click(field());
  await user.keyboard("vac{Escape}");
  expect(field().value).toBe("Groceries");
  await user.keyboard("zzz");
  expect(screen.getByText("Nothing has this name.")).toBeTruthy();
  await user.click(screen.getByRole("button", { name: "After" }));
  expect(field().value).toBe("Groceries");
});

test("a click takes a line and leaves the focus in the field", async () => {
  const user = userEvent.setup();
  render(<Field />);
  await user.click(field());
  await user.click(screen.getByRole("option", { name: "Car insurance" }));
  expect(field().value).toBe("Car insurance");
  expect(document.activeElement).toBe(field());
});

test("a list that takes new names offers what was typed, unless it is there", async () => {
  const user = userEvent.setup();
  const onNew = vi.fn();
  render(<Field onNew={onNew} start={null} />);
  await user.click(field());
  await user.keyboard("cafe du coin");
  expect(names()).toEqual(["Café du coin"]);
  await user.clear(field());
  await user.keyboard("Caf");
  expect(names()).toEqual(["Café du coin", "Add “Caf”"]);
  await user.keyboard("{ArrowDown}{Enter}");
  expect(onNew).toHaveBeenCalledWith("Caf");
});
