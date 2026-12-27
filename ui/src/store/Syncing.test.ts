// @vitest-environment node

import { afterEach, beforeEach, expect, test, vi } from "vitest";
import budget from "../mock/recorded/budget.json";
import { SYNCS } from "../mock/syncing";
import { Network } from "../test/Network";
import { mockModule } from "../test/page";
import { Rules } from "./rules";
import { Store } from "./Store";
import { LASTS, Syncing } from "./Syncing";
import type { Follower, Reply } from "./server";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());
const LOST = "What you were changing is not in it, so make the change again if you still want it.";
const settled = () => vi.advanceTimersByTimeAsync(0);

test("a state is shown once it has lasted a second, and its words at once", () => {
  const syncing = new Syncing(() => {});
  expect(syncing.shown).toBeUndefined();
  syncing.heard(SYNCS.connected);
  expect(syncing.shown).toBe(SYNCS.connected);

  // A short one is never seen.
  syncing.heard(SYNCS.syncing);
  vi.advanceTimersByTime(LASTS - 1);
  syncing.heard(SYNCS.connected);
  vi.advanceTimersByTime(LASTS * 2);
  expect(syncing.shown).toBe(SYNCS.connected);

  // The words of a state that lasts do not start its second again.
  syncing.heard(SYNCS.offline);
  vi.advanceTimersByTime(LASTS - 1);
  syncing.heard(SYNCS["offline-queue"]);
  expect(syncing.shown).toBe(SYNCS.connected);
  vi.advanceTimersByTime(1);
  expect(syncing.shown).toBe(SYNCS["offline-queue"]);
  syncing.heard(SYNCS.offline);
  expect(syncing.shown).toBe(SYNCS.offline);

  // Somebody asked for another role.
  syncing.heard(SYNCS.alone);
  expect(syncing.shown).toBe(SYNCS.alone);
});

/** A store whose connects the test answers, on a network it moves. */
async function open() {
  const module = await mockModule();
  const network = new Network(await Rules.start(module), budget.start);
  const asked: { name: string; answer: (reply: Reply) => void }[] = [];
  let follower: Follower | undefined;
  const follow = vi.fn<Network["follow"]>((after, opened, one) => {
    follower = one;
    return network.follow(after, opened, one);
  });
  const server = {
    snapshot: network.snapshot,
    follow,
    call: (...[name, input, opened]: Parameters<Network["call"]>) =>
      /sync|_main$/.test(name)
        ? new Promise<Reply>((answer) => asked.push({ name, answer }))
        : network.call(name, input, opened),
  };
  const store = new Store(await Rules.start(module), server, network.loaded());
  const answer = async (reply: Reply) => {
    asked.shift()?.answer(reply);
    await settled();
  };
  /** The server has another budget by now, and the page hears it and loads it. */
  const another = async (inFlight = 0) => {
    network.replace(budget.start);
    follower?.restart();
    await settled();
    network.arrive(inFlight);
    network.answer(inFlight);
    await settled();
  };
  return { network, store, asked, answer, another, hears: () => follower as Follower };
}

const CONNECTED = "Connected. This computer has a copy of the budget now.";
const KEPT = "/data/backups/replaced-2026-12-15.db";
const QUEUE = "/data/backups/replaced-2026-12-15.queue.db";
const connected = (
  kept: string | null = null,
  kept_queue: string | null = null,
  only_here = 0,
) => ({
  result: {
    did: "Connected to the main server.",
    kept,
    kept_queue,
    only_here,
    sync: SYNCS.connected,
  },
});

test.each([
  [KEPT, ` The one that was here is kept in ${KEPT}. What waited for it is kept in ${QUEUE}.`],
  [null, ` What waited for the one before is kept in ${QUEUE}.`],
])("the notice says where the list is kept of what waited (%s)", async (kept, words) => {
  const { store, answer } = await open();
  store.connectMain("/media/usb/laptop.kanz", true);
  await answer(connected(kept, QUEUE));
  expect(store.notice()).toMatchObject({ text: CONNECTED + words, refused: false });
  store.close();
});

test("nobody is asked how it follows before something shows it, and a late answer is dropped", async () => {
  const { store, asked, answer, hears } = await open();
  await settled();
  expect(asked).toHaveLength(0);
  store.openSync();
  store.openSync();
  expect(asked).toHaveLength(1);
  hears().sync(SYNCS.offline);
  await answer({ result: SYNCS.connected });
  await vi.advanceTimersByTimeAsync(LASTS * 2);
  expect(store.sync()).toBe(SYNCS.offline);

  // Once the page has its server again, and on a new day.
  hears().connected(false);
  hears().connected(true);
  expect(asked).toHaveLength(1);
  await answer({ result: SYNCS.alone });
  expect(store.sync()).toBe(SYNCS.alone);
  hears().day("2026-12-16");
  expect(asked).toHaveLength(1);
  store.close();
});

test("the budget that comes with a connect is no surprise, before its answer or after", async () => {
  for (const isFirst of [true, false]) {
    const { network, store, answer, another } = await open();
    void store.connectMain("/media/usb/laptop.kanz", true);
    if (isFirst) await another();
    // The history that comes next is number 2.
    await answer({ ...connected(KEPT), opened: isFirst ? network.opened : "2-2" });
    if (!isFirst) {
      expect(store.notice()?.text).toContain(CONNECTED);
      await another();
    }
    expect(store.notice()).toMatchObject({
      text: `${CONNECTED} The one that was here is kept in ${KEPT}.`,
      refused: false,
    });
    expect(store.joining()).toBeUndefined();

    // The next one that nobody asked for is.
    await another();
    expect(store.notice()?.text).toBe("The budget was replaced by another one.");
    store.close();
  }
});

test("what waited when the budget went is told with the connect", async () => {
  const { store, network, answer, another } = await open();
  void store.run("assign", { category: 3, amount: 80 });
  void store.connectMain("/media/usb/laptop.kanz", true);
  // The write is still on its way.
  await another(1);
  await answer({ ...connected(), opened: network.opened });
  expect(store.notice()?.text).toBe(`${CONNECTED} ${LOST}`);
  store.close();
});

test("a refusal is told by the form, and by the notice when there is none", async () => {
  const { store, answer } = await open();
  const problem = { code: "refused", message: "The main server does not answer." } as const;
  const stop = store.watchJoining();
  void store.connectMain("/media/usb/laptop.kanz");
  // One at a time.
  void store.connectMain("/media/usb/other.kanz");
  expect(store.joining()).toMatchObject({ file: "/media/usb/laptop.kanz", waiting: true });
  store.forgetJoining();
  expect(store.joining()?.waiting).toBe(true);
  await answer({ problem });
  expect(store.joining()).toMatchObject({
    file: "/media/usb/laptop.kanz",
    waiting: false,
    problem,
  });
  expect(store.notice()).toBeUndefined();
  // It goes with the form.
  stop();
  expect(store.joining()).toBeUndefined();

  void store.connectMain("/media/usb/laptop.kanz");
  await answer({ problem });
  expect(store.notice()).toMatchObject({ text: problem.message, refused: true });
  expect(store.joining()).toBeUndefined();
  void store.connectMain("/media/usb/laptop.kanz");
  await answer({
    problem: { code: "needs_choice", message: "Another budget.", next: "`replace`" },
  });
  expect(store.notice()?.text).toBe(
    "Another budget. Connect again in Settings to choose which one to keep.",
  );
  store.close();
});

test("what was typed is told with the connect, also when its answer comes before the budget", async () => {
  const { store, answer, another } = await open();
  store.unsaved();
  void store.connectMain("/media/usb/laptop.kanz", true);
  await answer({ ...connected(KEPT), opened: "2-2" });
  await another();
  expect(store.notice()).toMatchObject({
    text: `${CONNECTED} The one that was here is kept in ${KEPT}. ${LOST}`,
    refused: false,
  });
  store.close();
});

test("a write that is refused for the new budget is told with the connect", async () => {
  const { store, network, answer } = await open();
  void store.connectMain("/media/usb/laptop.kanz", true);
  void store.run("assign", { category: 3, amount: 80 });
  network.replace(budget.start);
  await answer({ ...connected(KEPT), opened: network.opened });
  // The write was made for the budget before, and its refusal is here before the new one.
  network.arrive(0);
  network.answer(0);
  await settled();
  const text = `${CONNECTED} The one that was here is kept in ${KEPT}. ${LOST}`;
  expect(store.notice()).toMatchObject({ text, refused: false });
  network.arrive(0);
  network.answer(0);
  await settled();
  expect(store.status().opened).toBe(network.opened);
  expect(store.notice()).toMatchObject({ text, refused: false });
  store.close();
});

test("an answer never takes the place of what the stream said since it was asked", async () => {
  const { store, answer, hears } = await open();
  hears().sync(SYNCS.connected);
  const asks = [
    () => void store.syncNow(),
    () => void store.connectMain("/media/usb/laptop.kanz"),
    () => void store.disconnectMain(false),
  ];
  for (const ask of asks) {
    ask();
    hears().sync(SYNCS.revoked);
    await answer(connectedOr(ask === asks[0]));
    await vi.advanceTimersByTimeAsync(LASTS * 2);
    expect(store.sync()).toBe(SYNCS.revoked);
  }
  store.close();
});
/** What `sync_now` answers, or one of the other two. */
const connectedOr = (isNow: boolean) => (isNow ? { result: SYNCS.connected } : connected());

test("what somebody asked for is shown at once", async () => {
  const { store, answer, hears } = await open();
  hears().sync(SYNCS.offline);
  void store.syncNow();
  await answer({ result: SYNCS.connected });
  expect(store.sync()).toBe(SYNCS.connected);
  void store.syncNow();
  // The stream had it first, and it has not lasted a second.
  hears().sync(SYNCS.offline);
  expect(store.sync()).toBe(SYNCS.connected);
  await answer({ result: { ...SYNCS.offline } });
  expect(store.sync()).toBe(SYNCS.offline);
  store.close();
});

test("another role is heard of after the budget was loaded again", async () => {
  const { store, asked, answer, another, hears } = await open();
  hears().sync(SYNCS.connected);
  await another();
  // It is a main server by now, and the stream of one says nothing.
  expect(asked.map(({ name }) => name)).toEqual(["get_sync"]);
  await answer({ result: SYNCS.alone });
  expect(store.sync()).toBe(SYNCS.alone);
  store.close();
});

const DECIDED = {
  code: "internal",
  message: "Another file is to take the place of the budget here. That is decided.",
} as const;

test("a connect that is decided and finished later says that it is connected", async () => {
  const { network, store, asked, answer, another, hears } = await open();
  hears().sync(SYNCS["main-replaced"]);
  const stop = store.watchJoining();
  void store.connectMain("/media/usb/laptop.kanz", true);
  await answer({ problem: DECIDED });
  expect(store.joining()).toMatchObject({ unsure: true, problem: DECIDED });
  // Nothing can be asked meanwhile, and nobody can connect again.
  await store.connectMain("/media/usb/laptop.kanz", true);
  store.forgetJoining();
  await answer({ problem: DECIDED });
  expect(store.joining()?.unsure).toBe(true);
  await vi.advanceTimersByTimeAsync(5000);
  expect(asked.map(({ name }) => name)).toEqual(["get_sync"]);

  // It is finished: the page loads the new budget, and asks again.
  await another();
  while (asked.length > 0) await answer({ result: SYNCS.connected, opened: network.opened });
  network.arrive(0);
  network.answer(0);
  await settled();
  expect(store.joining()).toBeUndefined();
  expect(store.notice()).toMatchObject({ refused: false });
  expect(store.notice()?.text).toContain(CONNECTED);
  expect(store.notice()?.text).not.toContain("replaced by another");
  stop();
  store.close();
});

test("a connect that failed for good can be tried again", async () => {
  const { store, answer, asked } = await open();
  const stop = store.watchJoining();
  void store.connectMain("/media/usb/laptop.kanz");
  await answer({ problem: { code: "internal", message: "Kanz could not do it." } });
  expect(store.joining()?.unsure).toBe(true);
  await answer({ result: SYNCS.alone, opened: "1-1" });
  expect(store.joining()).toMatchObject({ problem: { message: "Kanz could not do it." } });
  expect(store.joining()?.unsure).toBeUndefined();
  void store.connectMain("/media/usb/laptop.kanz");
  expect(asked.at(-1)?.name).toBe("connect_main");
  stop();
  store.close();
});
