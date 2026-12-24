import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test, vi } from "vitest";
import type { Found } from "../../store";
import { openApp } from "../../test/page";

const CAFE = 547;
const SUPERMARCHE = 546;
const PHARMACIE = 549;
const TO_SAVINGS = "Transferred 500.00 from Cash to Savings";

const band = (name: string) => screen.findByRole("region", { name });
const field = (name: string) => screen.getByRole<HTMLInputElement>("textbox", { name });
/** In the band: Home has a field for the category too. */
const choice = (name: string) =>
  within(document.querySelector<HTMLElement>(".band") as HTMLElement).getByRole<HTMLInputElement>(
    "combobox",
    { name },
  );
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
    await user.click(within(screen.getByRole("status")).getByRole("button", { name: "Undo" }));
    await said(`Undone: ${did}`);
  };
  return { user, undo, ...app };
}

test("N opens the form on any screen, and it adds what was spent from the keyboard alone", async () => {
  const { user, undo } = await open("/");
  await user.keyboard("n");
  await band("New transaction");
  expect(document.activeElement).toBe(field("Amount"));
  await user.keyboard("120+35.50");
  expect(screen.getByText("155.50 MAD")).toBeDefined();
  await user.click(choice("Payee"));
  await user.keyboard("caf{Enter}");
  expect(choice("Payee").value).toBe("Café du coin");
  expect(choice("Category").value).toBe("Eating out");
  await user.keyboard("{Enter}");
  const did = "Added −155.50 at Café du coin in Eating out";
  await said(did);
  expect(screen.queryByRole("region", { name: "New transaction" })).toBeNull();
  expect(cash()).toBe("Cash 1\u202f594.50");
  await undo(did);
  expect(cash()).toBe("Cash 1\u202f750.00");
});

test("a new payee needs no key to be taken, and no category is needed", async () => {
  const { user, undo } = await open("/spending?account=1");
  await user.click(button("Add transaction"));
  await user.type(field("Amount"), "20");
  await user.type(choice("Payee"), "Kiosque");
  await user.click(field("Memo"));
  await user.keyboard("Water");
  await user.click(button("Add"));
  const did = "Added −20.00 at Kiosque, with no category yet";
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
  await user.type(field("Memo"), "Lunch");
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("region")).toBeNull();
  await user.keyboard("gb");
  await screen.findByRole("heading", { level: 1, name: /Budget|2026/ });
  await user.keyboard("n");
  await band("New transaction");
  expect(field("Amount").value).toBe("45");
  expect(field("Memo").value).toBe("Lunch");
  await user.click(button("Cancel"));
  await user.keyboard("n");
  await band("New transaction");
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
  await band("Café du coin");
  expect(field("Amount").value).toBe("64.00");
  expect(screen.getByText(/available this month/).textContent).toBe(
    "Eating out has −120.00 available this month.",
  );
  expect(screen.getByRole<HTMLInputElement>("radio", { name: "Transfer" }).disabled).toBe(true);
  const call = vi.spyOn(server, "call");
  await user.clear(field("Amount"));
  await user.type(field("Amount"), "70{Enter}");
  const did = "Changed −70.00 at Café du coin in Eating out, it was −64.00";
  await said(did);
  const [, input] = call.mock.calls.find(([name]) => name === "edit_transaction") ?? [];
  expect(input).toMatchObject({ transaction: CAFE, amount: "70" });
  expect(Object.keys(input ?? {})).not.toContain("category");
  expect(router.state.location.search).toBe("");
  await undo(did);
});

test("saving a transaction as it was closes it and changes nothing", async () => {
  const { user, store } = await open(`/spending?open=${CAFE}`);
  await band("Café du coin");
  const { version } = store.status();
  await user.click(button("Save"));
  expect(screen.queryByRole("region")).toBeNull();
  expect(store.status().version).toBe(version);
});

test("one that needs a category opens at that field", async () => {
  const { user, undo } = await open(`/spending?open=${PHARMACIE}`);
  await band("Pharmacie Atlas");
  expect(document.activeElement).toBe(choice("Category"));
  await user.keyboard("med{Enter}{Enter}");
  const did = "Put −85.00 at Pharmacie Atlas in Medical";
  await said(did);
  await undo(did);
});

test("a reconciled one is unlocked before its amount, date, account or mark change", async () => {
  const { user, undo } = await open(`/spending?open=${SUPERMARCHE}`);
  const form = within(await band("Supermarché"));
  const locked = ["Amount", "Date", "Account", "Cleared"];
  for (const name of locked) {
    const [one] = form.getAllByLabelText<HTMLInputElement>(name);
    expect(one?.disabled).toBe(true);
  }
  expect(field("Memo").disabled).toBe(false);
  expect(screen.queryByRole("button", { name: "Delete" })).toBeNull();
  expect(screen.getByText(/Its amount, date, account and cleared mark are locked/)).toBeDefined();

  await user.click(button("Unlock"));
  expect(field("Amount").disabled).toBe(false);
  await user.click(button("Delete"));
  const did = "Deleted −642.50 at Supermarché, split over Groceries and Household";
  await said(did);
  await undo(did);
});

test("the category of a reconciled one changes without unlocking it", async () => {
  const { user, undo } = await open(`/spending?open=${SUPERMARCHE}`);
  await band("Supermarché");
  await user.click(button("Use one category"));
  expect(choice("Category").value).toBe("Groceries");
  await user.click(button("Save"));
  const did = "Put −642.50 at Supermarché in Groceries";
  await said(did);
  await undo(did);
});

test("a transaction is deleted, found among the deleted ones and restored", async () => {
  const { user, server, router } = await open(`/spending?open=${CAFE}`);
  await band("Café du coin");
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
  await said("Deleted −64.00 at Café du coin in Eating out");
  expect(router.state.location.search).toBe("");

  await act(() => router.navigate(`/spending?show=deleted&open=${CAFE}`));
  await screen.findByText("Deleted 15 Dec");
  expect(button("Deleted").getAttribute("aria-pressed")).toBe("true");
  await user.click(button("Restore"));
  await said("Restored −64.00 at Café du coin in Eating out");
});

test("a change of somebody else is told before it is written over", async () => {
  const { user, server, store, router } = await open(`/spending?open=${CAFE}`);
  await band("Café du coin");
  await server.call("edit_transaction", { transaction: CAFE, memo: "With a friend" });
  await waitFor(() => expect(store.status().undo?.did).toContain("Café du coin"));
  await user.clear(field("Amount"));
  await user.type(field("Amount"), "70{Enter}");
  // The form had closed already, so the notice tells it, and what was typed is there again.
  await screen.findByRole("alert");
  await act(() => router.navigate(`/spending?open=${CAFE}`));
  await band("Café du coin");
  expect(field("Amount").value).toBe("70");
  await user.click(button("Save"));
  await said("Changed −70.00 at Café du coin");
});

test("what is opened in the screen takes the place of the form that adds", async () => {
  const { user } = await open("/spending");
  const row = await screen.findByRole("button", { name: /^Yesterday.*Pharmacie Atlas/ });
  await user.keyboard("n45");
  await band("New transaction");
  fireEvent.click(row);
  await band("Pharmacie Atlas");
  expect(screen.queryByRole("region", { name: "New transaction" })).toBeNull();
});
