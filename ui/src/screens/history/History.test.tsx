import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test, vi } from "vitest";
import type { ChangeView } from "../../api/generated";
import { SYNCS } from "../../mock/syncing";
import { openApp } from "../../test/page";

const MOVED = "Moved 300.00";
const lines = async () => within(await screen.findByRole("list", { name: "Changes" }));
/** The buttons that open the changes. A role is looked up slowly in a list this long. */
const rows = async () => [
  ...(await screen.findByRole("list", { name: "Changes" })).querySelectorAll<HTMLElement>(
    "[data-row]",
  ),
];
const drawer = (name: string | RegExp) => screen.findByRole("region", { name });
const search = (router: { readonly state: { readonly location: { readonly search: string } } }) =>
  router.state.location.search;

test("the changes are there, newest first, and the filters and the months narrow them", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/history");
  await waitFor(async () => expect((await rows()).length).toBeGreaterThan(20));
  const all = (await rows())[0]?.getAttribute("aria-label");
  expect(all).toMatch(/, Today at \d\d:\d\d$/);

  await user.click(screen.getByRole("button", { name: /^Accounts \d+$/ }));
  expect(search(router)).toBe("?show=accounts");
  await waitFor(async () => expect((await rows())[0]?.getAttribute("aria-label")).not.toBe(all));
  await user.click(screen.getByRole("button", { name: "All" }));

  await user.click(screen.getByRole("combobox", { name: "Month" }));
  await user.click(await screen.findByRole("option", { name: "November" }));
  expect(search(router)).toBe("?month=2026-11");
  await waitFor(async () =>
    expect((await rows())[0]?.getAttribute("aria-label")).toMatch(/Nov at /),
  );
});

test("a text is looked for in the changes, and one that no change has says so", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/history");
  const field = await screen.findByRole("searchbox", { name: "Search the changes" });
  fireEvent.change(field, { target: { value: "clothing" } });
  await waitFor(() => expect(search(router)).toBe("?text=clothing"));
  await waitFor(async () => {
    for (const row of await rows()) expect(row.getAttribute("aria-label")).toMatch(/clothing/i);
  });
  fireEvent.change(field, { target: { value: "nothing has this" } });
  await user.click(await screen.findByRole("button", { name: "Show every change" }));
  expect(search(router)).toBe("");
  await waitFor(async () => expect((await rows()).length).toBeGreaterThan(20));
});

test("a change opens with what it changed, and Escape closes it", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/history");
  await waitFor(async () => expect((await rows()).length).toBeGreaterThan(20));
  const row = (await rows()).find((one) => one.getAttribute("aria-label")?.startsWith(MOVED));
  row?.focus();
  await user.keyboard("{Enter}");
  expect(search(router)).toBe("?open=667");
  const open = within(await drawer(new RegExp(`^${MOVED}`)));
  const changed = within(await open.findByRole("list", { name: "What it changed" }));
  expect(changed.getAllByRole("listitem")).toHaveLength(2);
  await user.keyboard("{Escape}");
  expect(search(router)).toBe("");
  expect(document.activeElement).toBe(row);
});

test("a change is undone and redone, from its line and from the drawer", async () => {
  const user = userEvent.setup();
  const { server } = await openApp("/history?open=667");
  const written = vi.spyOn(server, "call");
  const writes = () => written.mock.calls.filter(([name]) => name === "undo" || name === "redo");
  await user.click(await screen.findByRole("button", { name: "Undo this change" }));
  await user.click(await screen.findByRole("button", { name: "Redo this change" }));
  await screen.findByRole("button", { name: "Undo this change" });

  await user.click((await lines()).getByRole("button", { name: new RegExp(`^Undo: ${MOVED}`) }));
  const redo = await (await lines()).findByRole("button", { name: new RegExp(`^Redo: ${MOVED}`) });
  expect(
    (await lines()).getByRole("button", { name: new RegExp(`^${MOVED}.*, undone, `) }),
  ).toBeTruthy();
  await user.click(redo);
  await (await lines()).findByRole("button", { name: new RegExp(`^Undo: ${MOVED}`) });
  expect(writes()).toEqual([
    ["undo", expect.objectContaining({ change: 667, based_on: expect.any(Number) }), "sample-1"],
    ["redo", expect.objectContaining({ change: 667, based_on: expect.any(Number) }), "sample-1"],
    ["undo", expect.objectContaining({ change: 667, based_on: expect.any(Number) }), "sample-1"],
    ["redo", expect.objectContaining({ change: 667, based_on: expect.any(Number) }), "sample-1"],
  ]);
});

test("a change that later ones need opens with the choice", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/history");
  await user.click(await screen.findByRole("button", { name: /^Undo: Added .* Pizzeria Roma/ }));
  await waitFor(() => expect(search(router)).toBe("?open=653"));
  const open = within(await drawer(/^Added .* Pizzeria Roma/));
  expect(await open.findByRole("button", { name: /^Changed .* Pizzeria Roma/ })).toBeTruthy();
  expect(open.queryByRole("button", { name: "Undo this change" })).toBeNull();

  await user.click(open.getByRole("button", { name: "Undo those too" }));
  await user.click(await open.findByRole("button", { name: "Redo this change" }));
  await open.findByRole("button", { name: "Undo this change" });
});

test("a transaction that later changes need can be balanced, each choice with what it does", async () => {
  const user = userEvent.setup();
  const { server } = await openApp("/history?open=653");
  const written = vi.spyOn(server, "call");
  const open = within(await drawer(/^Added .* Pizzeria Roma/));
  await open.findByRole("button", { name: "Undo those too" });
  await user.click(open.getByRole("button", { name: "Keep those, take back the money" }));
  expect(written).toHaveBeenCalledWith(
    "undo",
    expect.objectContaining({ change: 653, choice: "balance", based_on: expect.any(Number) }),
    "sample-1",
  );
});

test("a change the app made itself has no Undo", async () => {
  await openApp("/history?open=603");
  const open = within(await drawer(/^Interest of /));
  expect(await open.findByText("What it changed")).toBeTruthy();
  expect(open.getAllByRole("button").map((one) => one.getAttribute("aria-label"))).toEqual([
    "Close",
  ]);
});

test("an address of a change that is not there says so", async () => {
  await openApp("/history?open=99999");
  expect(await screen.findByText("This change is not in History.")).toBeTruthy();
});

test("a change that was made on another day says so", async () => {
  const { server } = await openApp("/budget");
  const answers = server.call;
  vi.spyOn(server, "call").mockImplementation(async (name, input) => {
    const reply = await answers.call(server, name, input);
    const [first] = (reply.result as { changes?: ChangeView[] } | undefined)?.changes ?? [];
    const made = { date: "2026-12-13", text: "Made Sun 13 Dec" };
    if (first) Object.assign(first, { made });
    return reply;
  });
  fireEvent.click(await screen.findByRole("link", { name: "History" }));
  await waitFor(async () => expect((await rows()).length).toBeGreaterThan(20));
  const [first] = await rows();
  expect(first?.getAttribute("aria-label")).toMatch(/, Today at \d\d:\d\d\. Made Sun 13 Dec$/);
  expect((await lines()).getAllByText(/^Made /)).toHaveLength(1);
});

const NOT_CONFIRMED = "The main server has not confirmed it yet.";
const labels = async () => (await rows()).map((one) => one.getAttribute("aria-label") ?? "");

test("a queued change has a mark and a sentence, and both go once the main server has it", async () => {
  const { server } = await openApp("/history");
  await waitFor(async () => expect((await rows()).length).toBeGreaterThan(20));
  const before = await labels();
  expect(before.join()).not.toContain("Queued");

  act(() => server.follows.is(SYNCS["offline-queue"]));
  await waitFor(async () => expect((await lines()).getAllByText("Queued")).toHaveLength(3));
  expect(await labels()).toEqual(
    before.map((one, at) => (at < 3 ? `${one}. Queued. ${NOT_CONFIRMED}` : one)),
  );
  // While they are sent, none of them is confirmed here before all are.
  act(() => server.follows.is(SYNCS.sending));
  expect((await lines()).getAllByText("Queued")).toHaveLength(3);

  act(() => server.follows.is(SYNCS.connected));
  await waitFor(async () => expect((await lines()).queryByText("Queued")).toBeNull());
  expect(await labels()).toEqual(before);
});

test("the mark is the last thing of its line, so nothing takes its place", async () => {
  const user = userEvent.setup();
  const { server } = await openApp("/history");
  act(() => server.follows.is(SYNCS["offline-queue"]));
  await user.click(await screen.findByRole("button", { name: new RegExp(`^Undo: ${MOVED}`) }));
  await (await lines()).findByRole("button", { name: new RegExp(`^Redo: ${MOVED}`) });
  const row = (await rows()).find((one) => one.getAttribute("aria-label")?.startsWith(MOVED));
  expect(row?.getAttribute("aria-label")).toMatch(/, undone, Today at .*\. Queued\. The main/);
  const did = row?.parentElement?.querySelector(".change-did");
  expect([...(did?.querySelectorAll("i") ?? [])].map((one) => one.textContent)).toEqual([
    "Undone",
    "Queued",
  ]);
});

test("the drawer of a queued change says so, can undo it, and keeps the room of the words", async () => {
  const user = userEvent.setup();
  const { server } = await openApp("/history?open=667");
  act(() => server.follows.is(SYNCS["offline-queue"]));
  const words = `Queued. It is saved on this computer. ${NOT_CONFIRMED}`;
  const said = await screen.findByText(words);
  await user.click(screen.getByRole("button", { name: "Undo this change" }));
  await screen.findByRole("button", { name: "Redo this change" });

  act(() => server.follows.is(SYNCS.connected));
  await waitFor(() => expect(said.closest(".change-confirmed")).not.toBeNull());
  expect(screen.getByText(words)).toBe(said);
});

test("a change that was confirmed never had those words", async () => {
  const { server } = await openApp("/history?open=653");
  act(() => server.follows.is(SYNCS["offline-queue"]));
  await waitFor(async () => expect((await lines()).getAllByText("Queued")).toHaveLength(3));
  await drawer(/^Added .* Pizzeria Roma/);
  expect(screen.queryByText(/It is saved on this computer/)).toBeNull();
});

test("a queued change that gets its real number stays open, selected and in the focus", async () => {
  const { server, router } = await openApp("/history");
  const HERE = 1_000_667;
  let isSaved = false;
  // As a copy does: it knows the number from before, and answers with the one of now.
  const answers = server.call;
  vi.spyOn(server, "call").mockImplementation(async (name, input) => {
    const reply = await answers(name, input.change === HERE ? { ...input, change: 667 } : input);
    if (isSaved || !reply.result) return reply;
    return JSON.parse(JSON.stringify(reply).replaceAll('"id":667,', `"id":${HERE},`));
  });
  act(() => server.follows.is(SYNCS["offline-queue"]));
  await waitFor(async () => expect((await lines()).getAllByText("Queued")).toHaveLength(3));
  await act(() => router.navigate(`/history?open=${HERE}`));
  const open = await drawer(new RegExp(`^${MOVED}`));
  const current = () => document.querySelector("[data-row][aria-current]");
  await waitFor(() => expect(current()?.getAttribute("aria-label")).toMatch(/^Moved 300/));
  const before = current() as HTMLElement;
  act(() => before.focus());

  isSaved = true;
  act(() => server.follows.is(SYNCS.connected));
  await waitFor(async () => expect((await lines()).queryByText("Queued")).toBeNull());
  await waitFor(() => expect(current()?.getAttribute("aria-label")).toMatch(/^Moved 300/));
  expect(current() === before).toBe(false);
  expect(document.activeElement === current()).toBe(true);
  expect(open.isConnected).toBe(true);
});

test("the arrows bring the drawer along in one entry, and the focus stays in the list", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/history");
  await waitFor(async () => expect((await rows()).length).toBeGreaterThan(20));
  const moved = (await rows()).find((one) => one.getAttribute("aria-label")?.startsWith(MOVED));
  await user.click(moved as HTMLElement);
  await drawer(new RegExp(`^${MOVED}`));
  act(() => moved?.focus());
  await user.keyboard("{ArrowDown}");
  const open = await drawer(/^Reconciled Current account/);
  expect(document.activeElement?.getAttribute("aria-label")).toMatch(/^Reconciled Current account/);
  await user.keyboard("{Enter}");
  expect(document.activeElement === open).toBe(true);
  await act(() => router.navigate(-1));
  expect(search(router)).toBe("");
  expect(document.querySelector("section.drawer")).toBeNull();
});
