import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test, vi } from "vitest";
import type { Conflict } from "../../api/generated";
import { SYNCS } from "../../mock/syncing";
import { openApp, press } from "../../test/page";

const CAFE = "Changed −84.00 for Café du coin in Eating out, it was −60.00";
const list = () => within(screen.getByRole("list", { name: "Conflicts" }));
const line = (name: RegExp | string) => list().getByRole("button", { name });
const drawer = () => {
  const open = document.querySelector<HTMLElement>("section.drawer");
  if (!open) throw new Error("No drawer is open.");
  return open;
};
const button = (name: string) => within(drawer()).getByRole("button", { name });
/** Compared here: what does not have it would be printed with the whole page. */
const hasFocus = (element: Element | null | undefined) => {
  const { activeElement: is } = document;
  if (!element || is !== element) {
    throw new Error(`The focus is on ${is?.tagName} ${is?.textContent?.slice(0, 40)}`);
  }
};
const titled = (title: string) =>
  waitFor(() => within(drawer()).getByRole("heading", { level: 2, name: title }));
const notice = () => document.querySelector(".notice");

async function open(conflicts = 7, at = "/conflicts") {
  const user = userEvent.setup();
  const app = await openApp("/");
  const { server, router } = app;
  act(() => server.follows.is({ ...SYNCS.connected, conflicts }));
  await act(() => router.navigate(at));
  await screen.findByRole("heading", { level: 1, name: "Conflicts" });
  /** What is in the list by now, another one in the place of one of them. */
  const lists = (change: (one: Conflict) => Conflict | undefined) =>
    act(() => server.follows.lists(server.follows.conflicts.flatMap((one) => change(one) ?? [])));
  const settledElsewhere = (number: number) =>
    lists((one) => (one.conflict === number ? undefined : one));
  return { ...app, user, lists, settledElsewhere };
}

test("the list says what waits, and opens from the sidebar and with G and C", async () => {
  const user = userEvent.setup();
  const { server, router } = await openApp("/");
  act(() => server.follows.is({ ...SYNCS.connected, conflicts: 7 }));
  await user.click(await screen.findByRole("link", { name: "7 conflicts" }));
  await waitFor(() => list());
  screen.getByText("These changes are not in the budget. They wait for your choice.");
  line(/^Changed −84\.00.*1 later change.*Changed twice.*Yesterday at 21:30$/);
  expect(screen.getByRole("link", { name: "7 conflicts" }).getAttribute("aria-current")).toBe(
    "page",
  );
  await act(() => router.navigate("/"));
  await user.keyboard("gc");
  await waitFor(() => expect(router.state.location.pathname).toBe("/conflicts"));
});

test("a conflict has both sides, what each leaves, and what becomes of the later changes", async () => {
  const { user } = await open();
  await user.click(await waitFor(() => line(/^Changed −84\.00/)));
  await titled("The same thing was changed twice.");
  hasFocus(drawer());
  expect(drawer().getAttribute("aria-label")).toBe(
    "The same thing was changed twice. Keep mine to make your change on top of the budget as it is, or keep theirs to go on without it.",
  );
  const says = (name: string) => {
    const id = button(name).getAttribute("aria-describedby") ?? "";
    return document.getElementById(id)?.textContent;
  };
  expect(says("Keep mine")).toBe(
    `Mine made on this computer, not in the budget${CAFE} Yesterday at 21:30Leaves 66.00 in Activities and −56.00 in Eating out.`,
  );
  expect(says("Keep theirs")).toBe(
    "Theirs in the budget nowChanged −64.00 for Café du coin in Eating out, it was −60.00 Yesterday at 22:05Leaves 150.00 in Activities and −120.00 in Eating out.",
  );
  within(drawer()).getByRole("heading", { name: "Later changes that need it" });
  within(drawer()).getByText("It is made with mine, and dropped with theirs.");
});

test("a change of theirs that was made here says so, and one that waits here has its own words", async () => {
  const { lists } = await open(7, "/conflicts?open=16");
  await titled("The same thing was changed twice.");
  within(drawer()).getByText("Today at 08:52, on this computer");
  within(drawer()).getByText("Today at 08:40");
  await lists((one) => ({ ...one, mine: { ...one.mine, here: false } }));
  expect(drawer().textContent).toContain("Mine not in the budget");
});

test("Keep mine is never missing without a sentence in its place", async () => {
  const { server, user } = await open();
  await waitFor(() => line(/^Added the account/));
  for (const { conflict, mine, choices, cannot_keep } of server.follows.conflicts) {
    await user.click(line(new RegExp(`^${mine.did.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}`)));
    await waitFor(() => expect(drawer().textContent).toContain(mine.did));
    const isThere = within(drawer()).queryByRole("button", { name: "Keep mine" }) !== null;
    expect(isThere, `${conflict}`).toBe(choices.includes("mine"));
    if (isThere) continue;
    expect(cannot_keep).toBeTruthy();
    within(drawer()).getByText(cannot_keep ?? "");
    button("Keep theirs");
  }
});

test("Keep mine makes the change, the next one opens, and Undo takes all of it back", async () => {
  const { server, user, store } = await open(7, "/conflicts?open=14");
  await titled("The same thing was changed twice.");
  const before = store.status().undo?.change;
  await user.keyboard("{Tab}");
  hasFocus(button("Keep mine"));
  await user.keyboard("{Enter}");
  await titled("The budget does not have this change.");
  // None of its buttons, so a second Enter settles nothing.
  hasFocus(drawer());
  await user.keyboard("{Enter}");
  expect(server.follows.conflicts).toHaveLength(6);
  expect(list().getAllByRole("button")).toHaveLength(6);
  expect(notice()?.textContent).toContain("Undo");
  const kept = store.status().undo?.change;
  expect(kept).toBeGreaterThan(before ?? 0);
  await user.keyboard("{Control>}z{/Control}");
  // It was two changes: the amount, and the category that needed it.
  await waitFor(() => expect(store.status().undo?.change).toBe(before));
});

test("Ctrl Z after keep theirs keeps mine, and undoes nothing else", async () => {
  const { server, user, store } = await open(7, "/conflicts?open=16");
  const before = store.status().undo?.change;
  const sent = vi.spyOn(server, "call");
  await press(user, await waitFor(() => button("Keep theirs")));
  await screen.findByText("Kept theirs. 1 change was left out.");
  within(notice() as HTMLElement).getByRole("button", { name: "Keep mine after all" });
  expect(store.status().undo?.change).toBe(before);
  await user.keyboard("{Control>}z{/Control}");
  await waitFor(() => expect(notice()?.textContent).toMatch(/Groceries.*Undo/));
  const writes = sent.mock.calls.filter(([name]) => name === "undo" || name === "settle_conflict");
  expect(writes.map(([name, input]) => [name, input.conflict, input.keep])).toEqual([
    ["settle_conflict", 16, "theirs"],
    ["settle_conflict", 16, "mine"],
  ]);
});

test("a second click in the same place does not settle the conflict that comes there", async () => {
  const { server, user, settledElsewhere } = await open(7, "/conflicts?open=14");
  const sent = vi.spyOn(server, "call");
  const choices = () =>
    sent.mock.calls
      .filter(([name]) => name === "settle_conflict")
      .map(([, input]) => input.conflict);
  await press(user, await waitFor(() => button("Keep theirs")));
  await titled("The budget does not have this change.");
  const next = button("Keep theirs");
  await user.click(next);
  await user.click(button("Keep mine"));
  // The focus is on no button after it, so Enter settles nothing either.
  hasFocus(drawer());
  await user.keyboard("{Enter}");
  expect(choices()).toEqual([14]);
  // It looks as it always does, and is there for the keyboard.
  expect(next.getAttribute("aria-disabled")).toBe("false");
  act(() => next.focus());
  await user.keyboard("{Enter}");
  await waitFor(() => expect(choices()).toEqual([14, 12]));
  // The same where Next conflict was, and where it comes.
  await waitFor(() => expect(drawer().textContent).toContain("Added the category Sports"));
  await settledElsewhere(11);
  await titled("This conflict was settled elsewhere.");
  await user.click(button("Next conflict"));
  await titled("This conflict was settled elsewhere.");
  await press(user, button("Next conflict"));
  await waitFor(() => button("Keep theirs"));
  await user.click(button("Keep theirs"));
  expect(choices()).toEqual([14, 12]);
});

test("a second click after the last conflict does not press the notice that comes there", async () => {
  const { server, user } = await open(1, "/conflicts?open=14");
  const sent = vi.spyOn(server, "call");
  const keeps = () =>
    sent.mock.calls.filter(([name]) => name === "settle_conflict").map(([, { keep }]) => keep);
  await press(user, await waitFor(() => button("Keep theirs")));
  const afterAll = await screen.findByRole("button", { name: "Keep mine after all" });
  await user.click(afterAll);
  await user.click(screen.getByRole("button", { name: "Dismiss" }));
  expect(keeps()).toEqual(["theirs"]);
  expect(afterAll.isConnected).toBe(true);
  await press(user, afterAll);
  await waitFor(() => expect(keeps()).toEqual(["theirs", "mine"]));
});

test("Ctrl Z works as soon as the notice is there", async () => {
  const { server, user } = await open(7, "/conflicts?open=16");
  await waitFor(() => button("Keep theirs"));
  const { call } = server;
  const sent = vi.spyOn(server, "call").mockImplementation(async (name, input) => {
    if (name === "list_conflicts") await new Promise((done) => setTimeout(done, 200));
    return call(name, input);
  });
  await press(user, button("Keep theirs"));
  await screen.findByText("Kept theirs. 1 change was left out.", {}, { interval: 5 });
  await user.keyboard("{Control>}z{/Control}");
  await waitFor(() => expect(notice()?.textContent).toMatch(/Groceries.*Undo/));
  const choices = sent.mock.calls.filter(([name]) => name === "settle_conflict");
  expect(choices.map(([, { keep }]) => keep)).toEqual(["theirs", "mine"]);
});

test("the notice of a choice that cannot be taken back lets Ctrl Z do nothing", async () => {
  const { server, user } = await open(7, "/conflicts?open=9");
  await press(user, await waitFor(() => button("Keep theirs")));
  await screen.findByText("Kept theirs. 1 change was left out.");
  const sent = vi.spyOn(server, "call");
  await user.keyboard("{Control>}z{/Control}");
  screen.getByText("Kept theirs. 1 change was left out.");
  expect(within(notice() as HTMLElement).getAllByRole("button")).toHaveLength(1);
  expect(sent.mock.calls.filter(([name]) => name === "undo")).toEqual([]);
});

test("a slow Keep mine says that it waits, and cannot be pressed twice", async () => {
  const { server, user } = await open(7, "/conflicts?open=16");
  const { call } = server;
  let answers = () => {};
  const isAnswered = new Promise<void>((done) => {
    answers = done;
  });
  const sent = vi.spyOn(server, "call").mockImplementation(async (name, input) => {
    if (name === "settle_conflict") await isAnswered;
    return call(name, input);
  });
  await press(user, await waitFor(() => button("Keep mine")));
  hasFocus(button("Keeping mine"));
  await user.keyboard("{Enter} ");
  await press(user, button("Keep theirs"));
  await within(drawer()).findByText("Waiting for the main server. This can take a few seconds.");
  answers();
  await waitFor(() => expect(server.follows.conflicts).toHaveLength(6));
  await waitFor(() => hasFocus(drawer()));
  expect(sent.mock.calls.filter(([name]) => name === "settle_conflict")).toHaveLength(1);
});

test("after the last one the list says that it is empty, and the title has the focus", async () => {
  const { user, router } = await open(1, "/conflicts?open=14");
  await press(user, await waitFor(() => button("Keep mine")));
  await screen.findByText(
    "There are no conflicts. A change that waits for your choice comes here.",
  );
  screen.getByText("Nothing to settle");
  // The choice ends once the list was read.
  await waitFor(() => expect(document.querySelector("section.drawer") === null).toBe(true));
  hasFocus(screen.getByRole("heading", { level: 1 }));
  expect(router.state.location.search).toBe("");
});

test("a conflict that was settled over MCP leaves the list without a reload", async () => {
  const { settledElsewhere } = await open();
  await waitFor(() => line(/^Changed −84\.00/));
  await settledElsewhere(14);
  await waitFor(() => expect(list().getAllByRole("button")).toHaveLength(6));
  expect(list().queryByRole("button", { name: /^Changed −84\.00/ })).toBeNull();
});

test("one that was settled elsewhere says so and takes the focus off its buttons", async () => {
  const { user, settledElsewhere, server } = await open(7, "/conflicts?open=14");
  await waitFor(() => button("Keep theirs").focus());
  await settledElsewhere(14);
  await titled("This conflict was settled elsewhere.");
  hasFocus(drawer());
  within(drawer()).getByText(`There is nothing left to choose for “${CAFE}”.`);
  expect(within(drawer()).queryByRole("button", { name: /^Keep/ })).toBeNull();
  await user.keyboard("{Enter}");
  expect(server.follows.conflicts).toHaveLength(6);
  await press(user, button("Next conflict"));
  await titled("The budget does not have this change.");
  hasFocus(drawer());
  // The last one that is left has no next one.
  for (const { conflict } of server.follows.conflicts) await settledElsewhere(conflict);
  await titled("This conflict was settled elsewhere.");
  hasFocus(drawer());
  expect(within(drawer()).queryByRole("button", { name: "Next conflict" })).toBeNull();
  await user.keyboard("{Escape}");
  hasFocus(screen.getByRole("heading", { level: 1 }));
});

test("one that changed says so and takes the focus off its buttons", async () => {
  const { lists } = await open(7, "/conflicts?open=16");
  await waitFor(() => button("Keep mine").focus());
  const now = "Leaves 40.00 in Groceries and 1 550.00 ready to assign.";
  await lists((one) =>
    one.conflict === 16 ? { ...one, mine: { ...one.mine, leaves: now } } : one,
  );
  await within(await waitFor(drawer)).findByText("This conflict has changed. Look at it again.");
  hasFocus(drawer());
  within(drawer()).getByText(now);
  expect(drawer().getAttribute("aria-label")).toMatch(/^This conflict has changed\./);
});

test("nothing is drawn anew for the words of a moment, nor for what changed about another one", async () => {
  const { lists } = await open(7, "/conflicts?open=16");
  await waitFor(() => button("Keep mine").focus());
  const had = button("Keep mine");
  await lists((one) =>
    one.conflict === 14
      ? undefined
      : { ...one, mine: { ...one.mine, when: { ...one.mine.when, text: "yesterday at 08:35" } } },
  );
  await within(drawer()).findByText("Yesterday at 08:35");
  hasFocus(had);
  expect(drawer().textContent).not.toContain("This conflict has changed.");
});

test("a refused Keep mine leaves the conflict, with the refusal in the notice", async () => {
  const { server, user } = await open(7, "/conflicts?open=16");
  const { call } = server;
  vi.spyOn(server, "call").mockImplementation(async (name, input) =>
    name === "settle_conflict"
      ? {
          opened: (await call("get_sync", {})).opened,
          problem: { code: "refused", message: "This conflict has changed.", next: "Look again." },
        }
      : call(name, input),
  );
  await press(user, await waitFor(() => button("Keep mine")));
  await screen.findByText("This conflict has changed. Look again.");
  await waitFor(() => expect(button("Keep mine").getAttribute("aria-disabled")).toBe("false"));
  expect(list().getAllByRole("button")).toHaveLength(7);
});

test("one that comes back after Keep mine is settled anew, or says that somebody else did", async () => {
  const { server, user, settledElsewhere } = await open(7, "/conflicts?open=16");
  const [groceries] = server.follows.conflicts.filter((one) => one.conflict === 16);
  if (!groceries) throw new Error("There is no conflict 16.");
  const comesBack = async () => {
    await act(() => server.follows.lists([groceries, ...server.follows.conflicts]));
    await user.click(await waitFor(() => line(/^Changed what is assigned to Groceries/)));
    await waitFor(() => expect(drawer().textContent).toContain(groceries.mine.did));
  };
  await press(user, await waitFor(() => button("Keep mine")));
  await waitFor(() => expect(server.follows.conflicts).toHaveLength(6));
  await comesBack();
  const sent = vi.spyOn(server, "call");
  await press(user, button("Keep theirs"));
  await screen.findByText("Kept theirs. 1 change was left out.");
  expect(sent.mock.calls.filter(([name]) => name === "settle_conflict")).toHaveLength(1);
  await comesBack();
  await settledElsewhere(16);
  await titled("This conflict was settled elsewhere.");
});

test("a choice whose answer was lost blames nobody else, and theirs can be taken back", async () => {
  const { server, user } = await open(7, "/conflicts?open=16");
  const { call } = server;
  const lost = vi.spyOn(server, "call").mockImplementation(async (name, input) => {
    const reply = await call(name, input);
    if (name === "settle_conflict") throw new TypeError("Failed to fetch");
    return reply;
  });
  await press(user, await waitFor(() => button("Keep theirs")));
  await screen.findByText("Kanz did not answer. Theirs may have been kept.");
  await waitFor(() => expect(drawer().textContent).toContain(CAFE));
  expect(drawer().textContent).not.toContain("elsewhere");
  lost.mockRestore();
  await press(user, await screen.findByRole("button", { name: "Keep mine after all" }));
  await waitFor(() => expect(notice()?.textContent).toMatch(/Groceries.*Undo/));
});

test("closing it goes back to its line", async () => {
  const { user, router } = await open();
  await user.click(await waitFor(() => line(/^Changed −84\.00/)));
  await titled("The same thing was changed twice.");
  await user.keyboard("{Escape}");
  expect(document.querySelector("section.drawer")).toBeNull();
  hasFocus(line(/^Changed −84\.00/));
  expect(router.state.location.search).toBe("");
});

test("the arrows bring the drawer along, and Enter goes into it", async () => {
  const { user, router } = await open();
  await user.click(await waitFor(() => line(/^Changed −84\.00/)));
  await titled("The same thing was changed twice.");
  act(() => line(/^Changed −84\.00/).focus());
  await user.keyboard("{ArrowDown}");
  await titled("The budget does not have this change.");
  hasFocus(line(/^Added −230\.00/));
  expect(router.state.location.search).toBe("?open=12");
  await user.keyboard("{Enter}");
  hasFocus(drawer());
  // Back goes through none of the lines.
  await act(() => router.navigate(-1));
  expect(router.state.location.search).toBe("");
  expect(document.querySelector("section.drawer")).toBeNull();
});

test("one that changes while the arrows walk the list takes the focus, to be read", async () => {
  const { user, lists } = await open();
  await user.click(await waitFor(() => line(/^Added the account/)));
  act(() => line(/^Added the account/).focus());
  await user.keyboard("{ArrowDown}");
  await waitFor(() => expect(drawer().textContent).toContain("Groceries"));
  await lists((one) => (one.conflict === 16 ? { ...one, theirs: [] } : one));
  await within(await waitFor(drawer)).findByText("This conflict has changed. Look at it again.");
  hasFocus(drawer());
});

test("both buttons look the same and are in the foot, in one line", async () => {
  await open(7, "/conflicts?open=16");
  const mine = await waitFor(() => button("Keep mine"));
  expect(mine.className).toBe(button("Keep theirs").className);
  expect(mine.closest(".panel-foot")).not.toBeNull();
  expect(mine.parentElement).toBe(button("Keep theirs").parentElement);
});
