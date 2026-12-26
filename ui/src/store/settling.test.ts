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
});
