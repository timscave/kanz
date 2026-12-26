import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test, vi } from "vitest";
import { SYNCS } from "../../mock/syncing";
import { openApp, press } from "../../test/page";

const EATING_OUT = "/?open=cover-18";
const pane = (name: string | RegExp) => screen.findByRole("region", { name });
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

test("a second click in the same place does not settle the next thing on Home", async () => {
  const user = userEvent.setup();
  const { store, server } = await openApp("/");
  const sent = vi.spyOn(server, "call");
  const writes = (name: string) =>
    sent.mock.calls.filter(([one, { dry_run }]) => one === name && !dry_run).length;
  await user.click(toDo().getByRole("button", { name: /New laptop/ }));
  await press(user, within(await pane("New laptop")).getByRole("button", { name: /^Fund/ }));
  const fund = within(await pane("Car insurance")).getByRole("button", { name: /^Fund/ });
  await user.click(fund);
  await pane("Car insurance");
  expect(writes("fund_targets")).toBe(1);
  // It looks as it always does, and is there for the keyboard.
  expect(fund.hasAttribute("disabled") || fund.hasAttribute("aria-disabled")).toBe(false);
  act(() => fund.focus());
  await user.keyboard("{Enter}");
  await waitFor(() => expect(writes("fund_targets")).toBe(2));
  expect(current()).not.toBe("Car insurance");

  await user.click(toDo().getByRole("button", { name: /^Eating out.*−120\.00/ }));
  const open = within(await pane("Eating out"));
  await press(user, open.getByRole("button", { name: "Another category" }));
  await press(user, open.getByRole("button", { name: "Cancel" }));
  // Those of the category are where Cancel was.
  await user.click(open.getByRole("button", { name: /^Vacation/ }));
  expect(writes("cover_overspending")).toBe(0);
  await press(user, open.getByRole("button", { name: /^Vacation/ }));
  await waitFor(() => expect(current()).not.toBe("Eating out"));
  const [button] = document.querySelectorAll(".home-do button");
  if (!button) throw new Error("The next thing has no button.");
  const next = current();
  await user.click(button);
  expect(current()).toBe(next);
  expect([writes("cover_overspending"), writes("fund_targets")]).toEqual([1, 2]);
  expect(store.notice()?.text).toBe("Covered Eating out with 120.00 from Vacation");
});

test("a click does not settle what came by itself in the place of another thing", async () => {
  const user = userEvent.setup();
  const { store } = await openApp("/");
  const title = await screen.findByRole("heading", { level: 1 });
  await user.click(toDo().getByRole("button", { name: /New laptop/ }));
  await pane("New laptop");
  await press(user, title);
  // It is funded somewhere else.
  await act(() => store.run("fund_targets", { categories: ["New laptop"] }));
  const fund = within(await pane("Car insurance")).getByRole("button", { name: /^Fund/ });
  await user.click(fund);
  expect(current()).toBe("Car insurance");
  await press(user, fund);
  await waitFor(() => expect(current()).not.toBe("Car insurance"));
});

test("a second click on Check does not add the adjustment that comes there", async () => {
  const user = userEvent.setup();
  await openApp("/");
  await user.click(toDo().getByRole("button", { name: /^Cash/ }));
  const open = within(await pane("Cash"));
  await user.type(open.getByRole("textbox", { name: "Real balance" }), "1920");
  await press(user, open.getByRole("button", { name: "Check" }));
  const adjust = await open.findByRole("button", { name: "Add an adjustment, 170.00" });
  await user.click(adjust);
  expect(current()).toBe("Cash");
  await press(user, adjust);
  await waitFor(() => expect(current()).not.toBe("Cash"));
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
  await press(user, open.getByRole("button", { name: "Check again" }));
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

const hasFocus = (element: Element | null) => {
  const { activeElement: is } = document;
  if (!element || is !== element) {
    throw new Error(`The focus is on ${is?.tagName} ${is?.textContent?.slice(0, 40)}`);
  }
};
const TWICE = /^The same thing was changed twice\./;
const NOT_THERE = /^The budget does not have this change\./;
const settle = (name: string) => screen.getByRole("button", { name });

async function withConflicts(conflicts: number, at = "/?open=conflict-14") {
  const user = userEvent.setup();
  const app = await openApp("/spending");
  const { server, router } = app;
  act(() => server.follows.is({ ...SYNCS.connected, conflicts }));
  await act(() => router.navigate(at));
  await screen.findByRole("heading", { level: 2, name: /^Conflicts/ });
  const settledElsewhere = (number: number) =>
    act(() =>
      server.follows.lists(server.follows.conflicts.filter((one) => one.conflict !== number)),
    );
  return { ...app, user, settledElsewhere };
}

test("the conflicts are the first things to do, and are counted with them", async () => {
  await withConflicts(2, "/");
  await pane(TWICE);
  expect(current()).toBe("Changed what is assigned to Groceries to 3 100.00");
  toDo().getByText("2 to settle");
  expect(document.querySelector(".header-figures")?.textContent).toContain("11 to do");
  expect(toDo().getAllByRole("heading", { level: 2 })[0]?.textContent).toMatch(/^Conflicts/);
});

test("nothing opens by itself before it is known whether there are conflicts", async () => {
  for (const [at, first] of [
    ["/", /^There is one called Travel card/],
    ["/?open=conflict-16", TWICE],
  ] as const) {
    const { server, router, unmount } = await openApp("/spending");
    const { call } = server;
    let known = () => {};
    const isKnown = new Promise<void>((done) => {
      known = done;
    });
    vi.spyOn(server, "call").mockImplementation(async (name, input) => {
      if (name === "list_conflicts") await isKnown;
      return call(name, input);
    });
    await act(() => router.navigate(at));
    // The other things are there to be chosen meanwhile.
    toDo().getByRole("button", { name: /^Pharmacie Atlas/ });
    expect(current()).toBeUndefined();
    expect(screen.queryByText("Nothing waits for you.")).toBeNull();
    act(() => server.follows.is({ ...SYNCS.connected, conflicts: 7 }));
    await act(async () => known());
    await pane(first);
    unmount();
  }
});

test("a conflict is settled on Home, and the next thing has the focus", async () => {
  const { user, server } = await withConflicts(1);
  await pane(TWICE);
  await press(user, settle("Keep mine"));
  await waitFor(() => expect(current()).toBe("Pharmacie Atlas"));
  hasFocus(await pane("Pharmacie Atlas"));
  expect(server.follows.conflicts).toHaveLength(0);
  expect(document.querySelector(".notice")?.textContent).toContain("Undo");
});

test("a second click in the same place does nothing about what comes there on Home", async () => {
  const { user, server, store } = await withConflicts(2, "/?open=conflict-16");
  const overview = store.read("get_overview", {});
  const sorts = overview === "unknown" ? [] : (overview.ok?.to_do.needs_category ?? []);
  for (const { id } of sorts) {
    await act(() => store.run("edit_transaction", { transaction: id, category: "Groceries" }));
  }
  await pane(TWICE);
  const sent = vi.spyOn(server, "call");
  const choices = () => sent.mock.calls.filter(([name]) => name === "settle_conflict").length;
  await press(user, settle("Keep theirs"));
  await waitFor(() => expect(server.follows.conflicts).toHaveLength(1));
  await waitFor(() => expect(current()).toMatch(/^Changed −84\.00/));
  await user.click(settle("Keep theirs"));
  expect(choices()).toBe(1);
  await press(user, settle("Keep theirs"));
  // After the last conflict it is another thing to do, with a button of its own there.
  const { getByRole, queryByRole } = within(await pane("Eating out"));
  await user.click(getByRole("button", { name: "Another category" }));
  expect(queryByRole("combobox")).toBeNull();
  await press(user, getByRole("button", { name: "Another category" }));
  getByRole("combobox");
});

test("one that was settled elsewhere stays on Home until somebody goes on", async () => {
  const { user, settledElsewhere } = await withConflicts(7);
  await pane(TWICE);
  settle("Keep theirs").focus();
  await settledElsewhere(14);
  const gone = await pane(/^This conflict was settled elsewhere\./);
  hasFocus(gone);
  expect(within(gone).queryByRole("button", { name: /^Keep/ })).toBeNull();
  expect(current()).toBeUndefined();
  await press(user, settle("Next conflict"));
  hasFocus(await pane(NOT_THERE));
  settle("Keep mine").focus();
  await settledElsewhere(12);
  hasFocus(await pane(/^This conflict was settled elsewhere\./));
  await press(user, settle("Close"));
  await waitFor(() => expect(current()).toBe("Added the category Sports in Everyday"));
  hasFocus(await pane(NOT_THERE));
});

test("the first conflict stays too when it is settled elsewhere, however it was opened", async () => {
  const { router, settledElsewhere } = await withConflicts(7, "/?open=conflict-17");
  await pane(/^There is one called Travel card/);
  await settledElsewhere(17);
  await pane(/^This conflict was settled elsewhere\./);
  // The next one is the first one by now. Back opens it from its address.
  await act(() => router.navigate("/?open=conflict-16"));
  await pane(TWICE);
  await act(() => router.navigate("/budget"));
  await act(() => router.navigate(-1));
  await pane(TWICE);
  await settledElsewhere(16);
  await pane(/^This conflict was settled elsewhere\./);
});

test("a conflict that changed on Home says so, and has no button with the focus", async () => {
  const { server } = await withConflicts(7, "/?open=conflict-16");
  await pane(TWICE);
  settle("Keep mine").focus();
  await act(() =>
    server.follows.lists(
      server.follows.conflicts.map((one) => ({
        ...one,
        theirs_leaves: "Leaves 1.00 in Groceries.",
      })),
    ),
  );
  await screen.findByText("This conflict has changed. Look at it again.");
  hasFocus(await pane(/^This conflict has changed\./));
});

test("while the conflicts are not known Home says why, and the open one comes back", async () => {
  const { server } = await withConflicts(7, "/?open=conflict-16");
  await pane(TWICE);
  settle("Keep mine").focus();
  const { opened } = await server.call("get_sync", {});
  const message = "The budget file cannot be read.";
  const { call } = server;
  const failing = vi.spyOn(server, "call").mockImplementation(async (name, input) => {
    if (name !== "list_conflicts") return call(name, input);
    return { problem: { code: "internal", message }, opened };
  });
  await act(() => server.follows.lists(server.follows.conflicts));
  hasFocus(await pane(message));
  within(await pane(message)).getByText(message);
  expect(screen.queryByRole("button", { name: /^Keep/ })).toBeNull();
  failing.mockRestore();
  await act(() => server.follows.lists(server.follows.conflicts));
  hasFocus(await pane(TWICE));
  settle("Keep mine");
});

test("of very many conflicts Home has the first ones, and leads to all of them", async () => {
  const { user, router } = await withConflicts(2000, "/");
  expect(toDo().getAllByRole("button", { name: /for|Added|Changed|Put/ }).length).toBeLessThan(20);
  await user.click(toDo().getByRole("link", { name: "All of them" }));
  await waitFor(() => expect(router.state.location.pathname).toBe("/conflicts"));
});
