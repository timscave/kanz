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
const connected = (kept: string | null = null) => ({
  result: { did: "Connected to the main server.", kept, sync: SYNCS.connected },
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
  expect(store.notice()?.text).toBe(
    `${CONNECTED} What you were changing is not in it, so make the change again if you still want it.`,
  );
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
  expect(store.joining()).toEqual({ file: "/media/usb/laptop.kanz", waiting: false, problem });
  expect(store.notice()).toBeUndefined();
  store.forgetJoining();
  expect(store.joining()).toBeUndefined();

  stop();
  void store.connectMain("/media/usb/laptop.kanz");
  await answer({ problem });
  expect(store.notice()).toMatchObject({ text: problem.message, refused: true });
  void store.connectMain("/media/usb/laptop.kanz");
  await answer({
    problem: { code: "needs_choice", message: "Another budget.", next: "`replace`" },
  });
  expect(store.notice()?.text).toBe(
    "Another budget. Connect again in Settings to choose which one to keep.",
  );
  store.close();
});
