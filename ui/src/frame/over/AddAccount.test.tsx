import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test, vi } from "vitest";
import { openApp } from "../../test/page";

const setup = async () => {
  const user = userEvent.setup();
  const app = await openApp("/");
  await user.click(await screen.findByRole("button", { name: "Add account" }));
  const form = within(await screen.findByRole("dialog", { name: "Add account" }));
  const add = () => user.click(form.getByRole("button", { name: "Add the account" }));
  return { ...app, user, form, add };
};
const field = (form: ReturnType<typeof within>, name: string) =>
  form.getByRole("textbox", { name });

test("a new account opens, and what is in it goes to Ready to assign", async () => {
  const { user, form, add, router } = await setup();
  expect(document.activeElement).toBe(field(form, "Name"));
  await user.keyboard("Joint account");
  await user.type(field(form, "What is in it today"), "750");
  await add();
  await screen.findByRole("heading", { level: 1, name: "Joint account" });
  expect(router.state.location.pathname).toMatch(/^\/accounts\/\d+$/);
  await user.click(screen.getByRole("link", { name: "Budget" }));
  await screen.findByText("2 000.00");
});

test("a name that is missing or taken is told", async () => {
  const { user, form, add } = await setup();
  expect(form.getByRole("status").textContent).toBe("");
  await add();
  await waitFor(() => expect(form.getByRole("status").textContent).not.toBe(""));
  await user.type(field(form, "Name"), "Savings");
  await waitFor(() => expect(form.getByRole("status").textContent).toMatch(/Savings/));
});

test("a loan has its terms, and the category its payments come out of", async () => {
  const { user, form, add } = await setup();
  await user.type(field(form, "Name"), "Boat loan");
  await user.click(form.getByRole("radio", { name: "Loan" }));
  await user.type(field(form, "Still owed today"), "12 000");
  await user.type(field(form, "Payment each month"), "400");
  await user.type(field(form, "Interest"), "5");
  await user.type(
    form.getByRole("combobox", { name: "Payments come out of" }),
    "Family loan{Enter}",
  );
  await add();
  await screen.findByRole("heading", { level: 1, name: "Boat loan" });
});

test("money that was lent asks who owes it, and no category", async () => {
  const { user, form, add } = await setup();
  await user.type(field(form, "Name"), "Lent to a cousin");
  await user.click(form.getByRole("radio", { name: "Loan" }));
  await user.click(form.getByRole("radio", { name: "Money I lent" }));
  expect(form.queryByRole("combobox")).toBeNull();
  await user.type(field(form, "Still owed to you"), "500");
  await user.type(field(form, "Owed by"), "A cousin");
  await add();
  await screen.findByRole("heading", { level: 1, name: "Lent to a cousin" });
});

test("it is filled in and sent with the keys alone", async () => {
  const { user, form } = await setup();
  await user.keyboard("Boat loan");
  await user.tab({ shift: true });
  await user.keyboard("{ArrowRight}{ArrowRight}{ArrowRight}");
  expect(form.getByRole<HTMLInputElement>("radio", { name: "Loan" }).checked).toBe(true);
  // Name, still owed today, the kind of loan, the payment, its day, the interest.
  for (const typed of ["", "12000", "", "400", "5", "4"]) {
    await user.tab();
    if (typed) await user.keyboard(typed);
  }
  await user.keyboard("{Enter}");
  await screen.findByRole("heading", { level: 1, name: "Boat loan" });
});

test("a refusal of the server is told in the form, which stays", async () => {
  const { server, store, user, form, add } = await setup();
  const answers = server.call;
  vi.spyOn(server, "call").mockImplementation(async (name, input) => {
    if (name !== "manage_setup" || input.dry_run) return answers(name, input);
    return { opened: "sample-1", problem: { code: "refused", message: "The disk is full." } };
  });
  const run = store.run;
  // As when the page cannot tell what the server will say.
  vi.spyOn(store, "run").mockImplementation((...asked) => {
    const sent = run(...asked);
    return Object.assign(
      sent.then((outcome) => outcome),
      { predicted: undefined },
    );
  });
  await user.type(field(form, "Name"), "Joint account");
  await add();
  await waitFor(() => expect(form.getByRole("status").textContent).toBe("The disk is full."));
});

test("Esc closes it, and the focus goes back", async () => {
  const { user } = await setup();
  await user.keyboard("Joint account");
  // What the browser makes of Esc.
  act(() => {
    screen.getByRole("dialog").dispatchEvent(new Event("cancel", { cancelable: true }));
  });
  expect(screen.queryByRole("dialog", { name: "Add account" })).toBeNull();
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Add account" }));
});

test("one that is only queued has no number to open: the form closes and the notice says it waits", async () => {
  const { server, user, form, add, router } = await setup();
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
  await user.type(field(form, "Name"), "Joint account");
  await add();
  await screen.findByText(/^Queued until the main server answers: Added the account/);
  expect(screen.queryByRole("dialog", { name: "Add account" })).toBeNull();
  expect(router.state.location.pathname).toBe("/");
  expect(document.querySelector(".notice-undo")).toBeNull();
});
