import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { expect, test, vi } from "vitest";
import { Filters } from "./Bar";
import { AmountField, Checkbox, DateField, SearchField, Segmented, Switch } from "./Fields";

function Amount() {
  const [value, setValue] = useState("");
  return <AmountField label="Amount" value={value} onChange={setValue} error="Type an amount." />;
}

function Big() {
  const [value, setValue] = useState("");
  return (
    <AmountField look="big" label="Amount" placeholder="0,00" value={value} onChange={setValue} />
  );
}

test("an amount is held as it was typed, and what is wrong is read with it", async () => {
  const user = userEvent.setup();
  render(<Amount />);
  const field = screen.getByLabelText<HTMLInputElement>("Amount");
  await user.type(field, "120+35.50");
  expect(field.value).toBe("120+35.50");
  expect(field.getAttribute("aria-invalid")).toBe("true");
  const error = document.getElementById(field.getAttribute("aria-describedby") ?? "");
  expect(error?.textContent).toBe("Type an amount.");
});

test("the amount of a transaction has its label in view, and a zero until something is typed", async () => {
  const user = userEvent.setup();
  render(<Big />);
  expect(screen.getByText("Amount", { selector: "label" })).toBeTruthy();
  const field = screen.getByLabelText<HTMLInputElement>("Amount");
  expect(field.placeholder).toBe("0,00");
  expect(field.value).toBe("");
  await user.type(field, "120");
  expect(field.value).toBe("120");
});

test("a day that is not chosen is asked for", () => {
  render(<DateField label="Date" value="" text="" onChange={() => {}} />);
  expect(screen.getByText("Choose a day").closest(".unset")).toBeTruthy();
});

test("a date is given as a plain date, and drawn as the text it came with", () => {
  const onChange = vi.fn();
  render(<DateField label="Date" value="2026-12-15" text="Today, 15 Dec" onChange={onChange} />);
  expect(screen.getByText("Today, 15 Dec")).toBeTruthy();
  fireEvent.change(screen.getByLabelText("Date"), { target: { value: "2026-12-13" } });
  expect(onChange).toHaveBeenCalledWith("2026-12-13");
});

test("Esc empties a search", async () => {
  const user = userEvent.setup();
  const onChange = vi.fn();
  render(<SearchField label="Search the changes" value="rent" onChange={onChange} />);
  await user.type(screen.getByRole("searchbox"), "{Escape}");
  expect(onChange).toHaveBeenLastCalledWith("");
});

test("one of a few, a switch and a box work from the keyboard", async () => {
  const user = userEvent.setup();
  const told = vi.fn();
  const kinds = [
    { id: "spending", name: "Spending" },
    { id: "income", name: "Income" },
  ];
  render(
    <>
      <Segmented label="Kind" options={kinds} value="spending" onChange={told} />
      <Switch label="On" checked={false} onChange={told} />
      <Checkbox label="Every year" checked onChange={told} />
      <Filters label="Show" options={kinds} value="income" onChange={told} />
    </>,
  );
  expect(screen.getByRole<HTMLInputElement>("radio", { name: "Spending" }).checked).toBe(true);
  await user.click(screen.getByRole("radio", { name: "Income" }));
  expect(told).toHaveBeenLastCalledWith("income");
  screen.getByRole("switch", { name: "On" }).focus();
  await user.keyboard(" ");
  expect(told).toHaveBeenLastCalledWith(true);
  screen.getByRole("checkbox", { name: "Every year" }).focus();
  await user.keyboard(" ");
  expect(told).toHaveBeenLastCalledWith(false);
  const current = screen.getByRole("button", { name: "Income" });
  expect(current.getAttribute("aria-pressed")).toBe("true");
  await user.click(screen.getByRole("button", { name: "Spending" }));
  expect(told).toHaveBeenLastCalledWith("spending");
});
