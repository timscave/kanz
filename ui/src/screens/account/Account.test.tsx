import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test } from "vitest";
import { openApp } from "../../test/page";

const header = () => screen.getByRole("banner").textContent;
const said = (text: string) =>
  waitFor(() => expect(screen.getByRole("status").textContent).toContain(text));
const balance = () => screen.getByRole<HTMLInputElement>("textbox", { name: "Real balance" });
const undo = (did: string) => async (user: ReturnType<typeof userEvent.setup>) => {
  await user.click(within(screen.getByRole("status")).getByRole("button", { name: "Undo" }));
  await said(`Undone: ${did}`);
};

test("an account shows what it holds, and what it held after each transaction", async () => {
  const { router } = await openApp("/accounts/1?open=547");
  await screen.findByText("13 transactions");
  expect(header()).toContain("1\u202f750.00 working balance");
  expect(header()).toContain("1\u202f955.00 cleared");
  expect(header()).toContain("Last reconciled 3 Dec");
  expect(screen.getByRole("button", { name: /^Today.*1\u202f750\.00.*−120\.00/ })).toBeDefined();
  expect(screen.getByRole("button", { name: /^Yesterday.*1\u202f870\.00.*−85\.00/ })).toBeDefined();
  await screen.findByRole("region", { name: "Café du coin" });
  await act(() => router.navigate("/accounts/3"));
  await screen.findByRole("heading", { level: 1, name: "Current account" });
});

test("a balance that matches locks what is cleared", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/accounts/1");
  await user.click(await screen.findByRole("button", { name: "Reconcile" }));
  expect(router.state.location.search).toBe("?open=reconcile");
  const band = await screen.findByRole("region", { name: "Reconcile Cash" });
  expect(document.activeElement).toBe(balance());
  await within(band).findByText("2 transactions");
  await user.keyboard("1955{Enter}");
  const did = "Reconciled Cash at 1\u202f955.00";
  await said(did);
  await waitFor(() => expect(screen.queryByRole("region")).toBeNull());
  expect(header()).toContain("Last reconciled 15 Dec");
  await undo(did)(user);
  expect(header()).toContain("Last reconciled 3 Dec");
});

test("a balance that differs says by how much and offers an adjustment", async () => {
  const user = userEvent.setup();
  await openApp("/accounts/1?open=reconcile");
  await screen.findByRole("region", { name: "Reconcile Cash" });
  await user.keyboard("1920{Enter}");
  await screen.findByRole("heading", { name: "It differs by 35.00" });
  expect(screen.getByText(/^You have/).textContent).toBe(
    "You have 1\u202f920.00. The app has 1\u202f955.00 cleared.",
  );
  await user.click(screen.getByRole("button", { name: "Check again" }));
  expect(balance().value).toBe("1920");
  await user.type(balance(), "{Enter}");
  await user.click(await screen.findByRole("button", { name: "Add an adjustment, −35.00" }));
  const did = "Reconciled Cash at 1\u202f920.00";
  await said(did);
  expect(header()).toContain("1\u202f920.00 cleared");
  await undo(did)(user);
  expect(header()).toContain("1\u202f955.00 cleared");
});

test("what is no amount is told, and what was typed is there again later", async () => {
  const user = userEvent.setup();
  await openApp("/accounts/1?open=reconcile");
  await screen.findByRole("region", { name: "Reconcile Cash" });
  await user.keyboard("much{Enter}");
  expect((await screen.findByRole("alert")).textContent).toContain('"much" is not an amount.');
  await user.keyboard("{Escape}");
  await user.click(screen.getByRole("button", { name: "Reconcile" }));
  await waitFor(() => expect(balance().value).toBe("much"));
});

test("a transaction not cleared yet opens from there, and Back returns", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/accounts/1?open=reconcile");
  await user.click(await screen.findByRole("link", { name: /Pharmacie Atlas/ }));
  await screen.findByRole("region", { name: "Pharmacie Atlas" });
  await act(() => router.navigate(-1));
  await screen.findByRole("region", { name: "Reconcile Cash" });
});

test("an account beside the budget takes no category, and a closed one is not reconciled", async () => {
  const user = userEvent.setup();
  const { store, router } = await openApp("/");
  const setup = (input: object) =>
    act(() => store.run("manage_setup", { what: "account", ...input } as never));
  const made = await setup({
    action: "add",
    name: "Shares",
    kind: "savings",
    on_budget: false,
    balance: 1_234_567.89,
  });
  expect(made.problem).toBeUndefined();
  const id = made.result?.record;
  await act(() => router.navigate(`/accounts/${id}`));
  await screen.findByRole("heading", { level: 1, name: "Shares" });
  expect(header()).toContain("1\u202f234\u202f567.89 working balance");
  expect(header()).toContain("Beside the budget");
  expect(screen.queryByRole("button", { name: /^Needs a category/ })).toBeNull();
  await user.keyboard("n");
  await screen.findByText("Shares is beside the budget, so it takes no category.");
  expect(screen.queryByRole("combobox", { name: "Category" })).toBeNull();
  await user.keyboard("{Escape}");

  const emptied = await act(() =>
    store.run("transfer", { from: "Shares", to: "Savings", amount: "1234567.89" }),
  );
  expect(emptied.problem).toBeUndefined();
  const closed = await setup({ action: "close", target: id });
  expect(closed.problem).toBeUndefined();
  await waitFor(() => expect(header()).toContain("Closed"));
  expect(screen.queryByRole("button", { name: "Reconcile" })).toBeNull();
});

test("a loan has its own screen, and a number that is no account says so", async () => {
  const { router } = await openApp("/accounts/75");
  await screen.findByRole("heading", { level: 1, name: "Car loan" });
  expect(screen.queryByRole("button", { name: "Reconcile" })).toBeNull();
  await act(() => router.navigate("/accounts/9999"));
  await screen.findByText("There is no such account.");
});
