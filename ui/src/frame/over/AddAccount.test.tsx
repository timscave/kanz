import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test, vi } from "vitest";
import { openApp } from "../../test/page";

const setup = async () => {
  const user = userEvent.setup();
  const app = await openApp("/");
  await user.click(await screen.findByRole("button", { name: "Add account" }));
  const band = within(await screen.findByRole("region", { name: "Add account" }));
  const add = () => user.click(band.getByRole("button", { name: "Add the account" }));
  return { ...app, user, band, add };
};
const field = (band: ReturnType<typeof within>, name: string) =>
  band.getByRole("textbox", { name });

test("a new account opens, and what is in it goes to Ready to assign", async () => {
  const { user, band, add, router } = await setup();
  expect(document.activeElement).toBe(field(band, "Name"));
  await user.keyboard("Joint account");
  await user.type(field(band, "What is in it today"), "750");
  await add();
  await screen.findByRole("heading", { level: 1, name: "Joint account" });
  expect(router.state.location.pathname).toMatch(/^\/accounts\/\d+$/);
  await user.click(screen.getByRole("link", { name: "Budget" }));
  await screen.findByText("2 000.00");
});

test("a name that is missing or taken is told", async () => {
  const { user, band, add } = await setup();
  expect(band.getByRole("status").textContent).toBe("");
  await add();
  await waitFor(() => expect(band.getByRole("status").textContent).not.toBe(""));
  await user.type(field(band, "Name"), "Savings");
  await waitFor(() => expect(band.getByRole("status").textContent).toMatch(/Savings/));
});

test("a loan has its terms, and the category its payments come out of", async () => {
  const { user, band, add } = await setup();
  await user.type(field(band, "Name"), "Boat loan");
  await user.click(band.getByRole("radio", { name: "Loan" }));
  await user.type(field(band, "Still owed today"), "12 000");
  await user.type(field(band, "Payment each month"), "400");
  await user.type(field(band, "Interest"), "5");
  await user.type(band.getByRole("combobox", { name: "Category" }), "Family loan{Enter}");
  await add();
  await screen.findByRole("heading", { level: 1, name: "Boat loan" });
});

test("money that was lent asks who owes it, and no category", async () => {
  const { user, band, add } = await setup();
  await user.type(field(band, "Name"), "Lent to a cousin");
  await user.click(band.getByRole("radio", { name: "Loan" }));
  await user.click(band.getByRole("radio", { name: "Money I lent" }));
  expect(band.queryByRole("combobox")).toBeNull();
  await user.type(field(band, "Still owed to you"), "500");
  await user.type(field(band, "Owed by"), "A cousin");
  await add();
  await screen.findByRole("heading", { level: 1, name: "Lent to a cousin" });
});

test("Esc closes it", async () => {
  const { user } = await setup();
  await user.keyboard("{Escape}");
  await waitFor(() => expect(screen.queryByRole("region", { name: "Add account" })).toBeNull());
});

test("one that is only queued has no number to open: the form closes and the notice says it waits", async () => {
  const { server, user, band, add, router } = await setup();
  const answers = server.call;
  vi.spyOn(server, "call").mockImplementation(async (name, input) => {
    if (name !== "manage_setup" || input.dry_run) return answers(name, input);
    const did = "Added the account Joint account";
    const result = { did, version: 1, queued: true, change: null, record: null, dry_run: false };
    return {
      opened: "sample-1",
      result: { ...result, effect: { accounts: [{ id: null }], notes: [] } },
    };
  });
  await user.type(field(band, "Name"), "Joint account");
  await add();
  await screen.findByText(/^Queued until the main server answers: Added the account/);
  expect(screen.queryByRole("region", { name: "Add account" })).toBeNull();
  expect(router.state.location.pathname).toBe("/");
  expect(document.querySelector(".notice-undo")).toBeNull();
});
