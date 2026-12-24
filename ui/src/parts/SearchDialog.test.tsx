import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { expect, test, vi } from "vitest";
import { SearchDialog } from "./SearchDialog";

const SECTIONS = [
  { title: "Categories", hits: [{ id: "1", name: "Car insurance", words: "Car" }] },
  { title: "Payees", hits: [] },
  {
    title: "Accounts",
    hits: [
      { id: "2", name: "Cash", words: "Account", figure: { milli: 1_750_000, text: "1 750.00" } },
    ],
  },
];

function Search({ onOpen, onTransactions, onClose }: Record<string, () => void>) {
  const [text, setText] = useState("ca");
  const nothing = () => {};
  return (
    <SearchDialog
      text={text}
      onText={setText}
      sections={SECTIONS}
      onOpen={onOpen ?? nothing}
      onTransactions={onTransactions ?? nothing}
      onClose={onClose ?? nothing}
    />
  );
}

test("it is a dialog with its field ready, and sections that have a name", () => {
  render(<Search />);
  expect(screen.getByRole("dialog", { name: "Search" })).toBeTruthy();
  expect(document.activeElement).toBe(screen.getByRole("combobox", { name: "Search" }));
  expect(screen.getAllByRole("group").map((one) => one.getAttribute("aria-label"))).toEqual([
    "Categories",
    "Accounts",
  ]);
});

test("the arrows go through the sections, Enter opens, Ctrl Enter shows the transactions", async () => {
  const user = userEvent.setup();
  const onOpen = vi.fn();
  const onTransactions = vi.fn();
  render(<Search onOpen={onOpen} onTransactions={onTransactions} />);
  await user.keyboard("{ArrowDown}{ArrowDown}{Enter}");
  expect(onOpen).toHaveBeenCalledWith(expect.objectContaining({ name: "Cash" }));
  await user.keyboard("{ArrowUp}{Control>}{Enter}{/Control}");
  expect(onTransactions).toHaveBeenCalledWith(expect.objectContaining({ name: "Car insurance" }));
});

test("Esc and a click beside it close it", async () => {
  const user = userEvent.setup();
  const onClose = vi.fn();
  render(<Search onClose={onClose} />);
  const dialog = screen.getByRole("dialog");
  // The browser turns Esc into this event.
  dialog.dispatchEvent(new Event("cancel", { cancelable: true }));
  expect(onClose).toHaveBeenCalledTimes(1);
  await user.click(screen.getByText("Categories"));
  expect(onClose).toHaveBeenCalledTimes(1);
  await user.click(dialog);
  expect(onClose).toHaveBeenCalledTimes(2);
});
