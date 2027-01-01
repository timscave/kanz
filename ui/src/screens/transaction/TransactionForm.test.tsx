import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test, vi } from "vitest";
import type { Found } from "../../store";
import { openApp, press } from "../../test/page";

const CAFE = 502;
const SUPERMARCHE = 501;
const PHARMACIE = 503;
const TO_SAVINGS = "Transferred 500.00 from Cash to Savings";

const drawer = (name: string) => screen.findByRole("region", { name });
const NEW = { name: "New transaction" };
const modal = () => screen.findByRole("dialog", NEW);
const isAdding = () => screen.queryByRole("dialog", NEW) !== null;
/** The browser asks an open dialog to close, which jsdom does not. */
const pressEsc = () =>
  act(async () => {
    screen.getByRole("dialog", NEW).dispatchEvent(new Event("cancel", { cancelable: true }));
  });
const field = (name: string) => screen.getByRole<HTMLInputElement>("textbox", { name });
/** In what is open: Home has a field for the category too. */
const choice = (name: string) =>
  within(
    document.querySelector<HTMLElement>(".modal, .drawer") as HTMLElement,
  ).getByRole<HTMLInputElement>("combobox", { name });
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });
const said = (text: string) =>
  waitFor(() => expect(screen.getByRole("status").textContent).toContain(text));
const cash = () => screen.getByRole("link", { name: /^Cash/ }).textContent;

/** The app at an address, with a person at its keyboard. */
async function open(at: string) {
  const user = userEvent.setup();
  const app = await openApp(at);
  await screen.findByRole("heading", { level: 1 });
  const undo = async (did: string) => {
    await press(user, within(screen.getByRole("status")).getByRole("button", { name: "Undo" }));
    await said(`Undone: ${did}`);
  };
  return { user, undo, ...app };
}

test("N opens the form on any screen, and it adds what was spent from the keyboard alone", async () => {
  const { user, undo } = await open("/");
  await user.keyboard("n");
  await modal();
  expect(document.activeElement).toBe(field("Amount"));
  await user.keyboard("120+35.50");
  expect(screen.getByText("155.50 MAD")).toBeDefined();
  await user.click(choice("Title"));
  await user.keyboard("caf{ArrowDown}{Enter}");
  expect(choice("Title").value).toBe("Café du coin");
  expect(choice("Category").value).toBe("Eating out");
  await user.keyboard("{Enter}");
  const did = "Added −155.50 for Café du coin in Eating out";
  await said(did);
  expect(isAdding()).toBe(false);
  expect(cash()).toBe("Cash 1\u202f594.50");
  await undo(did);
  expect(cash()).toBe("Cash 1\u202f750.00");
});

test("the amount says what it is before anything is typed, in the format of Settings", async () => {
  const { user, store } = await open("/spending");
  await user.click(button("Add transaction"));
  expect(screen.getByText("Amount", { selector: ".modal label" })).toBeDefined();
  expect(field("Amount").value).toBe("");
  expect(field("Amount").placeholder).toBe("0.00");
  await act(async () => {
    await store.run("update_settings", { numbers: "1 234,56" });
  });
  expect(field("Amount").placeholder).toBe("0,00");
});

test("a title is what was typed, and no category is needed", async () => {
  const { user, undo } = await open("/spending?account=1");
  await user.click(button("Add transaction"));
  await user.type(field("Amount"), "20");
  // The café that is offered is not taken for it.
  await user.type(choice("Title"), "Caf{Enter}");
  const did = "Added −20.00 for Caf, with no category yet";
  await said(did);
  await undo(did);
});

test("income goes to Ready to assign", async () => {
  const { user, undo } = await open("/accounts/3");
  await user.keyboard("n");
  await user.click(screen.getByRole("radio", { name: "Income" }));
  expect(choice("Category").value).toBe("Ready to assign");
  expect(choice("Account").value).toBe("Current account");
  await user.type(field("Amount"), "300{Enter}");
  const did = "Added 300.00 to Ready to assign";
  await said(did);
  await undo(did);
});

test("a transfer has two accounts, and no category within the budget", async () => {
  const { user, undo } = await open("/spending");
  await user.keyboard("n500");
  await user.click(screen.getByRole("radio", { name: "Transfer" }));
  expect(screen.queryByRole("combobox", { name: "Category" })).toBeNull();
  await user.click(button("Add"));
  expect((await screen.findByRole("alert")).textContent).toBe("Choose the account it goes to.");
  await user.click(choice("To"));
  await user.keyboard("sav{Enter}{Enter}");
  await said(TO_SAVINGS);
  await undo(TO_SAVINGS);
});

test("what was typed stays when the form closes, until it is cancelled", async () => {
  const { user } = await open("/spending");
  await user.keyboard("n45");
  await user.type(choice("Title"), "Lunch");
  await pressEsc();
  expect(isAdding()).toBe(false);
  await user.keyboard("gb");
  await screen.findByRole("heading", { level: 1, name: /Budget|2026/ });
  await user.keyboard("n");
  await modal();
  expect(field("Amount").value).toBe("45");
  expect(choice("Title").value).toBe("Lunch");
  await user.click(button("Cancel"));
  await user.keyboard("n");
  await modal();
  expect(field("Amount").value).toBe("");
});

test("what is refused is told in the form, which stays open", async () => {
  const { user } = await open("/spending");
  await user.keyboard("n{Enter}");
  expect((await screen.findByRole("alert")).textContent).toContain("Enter an amount.");
  expect(screen.getAllByRole("alert")).toHaveLength(1);
  await user.type(field("Amount"), "4 dollars{Enter}");
  expect((await screen.findByRole("alert")).textContent).toContain('"4 dollars" is not an amount.');
  await user.type(field("Amount"), "5");
  expect(screen.queryByRole("alert")).toBeNull();
});

test("a split tells what is left until its lines make the amount", async () => {
  const { user, undo } = await open("/spending");
  await user.keyboard("n100");
  await user.click(button("Split over categories"));
  const lines = within(screen.getByRole("group", { name: "Categories" }));
  await user.click(lines.getByRole("combobox", { name: "Category 1" }));
  await user.keyboard("groc{Enter}");
  await user.type(lines.getByRole("textbox", { name: "Amount 1" }), "60");
  await waitFor(() =>
    expect(screen.getByRole("status").textContent).toBe(
      "40.00 is still to split. Together they make 100.00.",
    ),
  );
  await user.click(button("Add a line"));
  await user.click(button("Remove line 3"));
  await user.click(lines.getByRole("combobox", { name: "Category 2" }));
  await user.keyboard("house{Enter}");
  await user.type(lines.getByRole("textbox", { name: "Amount 2" }), "40{Enter}");
  const did = "Added −100.00, split over Groceries and Household";
  await said(did);
  await undo(did);
});

test("a transaction opens as the form, and only what changed is sent", async () => {
  const { user, undo, server, router } = await open(`/spending?open=${CAFE}`);
  await drawer("Café du coin");
  expect(field("Amount").value).toBe("64.00");
  expect(screen.getByText(/available this month/).textContent).toBe(
    "Eating out has −120.00 available this month.",
  );
  expect(screen.getByRole<HTMLInputElement>("radio", { name: "Transfer" }).disabled).toBe(true);
  const call = vi.spyOn(server, "call");
  await user.clear(field("Amount"));
  await user.type(field("Amount"), "70{Enter}");
  const did = "Changed −70.00 for Café du coin in Eating out, it was −64.00";
  await said(did);
  const [, input] = call.mock.calls.find(([name]) => name === "edit_transaction") ?? [];
  expect(input).toMatchObject({ transaction: CAFE, amount: "70" });
  expect(Object.keys(input ?? {})).not.toContain("category");
  expect(router.state.location.search).toBe("");
  await undo(did);
});

test("saving a transaction as it was closes it and changes nothing", async () => {
  const { user, store } = await open(`/spending?open=${CAFE}`);
  await drawer("Café du coin");
  const { version } = store.status();
  await user.click(button("Save"));
  expect(screen.queryByRole("region")).toBeNull();
  expect(store.status().version).toBe(version);
});

test("one that needs a category opens at that field", async () => {
  const { user, undo } = await open(`/spending?open=${PHARMACIE}`);
  await drawer("Pharmacie Atlas");
  expect(document.activeElement).toBe(choice("Category"));
  await user.keyboard("med{Enter}{Enter}");
  const did = "Put −85.00 for Pharmacie Atlas in Medical";
  await said(did);
  await undo(did);
});

test("one of before its account was reconciled is deleted like any other", async () => {
  const { user, undo } = await open(`/spending?open=${SUPERMARCHE}`);
  await drawer("Supermarché");
  expect(field("Amount").disabled).toBe(false);
  await user.click(button("Delete"));
  const did = "Deleted −642.50 for Supermarché, split over Groceries and Household";
  await said(did);
  await undo(did);
});

test("a split is put in one category", async () => {
  const { user, undo } = await open(`/spending?open=${SUPERMARCHE}`);
  await drawer("Supermarché");
  await user.click(button("Use one category"));
  expect(choice("Category").value).toBe("Groceries");
  await user.click(button("Save"));
  const did = "Put −642.50 for Supermarché in Groceries";
  await said(did);
  await undo(did);
});

test("a transaction is deleted, found among the deleted ones and restored", async () => {
  const { user, server, router } = await open(`/spending?open=${CAFE}`);
  await drawer("Café du coin");
  // The recorded lists do not change with a write, so the test says what the server would.
  let deleted: string | null = null;
  const call = server.call;
  vi.spyOn(server, "call").mockImplementation(async (name, input) => {
    const reply = await call(name, input);
    if (name !== "find_transactions" || !input.transaction) return reply;
    const { transactions, ...rest } = reply.result as Found;
    return { result: { ...rest, transactions: transactions.map((one) => ({ ...one, deleted })) } };
  });
  deleted = "2026-12-15";
  await user.click(button("Delete"));
  await said("Deleted −64.00 for Café du coin in Eating out");
  expect(router.state.location.search).toBe("");

  await act(() => router.navigate(`/spending?show=deleted&open=${CAFE}`));
  await screen.findByText("Deleted 15 Dec");
  expect(button("Deleted").getAttribute("aria-pressed")).toBe("true");
  await user.click(button("Restore"));
  await said("Restored −64.00 for Café du coin in Eating out");
});

test("a change of somebody else is told before it is written over", async () => {
  const { user, server, store, router } = await open(`/spending?open=${CAFE}`);
  await drawer("Café du coin");
  await server.call("edit_transaction", { transaction: CAFE, title: "Café du coin with a friend" });
  await waitFor(() => expect(store.status().undo?.did).toContain("Café du coin"));
  await user.clear(field("Amount"));
  await user.type(field("Amount"), "70{Enter}");
  // The form had closed already, so the notice tells it, and what was typed is there again.
  await screen.findByRole("alert");
  await act(() => router.navigate(`/spending?open=${CAFE}`));
  await drawer("Café du coin");
  expect(field("Amount").value).toBe("70");
  await user.click(button("Save"));
  await said("Changed −70.00 for Café du coin");
});

test("one is added from another screen with the keyboard alone, and the focus is back", async () => {
  const { user, undo } = await open("/goals");
  const row = await screen.findByRole("button", { name: /^Vacation/ });
  row.focus();
  await user.keyboard("n");
  await modal();
  // In the order they are typed: the amount, the title, the category, the split, the date, the account.
  await user.keyboard("42{Tab}Bread{Tab}groc{Enter}");
  expect(choice("Category").value).toBe("Groceries");
  await user.keyboard("{Tab}");
  expect(document.activeElement).toBe(button("Split over categories"));
  await user.tab();
  expect(document.activeElement).toBe(screen.getByLabelText("Date"));
  choice("Account").focus();
  await user.keyboard("curr{Enter}{Enter}");
  const did = "Added −42.00 for Bread in Groceries";
  await said(did);
  expect(isAdding()).toBe(false);
  expect(document.activeElement).toBe(row);
  await undo(did);
});

test("what is typed in the screen's own form is there after one was added over it", async () => {
  const { user, undo } = await open(`/spending?open=${CAFE}`);
  await drawer("Café du coin");
  const title = choice("Title");
  await user.clear(title);
  await user.type(title, "Breakfast");
  await user.tab();
  await user.click(button("Split over categories"));
  await user.click(button("Use one category"));
  await user.keyboard("n");
  await modal();
  await user.keyboard("9{Enter}");
  const did = "Added −9.00, with no category yet";
  await said(did);
  // The same field, and not one that was filled again.
  expect(title.isConnected).toBe(true);
  expect(title.value).toBe("Breakfast");
  expect(document.activeElement).toBe(button("Split over categories"));
  await undo(did);
});
