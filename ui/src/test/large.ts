import { Rules } from "../store/rules";
import type { Input, Operation } from "../store/server";
import { Network } from "./Network";
import { mockModule } from "./page";

/** A budget before it was started, as the server gives it. */
export const NO_BUDGET = {
  version: 0,
  today: "2026-12-15",
  undo: null,
  redo: null,
  snapshot: {
    version: 0,
    settings: null,
    accounts: [],
    groups: [],
    categories: [],
    payees: [],
    loans: [],
    targets: [],
    notes: [],
    category_months: [],
    months: [],
    account_months: [],
    balances: [],
    needs_category: [],
    last_uses: [],
    uses: [],
  },
};

const GROUPS = 20;
const CATEGORIES = 60;
const MONTHS = 60;
const PAYEES_A_MONTH = 5;

/**
 * A budget as large as `kanz_commands::sample::seed_large` makes: 60 categories in 20 groups, 15
 * goals and three loans, with something in every category in each month of five years. The page
 * never holds the transactions, so one a month, split over every category, is enough of them.
 */
export async function largeBudget(): Promise<Network> {
  const network = new Network(await Rules.start(await mockModule()), {
    ...NO_BUDGET,
    today: "2022-01-01",
  });
  const write = (name: Operation, input: Input) => {
    const { problem } = network.write(name, input);
    if (problem) throw new Error(`${name} ${JSON.stringify(input)}: ${problem.message}`);
  };
  const add = (what: string, fields: Input) =>
    write("manage_setup", { action: "add", what, ...fields });

  write("start_budget", {
    currency: "MAD",
    account: { name: "Current", kind: "current", balance: 100_000 },
  });
  for (let at = 0; at < GROUPS; at += 1) add("group", { name: `Group ${at}` });
  const names = Array.from({ length: CATEGORIES }, (_, at) => `Category ${at} of the budget`);
  names.forEach((name, at) => {
    add("category", { name, group: `Group ${at % GROUPS}` });
  });
  for (const name of names.slice(0, 15)) {
    write("set_goal", { category: name, amount: 9000, by: "2027-06" });
  }
  for (let at = 0; at < 3; at += 1) {
    const loan = { kind: "interest", original: 80_000, rate: 6.5, payment: 1450, payment_day: 5 };
    add("account", { name: `Loan ${at}`, kind: "loan", balance: 80_000, loan });
  }
  for (const category of names) write("assign", { category, amount: 100 });
  for (let at = 0; at < MONTHS; at += 1) {
    const month = `${2022 + Math.floor(at / 12)}-${String((at % 12) + 1).padStart(2, "0")}`;
    if (at > 0) write("assign", { like: "last_month", month });
    write("add_transaction", { amount: 9000, direction: "received", date: `${month}-01` });
    write("add_transaction", {
      amount: CATEGORIES * 90,
      date: `${month}-09`,
      splits: names.map((category) => ({ category, amount: 90 })),
    });
    for (let payee = 0; payee < PAYEES_A_MONTH; payee += 1) {
      write("add_transaction", {
        amount: 10 + payee,
        payee: `Payee ${at * PAYEES_A_MONTH + payee}`,
        category: names[payee],
        date: `${month}-11`,
      });
    }
  }
  return network;
}
