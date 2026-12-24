import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { expect, test } from "vitest";
import { Band, BandTitle } from "./Band";
import { AmountField } from "./Fields";
import { Select } from "./Select";

const OPTIONS = [
  { id: 1, name: "Groceries" },
  { id: 2, name: "Vacation" },
];

function Screen({ form = false }: { form?: boolean }) {
  const [open, setOpen] = useState<string>();
  const [from, setFrom] = useState<number | string>(1);
  return (
    <>
      {["Fuel", "Rent"].map((name) => (
        <button key={name} type="button" onClick={() => setOpen(name)}>
          {name}
        </button>
      ))}
      {open && (
        <Band key={open} label={open} onClose={() => setOpen(undefined)}>
          <BandTitle title={open} />
          <div>
            {form && <AmountField autoFocus label="Amount" value="1" onChange={() => {}} />}
            <Select label="From" options={OPTIONS} value={from} onChange={setFrom} />
          </div>
          <div />
        </Band>
      )}
    </>
  );
}
const opener = (name: string) => screen.getByRole("button", { name });

test("the focus goes into the band and back out on Esc", async () => {
  const user = userEvent.setup();
  render(<Screen />);
  opener("Fuel").focus();
  await user.keyboard("{Enter}");
  expect(document.activeElement).toBe(screen.getByRole("region", { name: "Fuel" }));
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("region")).toBeNull();
  expect(document.activeElement).toBe(opener("Fuel"));
});

test("a form starts at its first field, and the cross gives the focus back", async () => {
  const user = userEvent.setup();
  render(<Screen form />);
  await user.click(opener("Rent"));
  expect(document.activeElement).toBe(screen.getByLabelText("Amount"));
  await user.click(screen.getByRole("button", { name: "Close" }));
  expect(document.activeElement).toBe(opener("Rent"));
});

test("opening another goes back to that one", async () => {
  const user = userEvent.setup();
  render(<Screen />);
  await user.click(opener("Fuel"));
  await user.click(opener("Rent"));
  expect(screen.getByRole("region", { name: "Rent" })).toBe(document.activeElement);
  await user.keyboard("{Escape}");
  expect(document.activeElement).toBe(opener("Rent"));
});

test("Esc closes an open list first, and the band after", async () => {
  const user = userEvent.setup();
  render(<Screen />);
  await user.click(opener("Fuel"));
  await user.click(screen.getByRole("combobox"));
  expect(screen.getByRole("listbox")).toBeTruthy();
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("listbox")).toBeNull();
  expect(screen.getByRole("region", { name: "Fuel" })).toBeTruthy();
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("region")).toBeNull();
});
