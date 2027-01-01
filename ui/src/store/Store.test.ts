// @vitest-environment node

import { readFileSync } from "node:fs";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import budget from "../mock/recorded/budget.json";
import { Network } from "../test/Network";
import { mockModule } from "../test/page";
import { Rules } from "./rules";
import { Store } from "./Store";
import { type Follower, httpServer, type Reply, route, type Server, withMonth } from "./server";

const CRATES = `${import.meta.dirname}/../../../crates`;

beforeEach(() => void vi.useFakeTimers());
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});
const settled = () => vi.advanceTimersByTimeAsync(0);

async function open() {
  const module = await mockModule();
  const network = new Network(await Rules.start(module), budget.start);
  const store = new Store(await Rules.start(module), network, network.loaded());
  return { network, store };
}

test("a category is used before the server has given it its number", async () => {
  const { network, store } = await open();
  const made = store.run("manage_setup", {
    action: "add",
    what: "category",
    name: "Climbing",
    group: "Health",
  });
  const id = made.predicted?.record ?? 0;
  expect(id).toBeLessThan(0);
  const assigned = store.run("assign", { category: id, amount: 80 });
  expect(assigned.predicted?.did).toBe("Assigned 80.00 to Climbing");
  for (let at = 0; at < 2; at += 1) {
    network.arrive(0);
    network.answer(0);
    await settled();
  }
  const { result } = await assigned;
  expect(result?.effect.categories[0]?.id).toBe((await made).result?.record);
  // A drawer that was opened on the predicted number goes on showing it.
  const detail = store.read("get_category", { category: id });
  expect(detail).toMatchObject({ ok: { category: { name: "Climbing" } } });
});

/** What an `offline.db` gives, from ranges of its own: R20 in `docs/architecture/sync.md`. */
const TEMPORARY = { record: 4_000_000_000_001, change: 5_000_000_000_001, version: 6e12 + 1 };

test("a temporary number is the same one everywhere in the page", async () => {
  const module = await mockModule();
  const { snapshot } = budget.start;
  const first = { ...snapshot.categories[0], id: TEMPORARY.record, name: "Made away" };
  const start = {
    ...budget.start,
    version: TEMPORARY.version,
    snapshot: {
      ...snapshot,
      version: TEMPORARY.version,
      categories: [...snapshot.categories, first],
    },
  };
  const network = new Network(await Rules.start(module), start);
  const store = new Store(await Rules.start(module), network, network.loaded());
  expect(store.status().version).toBe(6_000_000_000_001);
  const add = { action: "add", what: "category", name: "Climbing", group: "Health" } as const;
  const made = store.run("manage_setup", add);
  const assigned = store.run("assign", { category: made.predicted?.record ?? 0, amount: 80 });
  for (let at = 0; at < 2; at += 1) {
    network.arrive(0);
    network.answer(0);
    await settled();
  }
  expect((await made).result?.record).toBe(4_000_000_000_002);
  expect((await assigned).result?.effect.categories[0]?.id).toBe(4_000_000_000_002);
  expect(store.status().version).toBe(6_000_000_000_003);
  expect(store.read("get_category", { category: 4_000_000_000_002 })).toMatchObject({
    ok: { category: { id: 4_000_000_000_002, name: "Climbing" } },
  });
  // It goes into addresses, and comes out of them.
  expect(route("get_change", { change: TEMPORARY.change }).path).toBe("/v1/changes/5000000000001");
  for (const first of Object.values(TEMPORARY)) {
    for (const id of [first, first + 1, first + 999_999_999_999]) {
      expect(Number.isSafeInteger(id)).toBe(true);
      expect(Number(new URLSearchParams(`open=${id}`).get("open"))).toBe(id);
    }
  }
});

test("a write is sent again with the same key, and done once", async () => {
  const { network, store } = await open();
  const { version } = store.status();
  const sent = store.run("assign", { category: "Groceries", add: 10 });
  network.arrive(0);
  network.lose(0);
  await vi.advanceTimersByTimeAsync(250);
  network.arrive(0);
  network.answer(0);
  await settled();
  expect((await sent).result?.did).toBe("Assigned 10.00 to Groceries");
  expect(network.now().version).toBe(version + 1);
});

test("a form opened before somebody else's change is refused, and one after its own is not", async () => {
  const { network, store } = await open();
  const finish = async () => {
    network.arrive(0);
    network.answer(0);
    await settled();
  };
  store.run("assign", { category: "Groceries", amount: 100 });
  // The first is on its way, and the second form shows it already.
  const own = store.run(
    "assign",
    { category: "Groceries", amount: 200 },
    { basedOn: store.seen() },
  );
  await finish();
  await finish();
  expect((await own).problem).toBeUndefined();

  const basedOn = store.seen();
  network.write("assign", { category: "Groceries", amount: 300 });
  const late = store.run("assign", { category: "Groceries", amount: 400 }, { basedOn });
  await finish();
  expect((await late).problem).toMatchObject({ code: "stale", changes: [{}] });
});

test("the paths, the queries and the months of the operations", () => {
  expect(route("edit_transaction", { transaction: 8, title: "" })).toEqual({
    path: "/v1/transactions/8",
    rest: { title: "" },
  });
  expect(route("get_category", { category: "Food & more" }).path).toBe(
    "/v1/categories/Food%20%26%20more",
  );
  expect(withMonth("fund_targets", {}, "2026-12-15")).toEqual({ month: "2026-12" });
  expect(withMonth("assign", {}, "2026-12-15")).toEqual({});
});

test("a refusal is an answer, and a proxy without a server is a lost connection", async () => {
  const answers = vi.fn<typeof fetch>();
  vi.stubGlobal("fetch", answers);
  answers.mockResolvedValueOnce(Response.json({ count: 3 }));
  const found = await httpServer.call("find_transactions", { text: "caf", limit: 5, month: null });
  expect(found).toEqual({ result: { count: 3 } });
  expect(answers).toHaveBeenCalledWith("/v1/transactions?text=caf&limit=5");

  const problem = { code: "refused", message: "No." };
  answers.mockResolvedValueOnce(Response.json(problem, { status: 409 }));
  expect(await httpServer.call("undo", {})).toEqual({ problem });

  answers.mockResolvedValueOnce(new Response("No server", { status: 502 }));
  await expect(httpServer.call("undo", {})).rejects.toThrow();
});

test("what a write did not change stays the same object", async () => {
  const { store } = await open();
  const category = (name: string) => {
    const answer = store.read("get_month", { month: "2026-12" });
    if (answer === "unknown" || !answer.ok) throw new Error("There is no such month.");
    return answer.ok.groups.flatMap((group) => group.categories).find((one) => one.name === name);
  };
  const [groceries, rent] = [category("Groceries"), category("Rent")];
  store.run("assign", { category: "Groceries", add: 10, month: "2026-12" });
  expect(category("Groceries")).not.toEqual(groceries);
  expect(category("Rent")).toBe(rent);
});

/** A page on a server that changes to a second file. What is asked of a file waits for the test. */
async function onTwoFiles(ahead: number) {
  const module = await mockModule();
  const file = async (amount: number) => {
    const network = new Network(await Rules.start(module), budget.start);
    network.write("assign", { category: "Groceries", amount, month: "2026-12" });
    return network;
  };
  const [one, two] = [await file(100), await file(200)];
  two.serveAgain();
  for (let at = 0; at < ahead; at += 1) two.write("assign", { category: "Rent", add: 1 });
  expect(two.now().version).toBe(one.now().version + ahead);

  let served = one;
  let follower: Follower | undefined;
  const asked: { readonly of: string; readonly answer: () => Promise<unknown> }[] = [];
  const server: Server = {
    snapshot: async () => served.loaded(),
    follow: (_, __, one) => {
      follower = one;
      return () => {};
    },
    call: () =>
      new Promise<Reply>((done) => {
        const of = served === one ? "one" : "two";
        const { opened } = served;
        const answer = () => {
          done({ result: { of }, opened });
          return settled();
        };
        asked.push({ of, answer });
      }),
  };
  const store = new Store(await Rules.start(module), server, one.loaded());
  const swap = () => {
    served = two;
    follower?.restart();
    return settled();
  };
  const assigned = () => {
    const answer = store.read("get_category", { category: "Groceries", month: "2026-12" });
    return answer !== "unknown" && answer.ok?.category.assigned.text;
  };
  return { store, asked, swap, assigned };
}

test.each([0, 1])("a list is asked again of another file that is %i ahead", async (ahead) => {
  const { store, asked, swap, assigned } = await onTwoFiles(ahead);
  store.openLook("find_transactions", {});
  await settled();
  await asked[0]?.answer();
  const look = () => store.look("find_transactions", {});
  expect(look()).toMatchObject({ data: { of: "one" }, waiting: false });
  expect(assigned()).toBe("100.00");

  await swap();
  expect(assigned()).toBe("200.00");
  expect(asked.map((one) => one.of)).toEqual(["one", "two"]);
  expect(look().waiting).toBe(true);
  await asked[1]?.answer();
  expect(look()).toMatchObject({ data: { of: "two" }, waiting: false });
  expect(asked).toHaveLength(2);
});

test.each([0, 1])("a late answer of the file before is not shown, %i ahead", async (ahead) => {
  const { store, asked, swap } = await onTwoFiles(ahead);
  store.openLook("find_transactions", {});
  await settled();
  await swap();
  await asked[0]?.answer();
  const look = () => store.look("find_transactions", {});
  expect(look()).toMatchObject({ data: undefined, waiting: true });
  expect(asked.map((one) => one.of)).toEqual(["one", "two"]);
  await asked[1]?.answer();
  expect(look()).toMatchObject({ data: { of: "two" }, waiting: false });
});

/** A network whose server gets another budget: there, Groceries has another number. */
async function openBeforeReplaced() {
  const opened = await open();
  const other = await open();
  const step = async (...steps: (keyof Pick<Network, "arrive" | "answer" | "event">)[]) => {
    for (const one of steps) {
      opened.network[one](0);
      await settled();
    }
  };
  const replace = () => opened.network.replace({ ...other.network.now(), version: 3 });
  return { ...opened, step, replace };
}

const assignedTo = (store: Store, category: string | number) => {
  const answer = store.read("get_category", { category });
  return answer !== "unknown" && answer.ok?.category.assigned.text;
};

test("a write that crosses a new budget is refused, and does not show in it (R49, R51)", async () => {
  const { network, store, step, replace } = await openBeforeReplaced();
  const before = assignedTo(store, "Groceries");
  const sent = store.run("assign", { category: "Groceries", amount: 77 });
  const late = store.run("assign", { category: "Groceries", amount: 78 });
  replace();
  // The stream opens and says that the file is another one. The snapshot is behind the write.
  await step("event", "event");
  network.arrive(1);
  network.answer(0);
  await settled();
  expect(store.status()).toMatchObject({ history: "2", version: 3 });
  expect(assignedTo(store, "Groceries")).toBe(before);
  await step("arrive", "answer");
  expect((await sent).problem).toMatchObject({ code: "stale" });
  expect((await late).problem).toMatchObject({ code: "stale" });
  expect(store.waiting()).toBe(0);
  expect(assignedTo(store, "Groceries")).toBe(before);
  expect(network.now().version).toBe(3);
});

test("the answer of a file that is not loaded yet loads it, and the write is there (R51)", async () => {
  const { network, store, step } = await openBeforeReplaced();
  network.serveAgain();
  const sent = store.run("assign", { category: "Groceries", amount: 77 });
  await step("arrive", "answer");
  expect((await sent).result?.did).toMatch(/Groceries to 77\.00$/);
  await step("arrive", "answer");
  expect(store.status()).toMatchObject({ opened: network.opened, version: network.now().version });
  expect(assignedTo(store, "Groceries")).toBe("77.00");
});

test("an undo from a notice is refused when somebody changed the same since (R49)", async () => {
  const { network, store, step } = await openBeforeReplaced();
  const undone = async () => {
    store.notice()?.undo?.();
    await settled();
    await step("arrive", "answer");
    return store.notice();
  };
  store.run("assign", { category: "Groceries", amount: 77 });
  await step("arrive", "answer");
  network.write("assign", { category: "Groceries", amount: 90 });
  expect(await undone()).toMatchObject({ refused: true, text: /changed since/ });

  store.run("assign", { category: "Rent", amount: 12 });
  await step("arrive", "answer");
  network.write("assign", { category: "Groceries", amount: 91 });
  expect(await undone()).toMatchObject({ refused: false, text: /^Undone: .* Rent to 12\.00$/ });
});

test("a change of somebody else before an own one is not hidden by it (R49)", async () => {
  const { network, store, step } = await openBeforeReplaced();
  const own = store.run("assign", { category: "Rent", amount: 12 });
  const basedOn = store.seen();
  network.write("assign", { category: "Groceries", amount: 90 });
  await step("arrive", "answer");
  expect((await own).problem).toBeUndefined();
  const form = store.run("assign", { category: "Groceries", amount: 5 }, { basedOn });
  await step("arrive", "answer");
  expect((await form).problem).toMatchObject({ code: "stale" });

  // The form is still open and has told it. The next press is on what it shows by now.
  const again = store.run("assign", { category: "Groceries", amount: 5 }, { basedOn });
  await step("event", "event", "event", "arrive", "answer");
  expect((await again).problem).toMatchObject({ code: "stale" });
  const third = store.run("assign", { category: "Groceries", amount: 5 }, { basedOn });
  await step("arrive", "answer");
  expect((await third).result?.did).toMatch(/Groceries to 5\.00$/);
});

test("a write that a copy has queued is told, and hides no change of somebody else", async () => {
  const { network, store, step } = await openBeforeReplaced();
  const shown = () => store.read("get_category", { category: "Groceries" });
  const before = shown();
  const basedOn = store.seen();
  const sent = store.run("assign", { category: "Groceries", amount: 90 });
  expect(shown()).not.toEqual(before);
  network.queue(0, "Changed what is assigned to Groceries to 90.00");
  await step("answer");
  expect(store.waiting()).toBe(0);
  expect((await sent).result?.queued).toBe(true);
  expect(store.notice()).toMatchObject({
    text: "Queued until the main server answers: Changed what is assigned to Groceries to 90.00",
    refused: false,
    undo: undefined,
  });
  expect(shown()).toEqual(before);

  // It comes with the log, like what anybody else does. A form from before has not seen it.
  network.write("assign", { category: "Groceries", amount: 90 });
  await step("event", "event");
  expect(shown()).not.toEqual(before);
  const form = store.run("assign", { category: "Groceries", amount: 5 }, { basedOn });
  await step("arrive", "answer");
  expect((await form).problem).toMatchObject({ code: "stale" });
});

test("an Undo pressed before a write was queued is not lost without a word", async () => {
  const { network, store, step } = await openBeforeReplaced();
  for (const press of [() => store.notice()?.undo?.(), () => store.undo()]) {
    store.run("assign", { category: "Groceries", amount: 90 });
    press();
    network.queue(0, "Changed what is assigned to Groceries to 90.00");
    await step("answer");
    expect(store.waiting()).toBe(0);
    // The change is made all the same, so it does not say that nothing was saved.
    expect(store.notice()).toMatchObject({
      text: "The change is still queued, so it cannot be taken back yet. Do it in History once the main server has answered.",
      refused: true,
      undo: undefined,
    });
  }
});

test("a queued write that was made on the budget here has its number, and is told and undone as ever", async () => {
  const { network, store, step } = await openBeforeReplaced();
  const sent = store.run("assign", { category: "Groceries", amount: 90 });
  network.arrive(0);
  network.queued(0);
  await step("answer");
  const { result } = await sent;
  expect(result).toMatchObject({ queued: true, change: expect.any(Number) });
  expect(store.notice()).toMatchObject({ text: result?.did, refused: false });
  const undo = vi.spyOn(network, "call");
  store.notice()?.undo?.();
  await step("arrive", "answer");
  expect(undo.mock.calls[0]?.[1]).toMatchObject({ change: result?.change });
  expect(store.notice()?.refused).toBe(false);
});

test("a change that is larger than the main server takes is refused in its own words", async () => {
  const { network, store, step } = await openBeforeReplaced();
  const [message, next] = [
    "This change is larger than the main server takes.",
    "Make it shorter, or make it in parts.",
  ];
  const server = readFileSync(`${CRATES}/kanz-commands/src/copy.rs`, "utf8");
  for (const one of [message, next]) expect(server).toContain(`"${one}"`);
  const before = store.read("get_category", { category: "Groceries" });
  store.run("assign", { category: "Groceries", amount: 90 });
  network.refuse(0, { code: "invalid_input", message, next });
  await step("answer");
  expect(store.notice()).toMatchObject({ text: `${message} ${next}`, refused: true });
  expect(store.read("get_category", { category: "Groceries" })).toEqual(before);
  // It is not sent again, and the next one goes.
  expect(store.waiting()).toBe(0);
  const after = store.run("assign", { category: "Groceries", amount: 5 });
  await step("arrive", "answer");
  expect((await after).result?.did).toMatch(/Groceries to 5\.00$/);
});

test("a list of another history is gone at once, and one of the same stays meanwhile (R52)", async () => {
  const { network, store, step, replace } = await openBeforeReplaced();
  store.openLook("undo", {}, { ask: async () => ({ result: "lines", opened: network.opened }) });
  await settled();
  const { opened, version } = store.status();
  const look = () => store.look("undo", {});
  expect(look()).toMatchObject({ data: "lines", seen: { opened, version }, waiting: false });

  let answer = (_: Reply) => {};
  const later = () => new Promise<Reply>((done) => (answer = done));
  store.openLook("undo", {}, { ask: later });
  network.serveAgain();
  await step("event", "event", "arrive", "answer");
  expect(look()).toMatchObject({ data: "lines", waiting: true });
  // This one was asked of a file and answered by the next: it is not shown with this budget.
  replace();
  answer({ result: "others", opened: network.opened });
  await settled();
  expect(look()).toMatchObject({ data: "lines", waiting: true });
  await step("arrive", "answer");
  expect(store.status().history).toBe("2");
  expect(look()).toEqual({ data: undefined, problem: undefined, waiting: true });
  answer({ result: "others", opened: network.opened });
  await settled();
  expect(look()).toMatchObject({ data: "others", waiting: false });
});

const REPLACED = "The budget was replaced by another one.";
const LOST = `${REPLACED} What you were changing is not in it, so make the change again if you still want it.`;

test("a write refused for another budget is told, and still when that one is loaded (R49)", async () => {
  const { store, step, replace } = await openBeforeReplaced();
  store.run("assign", { category: "Groceries", amount: 77 });
  replace();
  await step("arrive", "answer");
  expect(store.status().history).toBe("1");
  const told = store.notice();
  expect(told).toMatchObject({ text: LOST, refused: true, undo: undefined });
  await step("arrive", "answer");
  expect(store.status().history).toBe("2");
  expect(store.notice()).toBe(told);
});

test("a refusal that its form tells is told by the page too, since the form closes (R49)", async () => {
  const { store, step, replace } = await openBeforeReplaced();
  store.run("assign", { category: "Groceries", amount: 77 }, { quiet: true });
  replace();
  await step("arrive", "answer");
  store.dismissNotice();
  await step("arrive", "answer");
  expect(store.status().history).toBe("2");
  expect(store.notice()).toMatchObject({ text: LOST, refused: true });
});

test("another budget that is loaded before a write is refused is told, once (R49)", async () => {
  const { network, store, step, replace } = await openBeforeReplaced();
  store.run("assign", { category: "Groceries", amount: 77 });
  expect(store.notice()).toMatchObject({ refused: false });
  replace();
  await step("event", "event");
  network.arrive(1);
  network.answer(0);
  await settled();
  expect(store.status().history).toBe("2");
  const told = store.notice();
  expect(told).toMatchObject({ text: LOST, refused: true });
  await step("arrive", "answer");
  expect(store.waiting()).toBe(0);
  expect(store.notice()).toBe(told);
});

test("another budget is told when nothing was lost with it, and a refusal before it stays", async () => {
  const load = async (before: (store: Store) => void) => {
    const { store, step, replace } = await openBeforeReplaced();
    before(store);
    if (store.waiting() > 0) await step("arrive", "answer", "event", "event");
    replace();
    await step("event", "event", "arrive", "answer");
    expect(store.status().history).toBe("2");
    return store.notice();
  };
  const plain = { text: REPLACED, refused: true, undo: undefined };
  expect(await load(() => {})).toMatchObject(plain);
  // What was done was done on the budget before.
  const done = await load((store) => store.run("assign", { category: "Groceries", amount: 77 }));
  expect(done).toMatchObject(plain);
  const refused = await load((store) => store.run("redo", {}));
  expect(refused?.text).toBe(`There is nothing to redo. ${REPLACED}`);
});

test("a late answer of the budget before gives no notice with an Undo (R51)", async () => {
  const { network, store, step, replace } = await openBeforeReplaced();
  store.run("assign", { category: "Groceries", amount: 77 });
  await step("arrive", "answer");
  // The page cannot tell what an undo does, so its notice waits for the answer.
  const undone = store.undo();
  expect(undone.predicted).toBeUndefined();
  network.arrive(0);
  replace();
  await step("event", "event", "event");
  network.arrive(0);
  network.answer(1);
  await settled();
  expect(store.status().history).toBe("2");
  await step("answer");
  expect((await undone).result?.did).toMatch(/^Undone/);
  expect(store.notice()).toMatchObject({ text: LOST, refused: true, undo: undefined });
});

test("what is typed or kept in a draft is lost with its budget, and what was saved is not", async () => {
  const load = async (...typed: ("kept" | "saved")[]) => {
    const { store, step, replace } = await openBeforeReplaced();
    for (const one of typed) {
      const save = store.unsaved();
      if (one === "saved") save();
    }
    replace();
    await step("event", "event", "arrive", "answer");
    const first = store.notice()?.text;
    // It is told once: the next budget takes nothing with it.
    store.dismissNotice();
    replace();
    await step("event", "event", "arrive", "answer");
    expect(store.notice()?.text).toBe(REPLACED);
    return first;
  };
  expect(await load("saved")).toBe(REPLACED);
  expect(await load("saved", "kept")).toBe(LOST);
});

test.each(["the button of the frame", "the drawer of the change"])(
  "a redo at once after an undo that took later changes along is made, with %s (R49)",
  async (by) => {
    const { network, store, step } = await openBeforeReplaced();
    const assign = (amount: number) =>
      network.write("assign", { category: "Groceries", amount }) as { result: { change: number } };
    const { change } = assign(10).result;
    assign(20);
    assign(30);
    await step("event", "event", "event", "event");
    const { opened, version } = store.status();
    store.run("undo", { change, choice: "undo_later" }, { basedOn: store.seen() });
    await step("arrive", "answer");
    expect(network.now().version).toBe(version + 3);
    // The stream has brought none of the three yet, and the drawer was read again after the first.
    expect(store.status().version).toBe(version);
    const redo = () =>
      by === "the button of the frame"
        ? store.redo()
        : store.run("redo", { change }, { basedOn: { opened, version: version + 1 } });
    const redone = redo();
    await step("arrive", "answer");
    expect((await redone).result).toMatchObject({ change, did: /^Redone: .* to 10\.00$/ });

    // What somebody else did after the undo is a reason to refuse it still.
    store.run("undo", { change }, { basedOn: store.seen() });
    await step("arrive", "answer");
    assign(90);
    const late = redo();
    await step("arrive", "answer");
    expect((await late).problem).toMatchObject({ code: "stale" });
  },
);

test.each(["a form", "a list"])(
  "%s that was open while the server was started again goes on (R49, R50)",
  async (what) => {
    const { network, store, step } = await openBeforeReplaced();
    const list = { opened: store.status().opened, version: store.status().version };
    network.serveAgain();
    // The form shows the write that waits. Of a list, a person knows what they did after it.
    store.run("assign", { category: "Groceries", amount: 77 });
    const basedOn = what === "a form" ? store.seen() : list;
    await step("arrive", "answer", "arrive", "answer");
    expect(basedOn.opened).not.toBe(store.status().opened);
    const own = store.run("assign", { category: "Groceries", amount: 78 }, { basedOn });
    await step("arrive", "answer");
    expect((await own).problem).toBeUndefined();
    expect(assignedTo(store, "Groceries")).toBe("78.00");
  },
);

test.each(["before it has its answer", "after it"])(
  "an undo pressed right after an own write takes that one back, %s (R49)",
  async (when) => {
    const { network, store, step } = await openBeforeReplaced();
    // The page knows this one as the latest, and it is not the one to take back.
    store.run("assign", { category: "Rent", amount: 11 });
    await step("arrive", "answer", "event", "event");
    expect(store.status()).toMatchObject({
      next_is_known: true,
      undo: { did: expect.any(String) },
    });
    // Somebody else changes another record just before, and the stream has not brought it.
    network.write("assign", { category: "Groceries", amount: 90 });
    store.run("assign", { category: "Rent", amount: 12 });
    if (when === "after it") await step("arrive", "answer");
    const undone = store.undo();
    const redone = store.redo();
    if (when !== "after it") await step("arrive", "answer");
    await step("arrive", "answer");
    expect((await undone).result?.did).toMatch(/^Undone: .* Rent to 12\.00$/);
    await step("arrive", "answer");
    expect((await redone).result?.did).toMatch(/^Redone: .* Rent to 12\.00$/);

    // A change of the same since then refuses it still.
    network.write("assign", { category: "Rent", amount: 13 });
    const late = store.undo();
    await step("arrive", "answer");
    expect((await late).problem).toMatchObject({ code: "stale" });
  },
);

/** What gets to the server, in order. A lost answer is sent for again, so that one is there twice. */
async function openWithSent() {
  const opened = await openBeforeReplaced();
  const sent = vi.spyOn(opened.network, "write");
  return { ...opened, sent: () => sent.mock.calls.map(([name]) => name) };
}

test("what is done after an Undo in the notice is sent after it", async () => {
  const { network, store, step, sent } = await openWithSent();
  const before = assignedTo(store, "Groceries");
  const first = store.run("assign", { category: "Groceries", amount: 77 });
  // The answer is still on its way.
  store.notice()?.undo?.();
  store.run("assign", { category: "Rent", amount: 12 });
  // An Undo of the frame in the same moment is about what was done last.
  const undone = store.undo();

  // The answer to the first is lost, so it is sent again with the same key.
  network.arrive(0);
  network.lose(0);
  await vi.advanceTimersByTimeAsync(250);
  await step("arrive", "answer", "arrive", "answer", "arrive", "answer", "arrive", "answer");
  expect(sent()).toEqual(["assign", "assign", "undo", "assign", "undo"]);
  expect((await first).problem).toBeUndefined();
  expect(assignedTo(store, "Groceries")).toBe(before);
  expect((await undone).result?.did).toMatch(/^Undone: .* Rent to 12\.00$/);
});

test("a Redo at once after an Undo in the notice does that change again", async () => {
  const { store, step, sent } = await openWithSent();
  store.run("assign", { category: "Groceries", amount: 77 });
  store.notice()?.undo?.();
  const redone = store.redo();
  await step("arrive", "answer", "arrive", "answer", "arrive", "answer");
  expect(sent()).toEqual(["assign", "undo", "redo"]);
  expect((await redone).result?.did).toMatch(/^Redone: .* Groceries to 77\.00$/);
});

test.each(["the notice", "the frame"])(
  "nothing is undone by %s when the write before it is refused",
  async (by) => {
    const { network, store, step, sent } = await openWithSent();
    // This one is there to be undone by mistake.
    store.run("assign", { category: "Rent", amount: 11 });
    await step("arrive", "answer", "event", "event");
    const basedOn = store.seen();
    network.write("assign", { category: "Groceries", amount: 90 });
    const refused = store.run("assign", { category: "Groceries", amount: 77 }, { basedOn });
    if (by === "the notice") store.notice()?.undo?.();
    else store.undo();
    store.redo();
    await step("arrive", "answer");
    expect((await refused).problem).toMatchObject({ code: "stale" });
    expect(store.waiting()).toBe(0);
    expect(sent()).toEqual(["assign", "assign", "assign"]);
    // The notice still says why.
    expect(store.notice()).toMatchObject({ refused: true, text: /changed since/ });
    await step("event");
    expect(assignedTo(store, "Rent")).toBe("11.00");
    expect(assignedTo(store, "Groceries")).toBe("90.00");
  },
);

test.each(["done", "not done"])(
  "an Undo in the notice that waits is not made on another budget, its write %s (R49)",
  async (was) => {
    const { network, store, step, replace } = await openWithSent();
    store.run("assign", { category: "Groceries", amount: 77 });
    store.notice()?.undo?.();
    if (was === "done") await step("arrive", "answer");
    replace();
    const { version } = network.now();
    // The stream tells it, and the budget is loaded beside what waits.
    await step("event", "event", "arrive", "answer", "arrive", "answer");
    expect(store.waiting()).toBe(0);
    expect(network.now().version).toBe(version);
    expect(store.status().history).toBe("2");
    expect(store.notice()).toMatchObject({ text: LOST, refused: true, undo: undefined });

    // The write of the budget before is no reason to leave out an Undo on this one.
    store.run("assign", { category: "Rent", amount: 12 });
    store.notice()?.undo?.();
    await step("arrive", "answer", "arrive", "answer");
    expect(store.notice()?.text).toMatch(/^Undone: .* Rent to 12\.00$/);
  },
);
