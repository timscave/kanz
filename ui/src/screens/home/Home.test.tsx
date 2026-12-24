import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test } from "vitest";
import { openApp } from "../../test/page";

const EATING_OUT = "/?open=cover-18";
const pane = (name: string) => screen.findByRole("region", { name });
const toDo = () => within(screen.getByRole("region", { name: "To do" }));
const current = () => {
  const row = document.querySelector('.home-list [aria-current="true"]');
  return row?.parentElement?.querySelector(".row-name")?.textContent;
};

test("the date, what is ready to assign, and what waits by its kind", async () => {
  await openApp("/");
  await screen.findByRole("heading", { level: 1, name: "Tuesday 15 December" });
  const kinds = toDo()
    .getAllByRole("heading", { level: 2 })
    .map((heading) => heading.textContent);
  expect(kinds).toEqual([
    "Needs a category",
    "Overspent",
    "Targets to fund",
    "Reconcile",
    "Pinned",
  ]);
  expect(current()).toBe("Pharmacie Atlas");
  await pane("Pharmacie Atlas");
});

test("an overspent category is covered, and the next thing takes its place", async () => {
  const user = userEvent.setup();
  await openApp(EATING_OUT);
  const open = within(await pane("Eating out"));
  open.getByText("420.00 spent of 300.00");
  open.getByText("Left as it is, it comes out of January’s Ready to assign.");
  await open.findByText("4 transactions");
  await user.click(open.getByRole("button", { name: /^Vacation/ }));
  await pane("Software subscriptions");
  expect(current()).toBe("Software subscriptions");
  // Its target still lacks what was spent from it.
  toDo().getByRole("button", { name: /Eating out.*180\.00/ });
  expect(document.activeElement).toBe(await pane("Software subscriptions"));
});

test("Undo brings it back, and what is open stays", async () => {
  const user = userEvent.setup();
  await openApp(EATING_OUT);
  await user.click(within(await pane("Eating out")).getByRole("button", { name: /^Vacation/ }));
  await pane("Software subscriptions");
  await screen.findByTitle("Undo: Covered Eating out with 120.00 from Vacation");
  await user.keyboard("{Control>}z{/Control}");
  await toDo().findByRole("button", { name: /Eating out.*−120\.00/ });
  expect(current()).toBe("Software subscriptions");
});

test("another category covers it, with what that leaves", async () => {
  const user = userEvent.setup();
  await openApp(EATING_OUT);
  const open = within(await pane("Eating out"));
  await user.click(open.getByRole("button", { name: "Another category" }));
  await user.type(open.getByRole("combobox"), "Grocer{Enter}");
  await open.findByText(/^Leaves /);
  await user.click(open.getByRole("button", { name: "Move" }));
  await pane("Software subscriptions");
});

test("a target is funded", async () => {
  const user = userEvent.setup();
  await openApp("/");
  await user.click(toDo().getByRole("button", { name: /New laptop/ }));
  const open = within(await pane("New laptop"));
  await user.click(open.getByRole("button", { name: "Fund this month, 200.00" }));
  await pane("Car insurance");
});

test("a transaction gets its category by choosing it", async () => {
  const user = userEvent.setup();
  await openApp("/");
  const open = within(await pane("Pharmacie Atlas"));
  await user.type(open.getByRole("combobox", { name: "Category" }), "Grocer{Enter}");
  await pane("Eating out");
  expect(toDo().queryByText("Needs a category")).toBeNull();
});

test("an account is reconciled in place", async () => {
  const user = userEvent.setup();
  await openApp("/");
  await user.click(toDo().getByRole("button", { name: /^Cash/ }));
  const open = within(await pane("Cash"));
  const real = () => open.getByRole("textbox", { name: "Real balance" });
  await user.type(real(), "1920{Enter}");
  await open.findByText("It differs by 170.00");
  open.getByRole("button", { name: "Add an adjustment, 170.00" });
  await user.click(open.getByRole("button", { name: "Check again" }));
  await user.clear(real());
  await user.type(real(), "1750{Enter}");
  await waitFor(() => expect(toDo().queryByRole("button", { name: /^Cash/ })).toBeNull());
  expect(current()).not.toBe("Cash");
  expect(document.activeElement?.getAttribute("aria-label")).toBe(current());
});

test("the list is walked with the arrows, and Enter opens", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/");
  await pane("Pharmacie Atlas");
  toDo()
    .getByRole("button", { name: /Pharmacie Atlas/ })
    .focus();
  await user.keyboard("{ArrowDown}{Enter}");
  await pane("Eating out");
  expect(router.state.location.search).toBe("?open=cover-18");
});

test("the latest changes can be undone and lead to History", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/");
  const changes = within(await pane("Latest changes"));
  await waitFor(() => expect(changes.getAllByRole("listitem")).toHaveLength(3));
  await user.click(changes.getByRole("link", { name: "All changes" }));
  await waitFor(() => expect(router.state.location.pathname).toBe("/history"));
});

test("a pinned category opens in Budget", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/");
  await user.click(await screen.findByRole("link", { name: /Groceries/ }));
  await waitFor(() => expect(router.state.location.pathname).toBe("/budget/2026-12"));
  expect(router.state.location.search).toBe("?open=16");
});

test("with nothing to do it says so", async () => {
  const { store } = await openApp("/", "started");
  await act(() => store.run("reconcile", { account: "Current account", balance: "5000" }));
  await screen.findByText("Nothing waits for you.");
});
