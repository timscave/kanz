// @vitest-environment node

import { afterEach, beforeEach, expect, test, vi } from "vitest";
import budget from "../mock/recorded/budget.json";
import { Network } from "../test/Network";
import { mockModule } from "../test/page";
import { Rules } from "./rules";
import { Store } from "./Store";
import { type Follower, httpServer, type Reply, route, type Server, withMonth } from "./server";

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
  // A band that was opened on the predicted number goes on showing it.
  const detail = store.read("get_category", { category: id });
  expect(detail).toMatchObject({ ok: { category: { name: "Climbing" } } });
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
