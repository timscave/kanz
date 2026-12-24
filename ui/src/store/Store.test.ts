// @vitest-environment node

import { afterEach, beforeEach, expect, test, vi } from "vitest";
import budget from "../mock/recorded/budget.json";
import { Network } from "../test/Network";
import { mockModule } from "../test/page";
import { Rules } from "./rules";
import { Store } from "./Store";
import { httpServer, route, withMonth } from "./server";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});
const settled = () => vi.advanceTimersByTimeAsync(0);

async function open() {
  const module = await mockModule();
  const network = new Network(await Rules.start(module), budget.start);
  const store = new Store(await Rules.start(module), network, network.bytes());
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
  expect(route("edit_transaction", { transaction: 8, payee: null })).toEqual({
    path: "/v1/transactions/8",
    rest: { payee: null },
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
