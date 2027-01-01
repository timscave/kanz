import { screen, waitFor, within } from "@testing-library/react";
import userEvent, { type UserEvent } from "@testing-library/user-event";
import { beforeEach, expect, test, vi } from "vitest";
import type { Problem } from "../../store";
import { openApp } from "../../test/page";

// What Budget remembers on this computer is not there for the next test.
beforeEach(() => localStorage.clear());

const DECEMBER = "/budget/2026-12";

/** An amount as the page writes it, from one that is typed: "-1 250.00". */
const written = (amount: string) =>
  amount.replace("-", "\u2212").replace(/(\d) (?=\d)/g, "$1\u202f");

async function open(at = DECEMBER) {
  const app = await openApp(at);
  await screen.findByRole("heading", { level: 1 });
  await screen.findByRole("region", { name: "Categories" });
  const address = () => app.router.state.location.pathname + app.router.state.location.search;
  return { ...app, user: userEvent.setup(), address };
}

const list = () => within(screen.getByRole("region", { name: "Categories" }));
const row = (name: string) => list().getByRole("button", { name: new RegExp(`^${name}\\b`) });
/** The row of a category that has this much available. */
const rowWith = (name: string, available: string) => {
  const end = written(available).replace(".", "\\.");
  return list().findByRole("button", {
    name: new RegExp(`^${name}\\b.*(?<![\\d\\u202f\\u2212])${end}$`),
  });
};
const rows = () =>
  list()
    .getAllByRole("listitem")
    .map((one) => within(one).getByRole("button"));
const group = (name: string) => list().getByRole("button", { name });
const drawer = (name: string) => screen.findByRole("region", { name });
const button = (name: string | RegExp) => screen.getByRole<HTMLButtonElement>("button", { name });
const readyToAssign = async (amount: string) =>
  waitFor(() =>
    expect(document.querySelector("header")?.textContent).toContain(
      `${written(amount)} ready to assign`,
    ),
  );
const title = (name: string) => screen.findByRole("heading", { level: 1, name });
const popover = (name: string) => screen.findByRole("dialog", { name });
/** Tab, until the button with this name has the focus. */
async function tabTo(user: UserEvent, name: string | RegExp) {
  const wanted = button(name);
  for (let tabs = 0; tabs < 40 && document.activeElement !== wanted; tabs += 1) await user.tab();
  expect(document.activeElement).toBe(wanted);
}
const undo = "{Control>}z{/Control}";

test("the month, its groups and what is available in each category", async () => {
  await open();
  await title("December 2026");
  await readyToAssign("1 250.00");
  expect(list().getAllByRole("heading", { level: 2 })).toHaveLength(18);
  expect(rows()).toHaveLength(50);
  await rowWith("Groceries", "340.00");
  await rowWith("Eating out", "-120.00");
  list().getByRole("button", { name: /643\.00 more\sneeded/ });
  list().getByRole("button", { name: /^Home insurance of\s1.440\.00/ });
});

test("a filter keeps the groups as headings and is a step to go back from", async () => {
  const { user, address, router } = await open();
  await user.click(button("Overspent 2"));
  await waitFor(() => expect(rows()).toHaveLength(2));
  expect(address()).toBe(`${DECEMBER}?show=overspent`);
  expect(
    list()
      .getAllByRole("heading", { level: 2 })
      .map((one) => one.textContent),
  ).toEqual(["Everyday", "Work"]);
  await router.navigate(-1);
  await waitFor(() => expect(rows()).toHaveLength(50));
});

test("a filter that finds nothing says so, and shows all again", async () => {
  const { user } = await open("/budget/2026-10?show=overspent");
  screen.getByText("No category is overspent.");
  await user.click(button("Show all"));
  await waitFor(() => expect(rows()).toHaveLength(50));
});

test("a group folds, keeps the focus, and is still folded the next time", async () => {
  const app = await open();
  group("Everyday").focus();
  await app.user.keyboard("{Enter}");
  expect(list().queryByRole("button", { name: /^Groceries/ })).toBeNull();
  expect(document.activeElement).toBe(group("Everyday"));
  expect(group("Everyday").getAttribute("aria-expanded")).toBe("false");
  app.unmount();
  const { user } = await open();
  await user.click(group("Everyday"));
  expect(row("Groceries")).toBeDefined();
});

test("a filter shows what it finds in a folded group too", async () => {
  const { user } = await open();
  await user.click(group("Everyday"));
  await user.click(button("Overspent 2"));
  await rowWith("Eating out", "-120.00");
});

test("the arrows and the keys go to the months around", async () => {
  const { user, address } = await open();
  await user.click(button("Next month"));
  await title("January 2027");
  expect(address()).toBe("/budget/2027-01");
  await user.keyboard("{ArrowLeft}{ArrowLeft}");
  await title("November 2026");
  await user.keyboard("{ArrowRight}");
  await title("December 2026");
});

test("a month that does not exist leads to this one", async () => {
  await openApp("/budget/hello");
  await screen.findByText("There is no such month.");
  await userEvent.click(button("This month"));
  await title("December 2026");
});

test("a new budget has no categories, and the way to add them", async () => {
  const { router } = await openApp("/budget", "started");
  await title("December 2026");
  screen.getByText("There are no categories yet.");
  await readyToAssign("5 000.00");
  expect(screen.queryByRole("button", { name: "Cover overspending" })).toBeNull();
  await userEvent.click(button("Add them in Settings"));
  await waitFor(() => expect(router.state.location.pathname).toBe("/settings/categories"));
});

test("a category opens in a drawer with its facts, its cover and its transactions", async () => {
  const { user, address, router } = await open();
  row("Eating out").focus();
  await user.keyboard("{Enter}");
  const opened = within(await drawer("Eating out"));
  const id = new URLSearchParams(router.state.location.search).get("open");
  expect(address()).toBe(`${DECEMBER}?open=${id}`);
  opened.getByText("Target: 600.00 every month");
  opened.getByText("Cover 120.00 from");
  opened.getByRole("button", { name: /^Emergency fund/ });
  opened.getByText("Left as it is, it comes out of January’s Ready to assign.");
  opened.getByText("4 transactions");
  const link = opened.getByRole("link", { name: /^Pizzeria Roma.*9 Dec.*Current account/ });
  expect(link.getAttribute("href")).toMatch(/\/spending\?open=\d+$/);
  await user.keyboard("{Escape}");
  await waitFor(() => expect(address()).toBe(DECEMBER));
  expect(screen.queryByRole("region", { name: "Eating out" })).toBeNull();
  expect(document.activeElement).toBe(row("Eating out"));
});

test("a category without a transaction, and one that needs nothing", async () => {
  const { user } = await open();
  await user.click(row("Family loan"));
  within(await drawer("Family loan")).getByText("No transactions");
  await user.click(row("Groceries"));
  const opened = within(await drawer("Groceries"));
  opened.getByRole("heading", { name: "Assigned before" });
  opened.getByText("November");
});

test("an open category that does not exist opens nothing", async () => {
  await open(`${DECEMBER}?open=999`);
  expect(screen.queryByRole("button", { name: "Close" })).toBeNull();
});

test("A assigns to the category with the focus, says what it leaves, and can be undone", async () => {
  const { user, address } = await open();
  row("Eating out").focus();
  await user.keyboard("a");
  const field = await screen.findByRole<HTMLInputElement>("textbox", { name: "Amount to assign" });
  expect(document.activeElement).toBe(field);
  expect(field.value).toBe("120.00");
  screen.getByText(/^Leaves 1.130\.00 ready to assign and 0\.00 in Eating out\.$/);
  await user.clear(field);
  await user.type(field, "100+50{Enter}");
  await rowWith("Eating out", "30.00");
  await readyToAssign("1 100.00");
  expect(screen.queryByRole("textbox", { name: "Amount to assign" })).toBeNull();
  expect(document.activeElement).toBe(row("Eating out"));
  expect(address()).toBe(DECEMBER);
  await user.keyboard(undo);
  await rowWith("Eating out", "-120.00");
  await readyToAssign("1 250.00");
});

test("Assign, Move money and Cover are done from the drawer with the keyboard alone", async () => {
  const { user, address } = await open();
  row("Eating out").focus();
  await user.keyboard("{Enter}");
  const at = address();
  await tabTo(user, "Assign");
  await user.keyboard("{Enter}");
  await popover("Assign to Eating out");
  await user.keyboard("20{Enter}");
  await rowWith("Eating out", "-100.00");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(document.activeElement).toBe(row("Eating out"));

  // Enter goes back into the drawer that is open.
  await user.keyboard("{Enter}");
  expect(document.activeElement).toBe(await drawer("Eating out"));
  await tabTo(user, "Another category");
  await user.keyboard("{Enter}");
  const cover = within(await popover("Cover Eating out"));
  expect(cover.getByRole<HTMLInputElement>("textbox", { name: "Amount" }).value).toBe("100.00");
  await user.keyboard("Vacation{Enter}{Enter}");
  await rowWith("Eating out", "0.00");
  expect(document.activeElement).toBe(row("Eating out"));

  await user.keyboard("{Enter}");
  await tabTo(user, "Move money");
  await user.keyboard("{Enter}");
  await popover("Move money to Eating out");
  // It asks for the category first, as the amount is there already.
  await user.keyboard("{Shift>}{Tab}{/Shift}50{Tab}Vacation{Enter}{Enter}");
  await rowWith("Eating out", "50.00");
  expect(document.activeElement).toBe(row("Eating out"));
  expect(address()).toBe(at);
});

test("Esc and Cancel close a form with nothing done, and the focus is where it was", async () => {
  const { user, store } = await open();
  const { version } = store.status();
  row("Groceries").focus();
  await user.keyboard("a5{Escape}");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(document.activeElement).toBe(row("Groceries"));
  await user.keyboard("m{Escape}{Enter}");
  await drawer("Groceries");
  await tabTo(user, "Move money");
  await user.keyboard("{Enter}");
  await popover("Move money from Groceries");
  await tabTo(user, "Cancel");
  await user.keyboard("{Enter}");
  expect(document.activeElement).toBe(button("Move money"));
  expect(store.status().version).toBe(version);
});

test("the arrows walk the rows, the drawer follows, and Back leaves it in one step", async () => {
  const { user, address, router } = await open();
  row("Groceries").focus();
  await user.keyboard("{ArrowDown}");
  expect(address()).toBe(DECEMBER);
  await user.keyboard("{Enter}");
  expect(document.activeElement).toBe(await drawer("Fuel"));
  row("Fuel").focus();
  await user.keyboard("{ArrowDown}");
  await drawer("Eating out");
  expect(screen.queryByRole("region", { name: "Fuel" })).toBeNull();
  expect(document.activeElement).toBe(row("Eating out"));
  await user.keyboard("a");
  await popover("Assign to Eating out");
  await user.keyboard("{Escape}{ArrowDown}");
  await drawer("Household");
  await user.keyboard("{Escape}");
  await waitFor(() => expect(address()).toBe(DECEMBER));
  expect(document.activeElement).toBe(row("Household"));
  await router.navigate(-1);
  await drawer("Household");
  await router.navigate(-1);
  await waitFor(() => expect(address()).toBe(DECEMBER));
  await waitFor(() => expect(screen.queryByRole("region", { name: "Household" })).toBeNull());
});

test("an address opens its category, also in a folded group, with its forms", async () => {
  const first = await open();
  await first.user.click(row("Fuel"));
  await drawer("Fuel");
  const at = first.address();
  await first.user.click(group("Everyday"));
  first.unmount();
  const { user } = await open(at);
  expect(document.activeElement).toBe(await drawer("Fuel"));
  expect(list().queryByRole("button", { name: /^Fuel/ })).toBeNull();
  await user.keyboard("a10{Enter}");
  await readyToAssign("1 240.00");
  expect(document.activeElement).toBe(await drawer("Fuel"));
});

test("a form does not come back once another month was gone to", async () => {
  const { user, router } = await open();
  await user.click(row("Fuel"));
  await user.click(button("Assign"));
  await router.navigate("/budget/2026-11?open=17");
  await title("November 2026");
  expect(screen.queryByRole("dialog")).toBeNull();
  await router.navigate(-1);
  await title("December 2026");
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("an amount that cannot be read is told and not saved, and Esc closes the form first", async () => {
  const { user, store } = await open();
  const { version } = store.status();
  await user.click(row("Groceries"));
  await user.click(button("Assign"));
  await user.type(screen.getByRole("textbox", { name: "Amount to assign" }), "12o{Enter}");
  expect(
    screen.getByRole("textbox", { name: "Amount to assign" }).getAttribute("aria-invalid"),
  ).toBe("true");
  screen.getByText(/"12o" is not an amount/);
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("textbox", { name: "Amount to assign" })).toBeNull();
  await drawer("Groceries");
  expect(store.status().version).toBe(version);
});

test("a form says itself why it was refused, and stays open", async () => {
  const { user, store } = await open();
  row("Fuel").focus();
  await user.keyboard("a10");
  // As when the page cannot tell, and the server does.
  const problem = { code: "stale", message: "It changed since." } as Problem;
  const run = vi.spyOn(store, "run").mockImplementationOnce((_name, _input, options) => {
    const isQuiet = () => typeof options?.quiet === "function" && options.quiet(problem);
    const answer = Promise.resolve().then(() => {
      expect(isQuiet()).toBe(true);
      return { problem };
    });
    return Object.assign(answer, { predicted: undefined });
  });
  await user.keyboard("{Enter}");
  const form = within(await popover("Assign to Fuel"));
  await form.findByText("It changed since.");
  await user.keyboard("{Enter}");
  expect(run).toHaveBeenCalledTimes(2);
  await rowWith("Fuel", "200.00");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(document.activeElement).toBe(row("Fuel"));
});

test("M moves money from another category, and can be undone", async () => {
  const { user } = await open();
  row("Eating out").focus();
  await user.keyboard("m");
  const moving = within(await popover("Move money to Eating out"));
  const from = moving.getByRole("combobox", { name: "From" });
  expect(document.activeElement).toBe(from);
  await user.click(button("Move"));
  screen.getByText("Choose a category.");
  await user.type(from, "Vacation{Enter}");
  await screen.findByText(/^Leaves 6.080\.00 in Vacation and 0\.00 in Eating out\.$/);
  await user.click(button("Move"));
  await rowWith("Eating out", "0.00");
  await rowWith("Vacation", "6 080.00");
  expect(document.activeElement).toBe(row("Eating out"));
  await user.keyboard(undo);
  await rowWith("Vacation", "6 200.00");
});

test("money that a category has is moved from it, or to it when asked", async () => {
  const { user } = await open();
  await user.click(row("Groceries"));
  await user.click(button("Move money"));
  await popover("Move money from Groceries");
  await user.type(screen.getByRole("textbox", { name: "Amount" }), "40");
  await user.type(screen.getByRole("combobox", { name: "To" }), "Fuel{Enter}");
  await screen.findByText("Leaves 300.00 in Groceries and 230.00 in Fuel.");
  await user.click(button("Move money to it instead"));
  await screen.findByText("Leaves 150.00 in Fuel and 380.00 in Groceries.");
  await user.click(button("Cancel"));
  await rowWith("Groceries", "340.00");
});

test("a suggestion covers what is overspent, and can be undone", async () => {
  const { user } = await open();
  await user.click(row("Eating out"));
  await user.click(within(await drawer("Eating out")).getByRole("button", { name: /^Vacation/ }));
  await rowWith("Eating out", "0.00");
  await rowWith("Vacation", "6 080.00");
  expect(document.activeElement).toBe(row("Eating out"));
  await user.keyboard(undo);
  await rowWith("Eating out", "-120.00");
});

test("one target is funded from the drawer, and can be undone", async () => {
  const { user } = await open();
  await user.click(row("Family loan"));
  await user.click(button("Fund this month 643.00"));
  await rowWith("Family loan", "2 143.00");
  await user.keyboard(undo);
  await rowWith("Family loan", "1 500.00");
});

test("Fund targets and Cover overspending act on the month, and can be undone", async () => {
  const { user } = await open();
  await user.click(button(/^Fund targets 1.041\.00$/));
  await readyToAssign("209.00");
  expect(button("Fund targets").disabled).toBe(true);
  await user.keyboard(undo);
  await readyToAssign("1 250.00");
  expect(button("Cover overspending").title).not.toBe("");
  await user.click(button("Cover overspending"));
  await rowWith("Eating out", "0.00");
  await rowWith("Software subscriptions", "0.00");
  expect(button("Cover overspending").disabled).toBe(true);
  await user.keyboard(undo);
  await rowWith("Eating out", "-120.00");
});

test("a category is pinned to Home and taken off again", async () => {
  const { user } = await open();
  await user.click(row("Eating out"));
  await user.click(button("Pin to Home"));
  await user.click(await screen.findByRole("button", { name: "Take off Home" }));
  await screen.findByRole("button", { name: "Pin to Home" });
});

test("a month with nothing assigned starts from the amounts of the last one", async () => {
  const { user } = await open("/budget/2027-01");
  screen.getByText("Nothing is assigned in January 2027 yet.");
  await user.click(button("Assign last month’s amounts"));
  await waitFor(() => expect(screen.queryByText(/^Nothing is assigned/)).toBeNull());
  await user.keyboard(undo);
  await screen.findByText("Nothing is assigned in January 2027 yet.");
});

const assigned = (name: string) =>
  screen.getByRole<HTMLInputElement>("textbox", { name: `Assigned to ${name}` });

test("Figures is remembered, and Assigned is typed in place", async () => {
  const app = await open();
  await app.user.click(screen.getByRole("radio", { name: "Figures" }));
  app.unmount();
  const { user } = await open();
  await user.click(assigned("Groceries"));
  await user.keyboard("3300+100{Enter}");
  expect(assigned("Groceries").value).toBe(written("3 400.00"));
  expect(document.activeElement).toBe(assigned("Fuel"));
  await readyToAssign("1 150.00");
  await user.keyboard("850{Tab}");
  expect(assigned("Fuel").value).toBe("850.00");
  expect(document.activeElement).toBe(assigned("Eating out"));
  await user.keyboard("{Shift>}{Tab}{/Shift}");
  expect(document.activeElement).toBe(assigned("Fuel"));
  await readyToAssign("1 100.00");
  await user.keyboard(undo);
  await waitFor(() => expect(assigned("Fuel").value).toBe("800.00"));
  await user.keyboard(undo);
  await readyToAssign("1 250.00");
});

test("in Figures an amount that cannot be read stays, and Esc puts back what it was", async () => {
  const { user, store } = await open();
  await user.click(screen.getByRole("radio", { name: "Figures" }));
  const { version } = store.status();
  await user.click(assigned("Groceries"));
  await user.keyboard("33oo{Enter}");
  expect(document.activeElement).toBe(assigned("Groceries"));
  expect(assigned("Groceries").value).toBe("33oo");
  screen.getByRole("alert");
  await user.keyboard("{Escape}");
  expect(assigned("Groceries").value).toBe(written("3 300.00"));
  await user.keyboard("{Enter}");
  expect(document.activeElement).toBe(assigned("Fuel"));
  expect(store.status().version).toBe(version);
});

test("in Figures Esc goes from an amount to its category, where the keys of the list are", async () => {
  const { user } = await open();
  await user.click(screen.getByRole("radio", { name: "Figures" }));
  await user.click(assigned("Groceries"));
  await user.keyboard("{Escape}");
  const row = document.activeElement;
  expect(row?.closest("li")?.contains(assigned("Groceries"))).toBe(true);
  await user.keyboard("{Shift>}{Tab}{/Shift}");
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Everyday" }));
  await user.keyboard("{Tab}");
  expect(document.activeElement).toBe(row);
  await user.keyboard("{ArrowDown}{Enter}");
  await screen.findByRole("region", { name: "Fuel" });
});

test("in Figures A on another row than the open one opens the form, and the drawer comes along", async () => {
  const { user, address } = await open();
  await user.click(screen.getByRole("radio", { name: "Figures" }));
  await user.click(assigned("Fuel"));
  await user.keyboard("{Escape}{Enter}");
  await drawer("Fuel");
  const at = address();
  await user.click(assigned("Groceries"));
  await user.keyboard("{Escape}a");
  await popover("Assign to Groceries");
  await drawer("Groceries");
  expect(address()).not.toBe(at);
  await user.keyboard("5{Enter}");
  await readyToAssign("1 245.00");
});

test("an amount that was emptied is nothing", async () => {
  const { user } = await open();
  await user.click(screen.getByRole("radio", { name: "Figures" }));
  await user.click(assigned("Fuel"));
  await user.keyboard("{Delete}{Enter}");
  expect(assigned("Fuel").value).toBe("0.00");
  await readyToAssign("2 050.00");
});
