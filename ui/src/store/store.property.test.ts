// @vitest-environment node

import fc from "fast-check";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Writes } from "../api/generated";
import { NO_BUDGET } from "../mock/empty";
import { Network } from "../test/Network";
import { mockModule } from "../test/page";
import { Rules } from "./rules";
import { Store, type WriteName } from "./Store";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

/** Four categories, two accounts and a loan, so that writes often meet. */
const SET_UP: readonly (readonly [WriteName, object])[] = [
  [
    "start_budget",
    { currency: "MAD", account: { name: "Current", kind: "current", balance: 900 } },
  ],
  ["manage_setup", { action: "add", what: "account", name: "Cash", kind: "cash", balance: 100 }],
  ["manage_setup", { action: "add", what: "group", name: "Daily" }],
  ["manage_setup", { action: "add", what: "category", name: "Food", group: "Daily" }],
  ["manage_setup", { action: "add", what: "category", name: "Fun", group: "Daily" }],
  ["add_transaction", { amount: 40, title: "Market", account: "Cash", category: "Food" }],
  ["add_transaction", { amount: 15, title: "Cinema", account: "Current", category: null }],
];

/** Another budget, in which the numbers of the first one are other records. */
const ANOTHER: typeof SET_UP = [
  ["start_budget", { currency: "MAD", account: { name: "Purse", kind: "cash", balance: 70 } }],
  ["manage_setup", { action: "add", what: "account", name: "Bank", kind: "current", balance: 800 }],
  ["manage_setup", { action: "add", what: "group", name: "House" }],
  ["manage_setup", { action: "add", what: "category", name: "Garden", group: "House" }],
  ["manage_setup", { action: "add", what: "category", name: "Rent", group: "House" }],
  ["add_transaction", { amount: 9, title: "Seeds", account: "Purse", category: null }],
  ["add_transaction", { amount: 30, title: "Tools", account: "Bank", category: "Garden" }],
];

const which = fc.nat({ max: 9 });
const amount = fc.integer({ min: 1, max: 60 });

/** What somebody may do. The numbers choose among the records there are when it is done. */
const doing = fc.oneof(
  fc.record({ do: fc.constant("assign"), which, amount }),
  fc.record({ do: fc.constant("add"), which, amount }),
  fc.record({ do: fc.constant("move"), which, amount }),
  fc.record({ do: fc.constant("spend"), which, amount }),
  fc.record({ do: fc.constant("settle"), which, amount }),
  fc.record({ do: fc.constant("edit"), which, amount }),
  fc.record({ do: fc.constant("delete"), which, amount }),
  fc.record({ do: fc.constant("category"), which, amount }),
  fc.record({ do: fc.constant("rename"), which, amount }),
  fc.record({ do: fc.constant("reconcile"), which, amount }),
  fc.record({ do: fc.constant("undo"), which, amount }),
  fc.record({ do: fc.constant("redo"), which, amount }),
);
type Doing = typeof doing extends fc.Arbitrary<infer T> ? T : never;

interface Records {
  readonly categories: readonly number[];
  readonly accounts: readonly number[];
  readonly transactions: readonly number[];
}

const pick = (from: readonly number[], at: number): number => from[at % from.length] ?? 0;

/** The operation and its input, for the records its author sees. Some of these are refused. */
function written({ do: what, which: at, amount: units }: Doing, records: Records, title: string) {
  const category = pick(records.categories, at);
  const transaction = pick(records.transactions, at);
  const write = <Name extends WriteName>(name: Name, input: Writes[Name]) => ({ name, input });
  switch (what) {
    case "assign":
      return write("assign", { category, amount: units });
    case "add":
      return write("assign", { category, add: `${units}+0.50` });
    case "move":
      return write("move_money", {
        from: category,
        to: pick(records.categories, at + units),
        amount: units,
      });
    case "spend":
      return write("add_transaction", {
        amount: units,
        account: pick(records.accounts, at),
        // One without a category is in the budget with its title, so it can be counted.
        category: units % 2 > 0 ? category : null,
        title,
      });
    case "settle":
      return write("edit_transaction", { transaction, category });
    case "edit":
      return write("edit_transaction", { transaction, amount: units, title });
    case "delete":
      return write("delete_transaction", { transaction });
    case "category":
      return write("manage_setup", {
        action: "add",
        what: "category",
        name: `Category ${units % 8}`,
        group: "Daily",
      });
    case "rename":
      return write("manage_setup", {
        action: "rename",
        what: "category",
        target: category,
        name: `Category ${units % 8}`,
      });
    case "reconcile":
      return write("reconcile", {
        account: pick(records.accounts, at),
        balance: units,
        adjust: true,
      });
    case "undo":
      return write("undo", {});
    default:
      return write("redo", {});
  }
}

const at = fc.nat({ max: 5 });
const step = fc.oneof(
  {
    weight: 5,
    arbitrary: fc.record({ who: fc.constant("page" as const), doing, seen: fc.boolean() }),
  },
  { weight: 1, arbitrary: fc.record({ who: fc.constant("notice" as const) }) },
  { weight: 2, arbitrary: fc.record({ who: fc.constant("other" as const), doing }) },
  { weight: 5, arbitrary: fc.record({ net: fc.constant("arrive" as const), at }) },
  { weight: 5, arbitrary: fc.record({ net: fc.constant("answer" as const), at }) },
  { weight: 5, arbitrary: fc.record({ net: fc.constant("event" as const), at }) },
  { weight: 2, arbitrary: fc.record({ net: fc.constant("lose" as const), at }) },
  { weight: 1, arbitrary: fc.record({ net: fc.constant("cut" as const), at }) },
  { weight: 1, arbitrary: fc.record({ net: fc.constant("restart" as const), at }) },
  { weight: 1, arbitrary: fc.record({ net: fc.constant("serveAgain" as const), at }) },
  { weight: 1, arbitrary: fc.record({ net: fc.constant("replace" as const), at }) },
  { weight: 2, arbitrary: fc.record({ net: fc.constant("wait" as const), at }) },
);

interface Snapshot {
  readonly categories: readonly { readonly id: number }[];
  readonly accounts: readonly { readonly id: number }[];
  readonly needs_category: readonly { readonly id: number; readonly title: string }[];
}

/** The records in a budget. Of the transactions, the ones in it and a few that were made. */
const recordsOf = (snapshot: Snapshot, made: readonly number[]): Records => ({
  categories: snapshot.categories.map((one) => one.id),
  accounts: snapshot.accounts.map((one) => one.id),
  transactions: [...snapshot.needs_category.map((one) => one.id), ...made.slice(-4)],
});

/** The numbers the page made up itself, in an input. */
const predictedIn = (input: object): number[] =>
  Object.values(input).filter((value) => typeof value === "number" && value < -1e12);

const settled = () => vi.advanceTimersByTimeAsync(0);

async function served(setUp: typeof SET_UP) {
  const network = new Network(await Rules.start(await mockModule()), NO_BUDGET);
  for (const [name, input] of setUp) {
    const { problem } = network.write(name, input as Record<string, unknown>);
    if (problem) throw new Error(`${name}: ${problem.message}`);
  }
  return network;
}

async function open() {
  const module = await mockModule();
  const network = await served(SET_UP);
  const page = await Rules.start(module);
  const store = new Store(page, network, network.loaded());
  const shown = () => page.must<Snapshot>('"snapshot"');
  return { network, store, shown };
}

/** Swaps too: a write is only ever done on the budget it was made for (R49, R51, R52). */
test("after any writes and any network, the page shows what the server holds", async () => {
  const another = (await served(ANOTHER)).now();
  const tally = {
    replaced: 0,
    runs: 0,
    predicted: 0,
    unknown: 0,
    refused: 0,
    done: 0,
    others: 0,
    taken_back: 0,
    checks: 0,
  };
  await fc.assert(
    fc.asyncProperty(fc.array(step, { minLength: 5, maxLength: 60 }), async (steps) => {
      const { network, store, shown } = await open();
      const made: number[] = [];
      const outcomes: Promise<void>[] = [];

      /** What became of the writes that made a record, by the number the page gave it. */
      const makers = new Map<number, "done" | "refused">();
      /** The version of the last own write that has its answer, for each file. */
      const answered = new Map<string, number>();
      let { history } = store.status();

      /** With nothing of its own on its way, what is shown is what the server had then. */
      const check = () => {
        const titles = shown().needs_category.map((one) => one.title);
        expect(new Set(titles).size, "a write shows twice").toBe(titles.length);
        const { opened, version } = store.status();
        // One that waits for somebody else's change before it is shown until that comes.
        const isAhead = (answered.get(opened) ?? 0) > version;
        if (store.waiting() > 0 || isAhead) return;
        tally.checks += 1;
        expect(JSON.stringify(shown())).toBe(network.history.get(`${opened} ${version}`));
      };

      for (const one of steps) {
        if ("who" in one) {
          if (one.who === "page") {
            const title = `own ${outcomes.length}`;
            const { name, input } = written(one.doing, recordsOf(shown(), made), title);
            const madeFor = history;
            const sent = store.run(name, input, one.seen ? { basedOn: store.seen() } : {});
            tally[sent.predicted ? "predicted" : "unknown"] += 1;
            if (sent.predicted?.record) made.push(sent.predicted.record);
            outcomes.push(
              sent.then(({ result, problem, opened = "" }) => {
                const became = problem ? "refused" : "done";
                tally[became] += 1;
                const record = sent.predicted?.record;
                if (record) makers.set(record, became);
                if (problem?.message.includes("what it is about was not")) {
                  const about = predictedIn(input).map((id) => makers.get(id));
                  expect(about, "refused for a record that was saved").toContain("refused");
                }
                if (!result) {
                  if (problem?.message.includes("replaced")) tally.replaced += 1;
                  return;
                }
                expect(opened.split("-")[0], "done on another budget").toBe(madeFor);
                if (result.record && madeFor === history) made.push(result.record);
                answered.set(opened, Math.max(answered.get(opened) ?? 0, result.version));
              }),
            );
          } else if (one.who === "notice") {
            const undo = store.notice()?.undo;
            if (undo) tally.taken_back += 1;
            undo?.();
          } else {
            const { snapshot } = network.now();
            const records = recordsOf(snapshot as Snapshot, made);
            const { name, input } = written(one.doing, records, `other ${tally.others}`);
            network.write(name, input as Record<string, unknown>);
            tally.others += 1;
          }
        } else if (one.net === "wait") await vi.advanceTimersByTimeAsync(5000);
        else if (one.net === "replace") network.replace(another);
        else network[one.net](one.at);
        await settled();
        if (store.status().history !== history) {
          // The page closes every form then: no number of the one before is left.
          history = store.status().history;
          made.length = 0;
        }
        check();
      }

      // The network works again, and everything arrives.
      for (let quiet = 0; quiet < 2; ) {
        const moved = [network.arrive(0), network.answer(0), network.event()].includes(true);
        await vi.advanceTimersByTimeAsync(moved ? 0 : 5000);
        quiet = moved ? 0 : quiet + 1;
      }
      await Promise.all(outcomes);
      const now = network.now();
      expect(store.waiting()).toBe(0);
      expect(store.status()).toMatchObject({
        opened: network.opened,
        version: now.version,
        undo: now.undo,
        redo: now.redo,
        lost: false,
      });
      expect(shown()).toEqual(now.snapshot);
      store.close();
      tally.runs += 1;
    }),
    { numRuns: Number(process.env.KANZ_RUNS ?? 500) },
  );
  console.info(JSON.stringify(tally));
  // It says nothing if nothing happened in it.
  expect(tally.predicted).toBeGreaterThan(tally.unknown);
  expect(tally.refused).toBeGreaterThan(tally.runs / 10);
  expect(tally.replaced).toBeGreaterThan(tally.runs / 100);
  expect(tally.taken_back).toBeGreaterThan(tally.runs / 10);
});
