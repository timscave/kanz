import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test } from "vitest";
import { openApp, press } from "../../test/page";

const list = () => screen.findByRole("list", { name: "Transactions" });
const rows = async () =>
  within(await list())
    .getAllByRole("button")
    .map((row) => row.getAttribute("aria-labelledby"))
    // A split has a button of its own in its row.
    .filter((id) => id !== null)
    .map((id) => document.getElementById(id)?.textContent);
const row = (name: RegExp) => screen.findByRole("button", { name });
const search = () => screen.getByRole<HTMLInputElement>("searchbox");
const said = (text: string) =>
  waitFor(() =>
    expect(screen.getAllByRole("status").map((one) => one.textContent)).toContainEqual(
      expect.stringContaining(text),
    ),
  );

test("every transaction of the month, newest first, each with its date", async () => {
  await openApp("/spending");
  await screen.findByText("44 transactions");
  const [first, second, third, fourth, fifth] = await rows();
  expect(first).toContain("Marché central");
  expect(first).toContain("Groceries");
  expect(first).toContain("−120.00");
  expect(second).toContain("Needs a category");
  expect(third).toContain("Sun 13");
  // The day is drawn once, and read with each of its lines.
  expect(fourth).toMatch(/^Sat 12Sat 12/);
  expect(fifth).toMatch(/^Sat 12(?!Sat 12)/);
  expect(fourth).toContain("Split, 2 categories");
  const header = screen.getByRole("banner").textContent;
  expect(header).toContain("51\u202f113.00 in the budget accounts");
});

test("filters, months and accounts are in the address, and Back goes through them", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/spending");
  await list();
  await user.click(screen.getByRole("button", { name: /^Needs a category 1/ }));
  await waitFor(async () => expect(await rows()).toHaveLength(1));
  expect(router.state.location.search).toBe("?show=needs_category");
  await user.click(screen.getByRole("button", { name: "All" }));
  await user.click(screen.getByRole("link", { name: "November 2026" }));
  await screen.findByText("55 transactions");
  expect(router.state.location.search).toBe("?month=2026-11");
  expect(screen.getByRole<HTMLInputElement>("combobox", { name: "Month" }).value).toBe("November");
  await router.navigate(-1);
  await screen.findByText("44 transactions");

  await user.click(screen.getByRole("combobox", { name: "Month" }));
  await user.click(screen.getByRole("option", { name: "All months" }));
  await waitFor(async () => {
    const [line] = within(await list()).getAllByRole("listitem");
    expect(line?.getAttribute("aria-setsize")).toBe("100");
  });
  expect(screen.getByRole("heading", { name: "December" })).toBeDefined();
  await user.click(screen.getByRole("combobox", { name: "Month" }));
  await user.click(screen.getByRole("option", { name: "December" }));
  await user.click(screen.getByRole("combobox", { name: "Account" }));
  await user.click(screen.getByRole("option", { name: "Cash" }));
  await screen.findByText("13 transactions");
  expect(router.state.location.search).toContain("account=1");
});

test("a search is in the address once it was typed, and offers the other months", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/spending");
  await list();
  await user.type(search(), "caf");
  await waitFor(async () => expect(await rows()).toHaveLength(2));
  expect(router.state.location.search).toBe("?text=caf");
  await user.clear(search());
  await user.type(search(), "nothing has this");
  await screen.findByText("Nothing is found for “nothing has this” in December.");
  await user.click(screen.getByRole("button", { name: "Look in all months" }));
  await screen.findByText("Nothing is found for “nothing has this”.");
  await router.navigate(-1);
  await screen.findByText("Nothing is found for “nothing has this” in December.");
  search().focus();
  await user.keyboard("{Escape}");
  await screen.findByText("44 transactions");
});

test("a list with nothing says so in a sentence", async () => {
  await openApp("/spending?show=deleted&month=all");
  await screen.findByText("Nothing is deleted.");
});

test("one that is not in the list opens too, and one that does not exist says so", async () => {
  const { router } = await openApp("/spending?show=needs_category&open=502");
  await screen.findByRole("region", { name: "Café du coin" });
  expect(await rows()).toHaveLength(1);
  await router.navigate("/spending?open=99999");
  expect((await screen.findByRole("alert")).textContent).toContain("no answer");
});

test("Enter opens a line, Esc closes it and the focus is back on it", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/spending");
  await list();
  await user.keyboard("{ArrowDown}");
  await user.keyboard("{ArrowDown}{ArrowDown}{Enter}");
  await screen.findByRole("region", { name: "Café du coin" });
  expect(router.state.location.search).toBe("?open=502");
  await user.keyboard("{Escape}");
  await waitFor(() => expect(screen.queryByRole("region")).toBeNull());
  expect(document.activeElement).toBe(await row(/^Sun 13.*Café du coin/));
});

test("the arrows walk the list and the drawer follows, and Enter goes into it", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/spending");
  await user.click(await row(/^Today.*Marché central/));
  await screen.findByRole("region", { name: "Marché central" });
  const amount = () => screen.getByRole<HTMLInputElement>("textbox", { name: "Amount" });
  expect(document.activeElement).toBe(amount());

  const first = await row(/^Today.*Marché central/);
  first.focus();
  await user.keyboard("{ArrowDown}{ArrowDown}");
  await screen.findByRole("region", { name: "Café du coin" });
  expect(router.state.location.search).toBe("?open=502");
  const cafe = await row(/^Sun 13.*Café du coin/);
  expect(document.activeElement).toBe(cafe);
  await user.keyboard("{Enter}");
  expect(document.activeElement).toBe(amount());
  expect(amount().value).toBe("64.00");
  await user.keyboard("{Escape}");
  await waitFor(() => expect(screen.queryByRole("region")).toBeNull());
  expect(document.activeElement).toBe(cafe);

  // The lines that were walked are one step of Back.
  await act(() => router.navigate(-1));
  await screen.findByRole("region", { name: "Café du coin" });
  await act(() => router.navigate(-1));
  await waitFor(() => expect(screen.queryByRole("region")).toBeNull());
});

test("a split shows its parts in place, by mouse and by keyboard", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/spending");
  const split = await row(/^Sat 12.*Supermarché.*Split, 2 categories/);
  const next = await row(/^Sat 12.*Station service/);
  const top = () => Number.parseFloat(next.closest("li")?.style.top ?? "");
  const folded = top();
  const parts = () => screen.queryByRole("list", { name: "Parts of Supermarché" });
  expect(split.getAttribute("aria-expanded")).toBe("false");
  expect(next.getAttribute("aria-expanded")).toBeNull();

  const words = await screen.findByRole("button", { name: "Split, 2 categories" });
  await user.click(words);
  expect(split.getAttribute("aria-expanded")).toBe("true");
  const lines = within(parts() as HTMLElement).getAllByRole("listitem");
  expect(lines.map((one) => one.textContent)).toEqual(["Groceries−560.00", "Household−82.50"]);
  expect(top()).toBeGreaterThan(folded);
  expect(router.state.location.search).toBe("");
  await user.click(words);
  expect(parts()).toBeNull();
  expect(top()).toBe(folded);

  split.focus();
  await user.keyboard("{ArrowRight}");
  expect(parts()).not.toBeNull();
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement).toBe(next);
  await user.keyboard("{ArrowRight}{ArrowUp}{ArrowLeft}");
  expect(parts()).toBeNull();
  expect(document.activeElement).toBe(split);
  await user.keyboard("{Enter}");
  await screen.findByRole("region", { name: "Supermarché" });
});

test("what another screen asked for is said in the bar, and can be taken off", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/spending?category=16&month=2026-12");
  await screen.findByText("6 transactions");
  expect(screen.getByText("In Groceries")).toBeDefined();
  await user.click(screen.getByRole("button", { name: "Take off Groceries" }));
  await screen.findByText("44 transactions");
  expect(router.state.location.search).toBe("?month=2026-12");
});

test("several are chosen from the keyboard and get a category in one change", async () => {
  const user = userEvent.setup();
  const { store } = await openApp("/spending");
  const first = await row(/^Today.*Marché central/);
  first.focus();
  await user.keyboard(" ");
  expect(document.activeElement).toBe(first);
  await user.keyboard("{Shift>}{ArrowDown}{/Shift}");
  await said("2 transactions");
  await user.type(screen.getByRole("combobox", { name: "Category" }), "Household{Enter}");
  await user.click(screen.getByRole("button", { name: "Give" }));
  await said("Put 2 transactions in Household");
  await waitFor(() => expect(screen.queryByRole("region")).toBeNull());
  await press(user, within(screen.getByRole("status")).getByRole("button", { name: "Undo" }));
  await waitFor(() => expect(store.status().redo?.did).toContain("Put 2 transactions"));
});

test("several are chosen with the pointer and get a category", async () => {
  const user = userEvent.setup();
  await openApp("/spending?open=502");
  await screen.findByRole("region", { name: "Café du coin" });
  await user.click(await screen.findByRole("checkbox", { name: /Pharmacie Atlas/ }));
  await user.keyboard("{Shift>}");
  await user.click(screen.getByRole("checkbox", { name: /Supermarché, Sat 12/ }));
  await user.keyboard("{/Shift}");
  await said("3 transactions");
  await user.click(screen.getByRole("combobox", { name: "Category" }));
  await user.keyboard("med{Enter}");
  await screen.findByText("1 transaction is split and stays as before.");
  await user.click(screen.getByRole("button", { name: "Give" }));
  const did = "Put 2 transactions in Medical";
  await said(did);
  await screen.findByRole("region", { name: "Café du coin" });
  await press(user, within(screen.getByRole("status")).getByRole("button", { name: "Undo" }));
  await said(`Undone: ${did}`);
});

test("Esc lets go of the chosen ones", async () => {
  const user = userEvent.setup();
  await openApp("/spending");
  (await row(/^Today.*Marché central/)).focus();
  await user.keyboard(" ");
  await screen.findByRole("region", { name: "Chosen transactions" });
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("region")).toBeNull();
});
