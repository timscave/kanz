import { expect, test, vi } from "vitest";
import { SYNCS } from "../mock/syncing";
import { openSample } from "../test/page";
import type { Reply } from "./server";

const shown = async (conflicts: number) => {
  const { store, server } = await openSample();
  server.follows.is({ ...SYNCS.connected, conflicts });
  const { opened } = await server.call("get_sync", {});
  const seen = { version: 7, opened: opened ?? "" };
  const all = server.follows.conflicts;
  const settle = (number: number, keep: "mine" | "theirs") => {
    const conflict = all.find((one) => one.conflict === number);
    if (!conflict) throw new Error(`There is no conflict ${number}.`);
    return store.settle(conflict, keep, seen);
  };
  /** The next choice has this answer. */
  const answers = (reply: Partial<Reply>, meanwhile = async () => {}) => {
    const { call } = server;
    vi.spyOn(server, "call").mockImplementation(async (name, input) => {
      if (name !== "settle_conflict") return call(name, input);
      await meanwhile();
      return { opened, ...reply } as Reply;
    });
  };
  return { store, server, settle, answers };
};

test("a choice is sent with the version of the list, one at a time", async () => {
  const { server, settle, store } = await shown(7);
  const sent = vi.spyOn(server, "call");
  const first = settle(16, "mine");
  expect(store.settling()).toEqual({ conflict: 16, keep: "mine" });
  await Promise.all([first, settle(16, "mine"), settle(14, "theirs")]);
  expect(store.settling()).toBeUndefined();
  const choices = sent.mock.calls.filter(([name]) => name === "settle_conflict");
  expect(choices.map(([, input]) => input)).toEqual([
    expect.objectContaining({ conflict: 16, keep: "mine", based_on: 7 }),
  ]);
  expect(store.wasSettledHere(16)).toBe(true);
  expect(store.wasSettledHere(14)).toBe(false);
});

test("what is only queued is told so, and has no Undo", async () => {
  const { settle, answers, store } = await shown(7);
  const did = "Changed what is assigned to Groceries to 3 100.00";
  answers({ result: { did, changes: [], queued: true, conflicts: 6 } });
  await settle(16, "mine");
  expect(store.notice()).toMatchObject({
    text: `Queued until the main server answers: ${did}`,
    settles: "mine",
    refused: false,
  });
  expect(store.notice()?.undo).toBeUndefined();
  expect(store.sync()?.conflicts).toBe(6);
});

test("a refused choice is told, and the conflict can be settled again", async () => {
  const { settle, answers, store } = await shown(7);
  answers({ problem: { code: "stale", message: "It has changed.", next: "Look again." } });
  await settle(16, "mine");
  expect(store.notice()).toMatchObject({ text: "It has changed. Look again.", refused: true });
  expect(store.wasSettledHere(16)).toBe(false);
  expect(store.settling()).toBeUndefined();
});

test("a choice that was made and whose answer was lost says so, and theirs can be taken back", async () => {
  const { server, settle, store } = await shown(7);
  const { call } = server;
  let isLost = true;
  let away = 1;
  vi.spyOn(server, "call").mockImplementation(async (name, input) => {
    // The first list does not come either.
    if (name === "list_conflicts" && isLost && away-- > 0) throw new TypeError("Failed to fetch");
    const reply = await call(name, input);
    if (name === "settle_conflict" && isLost) throw new TypeError("Failed to fetch");
    return reply;
  });
  await settle(14, "mine");
  expect(store.wasSettledHere(14)).toBe(true);
  expect(store.notice()).toMatchObject({
    text: "Kanz did not answer. Your change may have been kept, and History has it then.",
    settles: "mine",
    refused: true,
    undo: undefined,
  });
  await settle(16, "theirs");
  expect(store.wasSettledHere(16)).toBe(true);
  const { text, settles, undo } = store.notice() ?? {};
  expect([text, settles]).toEqual(["Kanz did not answer. Theirs may have been kept.", "theirs"]);
  isLost = false;
  undo?.();
  await vi.waitFor(() => expect(store.notice()).toMatchObject({ settles: "mine", refused: false }));
  expect(store.settling()).toBeUndefined();
});

test("mine can still be kept after all when that request is lost itself", async () => {
  const { server, settle, store } = await shown(7);
  await settle(16, "theirs");
  const { call } = server;
  const lost = vi.spyOn(server, "call").mockImplementation(async (name, input) => {
    if (name === "settle_conflict") throw new TypeError("Failed to fetch");
    return call(name, input);
  });
  for (const time of [1, 2]) {
    store.notice()?.undo?.();
    await vi.waitFor(() => expect(lost.mock.calls.length).toBeGreaterThanOrEqual(2 * time));
    await vi.waitFor(() => expect(store.settling()).toBeUndefined());
    expect(store.notice()).toMatchObject({
      text: "Kanz did not answer. Your change may have been kept, and History has it then.",
      settles: "theirs",
      undo: expect.any(Function),
    });
  }
  lost.mockRestore();
  store.notice()?.undo?.();
  await vi.waitFor(() => expect(store.notice()).toMatchObject({ settles: "mine", refused: false }));
});

test("a server that does not answer leaves nothing under way", async () => {
  const { server, settle, store } = await shown(7);
  const { call } = server;
  vi.spyOn(server, "call").mockImplementation((name, input) =>
    name === "settle_conflict"
      ? Promise.resolve({ problem: { code: "internal", message: "Kanz did not answer." } })
      : call(name, input),
  );
  await settle(16, "mine");
  expect(store.settling()).toBeUndefined();
  expect(store.notice()?.refused).toBe(true);
  // It is in the list, so nothing came of it.
  expect(store.wasSettledHere(16)).toBe(false);
  expect(store.notice()?.text).toBe("Kanz did not answer.");
});
