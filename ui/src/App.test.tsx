import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { createMemoryRouter } from "react-router";
import { expect, onTestFinished, test, vi } from "vitest";
import { App } from "./App";
import type { MockServer } from "./mock/MockServer";
import { routes } from "./routes";
import type { Problem } from "./store";
import { Rules } from "./store/rules";
import { Store } from "./store/Store";
import { type Follower, NoBudget, type Server } from "./store/server";
import { mockModule, openSample } from "./test/page";

/** The app on the sample, with a server that can go on with another budget, or be started again. */
async function openSwapping(at: string, next: "started" | "new" = "started") {
  const [one, two] = [(await openSample()).server, (await openSample(next)).server];
  let served: { readonly of: MockServer; readonly opened: string } = { of: one, opened: "a-1" };
  let follower: Follower | undefined;
  let missing: NoBudget | undefined;
  /** What an answer waits for, once the server has done its write. */
  let held: Promise<unknown> | undefined;
  const call = vi.fn<Server["call"]>(async (name, input) => {
    const { of, opened } = served;
    const reply = { ...(await of.call(name, input)), opened };
    await held;
    return reply;
  });
  const server: Server = {
    snapshot: async () => {
      if (missing) throw missing;
      return { ...(await served.of.snapshot()), opened: served.opened };
    },
    follow: (_, __, one) => {
      follower = one;
      queueMicrotask(() => one.connected(true));
      return () => {};
    },
    call,
  };
  const store = new Store(await Rules.start(await mockModule()), server, await server.snapshot());
  onTestFinished(() => store.close());
  const router = createMemoryRouter(routes, { initialEntries: [at] });
  render(<App router={router} store={store} />);
  const serve = (next: typeof served) =>
    act(async () => {
      served = next;
      follower?.restart();
    });
  return {
    store,
    router,
    call,
    /** Keeps the answers back until the function it gives back is called. */
    hold: () => {
      let release = () => {};
      held = new Promise<void>((done) => (release = done));
      return () =>
        act(async () => {
          release();
          held = undefined;
        });
    },
    startAgain: () => {
      missing = undefined;
      return serve({ of: one, opened: "a-2" });
    },
    /** The server is there and has no budget. */
    lose: (problem: Problem) => {
      missing = new NoBudget(problem);
      return act(async () => {
        follower?.restart();
      });
    },
    replace: () => serve({ of: two, opened: "b-3" }),
  };
}

const place = ({ state }: Awaited<ReturnType<typeof openSwapping>>["router"]) =>
  state.location.pathname + state.location.search;
const title = () => screen.queryByRole<HTMLInputElement>("combobox", { name: "Title" });
const REPLACED = "The budget was replaced by another one.";
const LOST = `${REPLACED} What you were changing is not in it, so make the change again if you still want it.`;
const told = () => screen.queryByRole("alert")?.textContent;

const add = async () => {
  fireEvent.click(await screen.findByRole("button", { name: /add transaction/i }));
  return waitFor(() => {
    const field = title();
    if (!field) throw new Error("There is no form.");
    return field;
  });
};

test("a form stays when the server was started again, and closes for another budget (R49, R52)", async () => {
  const { router, startAgain, replace } = await openSwapping("/budget");
  fireEvent.change(await add(), { target: { value: "Market" } });
  await startAgain();
  expect(title()?.value).toBe("Market");
  expect(told()).toBeUndefined();

  await replace();
  expect(title()).toBeNull();
  expect(place(router)).toBe("/budget");
  expect(told()).toBe(LOST);
  // What was typed was about the budget before.
  expect((await add()).value).toBe("");
});

test("a budget that is not there any more is not shown, until it is there again (R4)", async () => {
  const { router, lose } = await openSwapping("/budget");
  await add();
  const [message, next] = ["Another file was put in the place of kanz.db.", "Start Kanz again."];
  await lose({ code: "no_budget", message, next });
  expect(told()).toBe(message + next);
  // Nothing of it can be looked at or changed.
  expect(screen.queryByRole("button")).toBeNull();
  expect(screen.queryByRole("navigation")).toBeNull();

  await lose({ code: "no_budget", message: "It is on its way." });
  await waitFor(() => expect(told()).toBe("It is on its way."), { timeout: 3000 });
  expect(place(router)).toBe("/budget");
});

test("a budget that comes back is shown without a new start of the page (R4)", async () => {
  const { router, lose, startAgain } = await openSwapping("/budget");
  await lose({ code: "no_budget", message: "It is on its way." });
  expect(screen.queryByRole("navigation")).toBeNull();
  await startAgain();
  await screen.findByRole("button", { name: /add transaction/i }, { timeout: 3000 });
  expect(place(router)).toBe("/budget");
  expect(told()).toBeUndefined();
});

test("an address that names a record is left with its budget (R52)", async () => {
  const { router, replace } = await openSwapping("/goals?open=74&change=yes");
  await screen.findAllByRole("region", { name: /./ });
  await replace();
  expect(place(router)).toBe("/goals");
  // Nothing was being changed.
  expect(told()).toBe(REPLACED);

  const account = await openSwapping("/accounts/1");
  await account.replace();
  expect(place(account.router)).toBe("/");
});

test("an undo from a list says what the list had seen (R49)", async () => {
  const { store, call } = await openSwapping("/history?open=667");
  const seen = store.status().version;
  const band = within(await screen.findByRole("region", { name: /^Moved 300\.00/ }));
  fireEvent.click(await band.findByRole("button", { name: "Undo this change" }));
  await waitFor(() => expect(store.waiting()).toBe(0));
  expect(call).toHaveBeenCalledWith(
    "undo",
    expect.objectContaining({ change: 667, based_on: seen }),
    "a-1",
  );
});

/** The field of an amount that is typed in place. */
async function assignedField() {
  onTestFinished(() => localStorage.clear());
  fireEvent.click(await screen.findByRole("radio", { name: "Figures" }));
  return screen.findByRole("textbox", { name: "Assigned to Groceries" });
}

test("what was typed in place is told with the next budget (R49)", async () => {
  const { replace } = await openSwapping("/budget/2026-12", "new");
  fireEvent.change(await assignedField(), { target: { value: "77" } });
  await replace();
  // This one was not started, so its first screen is there, with the notice.
  await screen.findByRole("heading", { name: "Set up your budget" });
  expect(told()).toBe(LOST);
});

test("a field that was put back as it was has nothing to lose (R49)", async () => {
  const { replace } = await openSwapping("/budget/2026-12");
  const field = await assignedField();
  fireEvent.change(field, { target: { value: "77" } });
  fireEvent.keyDown(field, { key: "Escape" });
  await replace();
  expect(told()).toBe(REPLACED);
});

test.each([
  ["/budget", "Add account", "Name", "region"],
  ["/goals", "New goal", "Amount", "dialog"],
])("what was typed at %s in the form %s is told too (R49)", async (at, form, name, role) => {
  const { replace } = await openSwapping(at);
  fireEvent.click(await screen.findByRole("button", { name: form }));
  const opened = within(await screen.findByRole(role, { name: form }));
  fireEvent.change(opened.getByRole("textbox", { name }), { target: { value: "12" } });
  await replace();
  expect(screen.queryByRole(role, { name: form })).toBeNull();
  expect(told()).toBe(LOST);
});

test("a late answer of the budget before goes nowhere in the next one (R51, R52)", async () => {
  const { router, call, hold, replace } = await openSwapping("/budget");
  fireEvent.click(await screen.findByRole("button", { name: "Add account" }));
  const band = within(await screen.findByRole("region", { name: "Add account" }));
  fireEvent.change(band.getByRole("textbox", { name: "Name" }), { target: { value: "Bank" } });
  const release = hold();
  fireEvent.click(band.getByRole("button", { name: "Add the account" }));
  await waitFor(() => expect(call).toHaveBeenCalledWith("manage_setup", expect.anything(), "a-1"));
  await replace();
  await release();
  expect(place(router)).toBe("/budget");
  expect(told()).toBe(LOST);
});

test("an account that was added is opened (R51)", async () => {
  const { router, startAgain, hold } = await openSwapping("/budget");
  fireEvent.click(await screen.findByRole("button", { name: "Add account" }));
  const band = within(await screen.findByRole("region", { name: "Add account" }));
  fireEvent.change(band.getByRole("textbox", { name: "Name" }), { target: { value: "Bank" } });
  const release = hold();
  fireEvent.click(band.getByRole("button", { name: "Add the account" }));
  // Another file of the same history gives the number to the same account.
  await startAgain();
  await release();
  await waitFor(() => expect(place(router)).toMatch(/^\/accounts\/\d+$/));
});
