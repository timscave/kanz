/*
 * A month of budgeting from an empty budget: in the app, with nothing but what is on the screen, and
 * the same through `kanz mcp`. Both end with the same figures.
 */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { kanz, place, quit, stop, until } from "./app.mjs";
import { assistant } from "./assistant.mjs";

const PAYDAY = "2027-03-01";
const MIDDLE = "2027-03-15";
const NEXT = "2027-04-01";

/** What a person does, by what the screen says. */
function person(page) {
  const main = page.getByRole("main");
  const button = (name, within = page) =>
    within.getByRole("button", { name, exact: typeof name === "string" }).first();
  const band = (name) => page.getByRole("region", { name, exact: true });
  const self = {
    page,
    band,
    press: (name, within) => button(name, within).click(),
    type: (field, text, within = page) =>
      within.getByRole("textbox", { name: field, exact: true }).fill(text),
    async choose(field, name, within = page) {
      // Typed over what is there, as fill() is no change when it is the same.
      await within.getByRole("combobox", { name: field, exact: true }).selectText();
      await page.keyboard.type(name);
      await page.keyboard.press("Enter");
    },
    go: (screen) =>
      page.getByRole("navigation", { name: "Screens" }).getByRole("link", { name: screen }).click(),
    account: (name) =>
      page.getByRole("navigation", { name: "Accounts" }).getByRole("link", { name }).click(),
    reads: (text, within = main) => within.getByText(text, { exact: true }).first().waitFor(),
    has: (name) => button(name, main).waitFor(),
    heading: (name) => page.getByRole("heading", { level: 1, name, exact: true }).waitFor(),
    /** Marks all that is on the screen of an account and is not cleared yet. */
    async markCleared() {
      const show = page.getByRole("group", { name: "Show" });
      const filter = show.getByRole("button", { name: /^Not cleared \d/ });
      const count = Number((await filter.innerText()).match(/\d+/)[0]);
      await filter.click();
      const lines = page.getByRole("checkbox", { name: /^Choose/ });
      await until(`${count} lines`, async () => (await lines.count()) === count);
      for (const line of await lines.all()) await line.click();
      await self.press("Mark cleared");
    },
    async reconcile(name, balance, adjust) {
      await self.press("Reconcile");
      const form = band(`Reconcile ${name}`);
      await self.type("Real balance", balance, form);
      await self.press("Check", form);
      if (adjust) await self.press(adjust, form);
      await form.waitFor({ state: "detached" });
    },
    async addAccount(name, kind, fields, paidFrom) {
      await self.press("Add account");
      const form = band("Add account");
      await form.getByRole("radio", { name: kind, exact: true }).check({ force: true });
      for (const [field, value] of Object.entries({ Name: name, ...fields })) {
        await self.type(field, value, form);
      }
      if (paidFrom) await self.choose("Category", paidFrom, form);
      await self.press("Add the account", form);
      await self.heading(name);
    },
    /** Adds a transaction in the band that N opens. */
    async spend(amount, fields, kind) {
      await self.press("Add transaction");
      const form = band("New transaction");
      if (kind) await form.getByRole("radio", { name: kind }).check({ force: true });
      await self.type("Amount", amount, form);
      for (const [field, value] of Object.entries(fields)) {
        if (field === "Memo") await self.type(field, value, form);
        else await self.choose(field, value, form);
      }
      await self.press("Add", form);
      await form.waitFor({ state: "detached" });
    },
  };
  return self;
}

const GROUPS = {
  Bills: ["Rent", "Phone", "Car payment"],
  Everyday: ["Groceries", "Eating out", "Transport"],
};
const ASSIGNED = {
  Rent: "700",
  Phone: "25",
  "Car payment": "200",
  Groceries: "320+30",
  "Eating out": "60",
  Transport: "45",
};

/** An empty budget, its accounts and categories, the pay and where it goes. */
async function payday(me) {
  await me.choose("Currency", "EUR");
  await me.type("What is in it today", "1200");
  await me.press("Start budgeting");
  await me.heading("Monday 1 March");
  await me.reads("Nothing waits for you.");

  await me.go("Budget");
  await me.press("Add them in Settings");
  for (const [group, categories] of Object.entries(GROUPS)) {
    await me.press("New group");
    await me.type("Name", group);
    await me.page.keyboard.press("Enter");
    for (const category of categories) {
      await me.press(`Add category to ${group}`);
      await me.type("Name", category);
      await me.page.keyboard.press("Enter");
      await me.has(category);
    }
  }

  await me.addAccount("Cash", "Cash", { "What is in it today": "60" });
  await me.addAccount("Savings", "Savings", { "What is in it today": "800" });
  await me.addAccount(
    "Car loan",
    "Loan",
    { "Still owed today": "2400", "Payment each month": "200", Interest: "6" },
    "Car payment",
  );

  await me.spend("1850", { Payee: "Employer", Memo: "March pay" }, "Income");

  await me.go("Budget");
  await me.heading("March 2027");
  await me.page.getByRole("radio", { name: "Figures" }).check({ force: true });
  for (const [category, amount] of Object.entries(ASSIGNED)) {
    await me.type(`Assigned to ${category}`, amount);
    await me.page.keyboard.press("Enter");
  }
  await me.reads("2 530.00 ready to assign");

  await me.go("Goals");
  await me.press("New goal");
  const goal = me.band("New goal");
  await me.choose("Name", "Holiday", goal);
  await me.choose("Group", "Everyday", goal);
  await me.type("Amount", "900", goal);
  await me.choose("Due", "aug 2027", goal);
  await me.press("Create the goal", goal);
  await goal.waitFor({ state: "detached" });
  await me.press(/^Fund targets/);

  await me.spend("700", { Payee: "Landlord", Category: "Rent", Account: "Current account" });
  await me.spend("100", { From: "Current account", To: "Cash" }, "Transfer");
}

/** The middle of the month: spending, what it leaves to settle, and the accounts beside the bank. */
async function middle(me) {
  await me.account(/^Car loan/);
  await me.press("Record a payment");
  await me.press("Record");
  await me.reads("Payment from Current account");

  const current = { Account: "Current account" };
  await me.spend("62.40+18.10", { Payee: "Supermarket", Category: "Groceries", ...current });
  await me.press("Add transaction");
  const form = me.band("New transaction");
  await me.type("Amount", "90", form);
  await me.choose("Payee", "Supermarket", form);
  await me.choose("Account", "Current account", form);
  await me.press("Split over categories", form);
  await me.choose("Category 1", "Groceries", form);
  await me.type("Amount 1", "70", form);
  await me.choose("Category 2", "Eating out", form);
  await me.type("Amount 2", "20", form);
  await me.press("Add", form);
  await form.waitFor({ state: "detached" });
  await me.spend("55", { Payee: "Café", Category: "Eating out", Account: "Cash" });
  await me.spend("12", { Payee: "Kiosk", ...current });

  await me.go("Home");
  await me.press(/^Kiosk/);
  await me.choose("Category", "Transport");
  await me.press(/^Eating out/);
  await me.press("Another category");
  await me.choose("The category that gives", "Ready to assign");
  await me.press("Move");
  await me.reads("2 365.00 ready to assign");
  await me.press("Savings");
  await me.type("Real balance", "800", me.band("Savings"));
  await me.press("Check", me.band("Savings"));
  await me.has("Undo: Reconciled Savings at 800.00");

  await me.spend("500", { Payee: "Landlord", Category: "Rent", ...current });
  await me.press("Undo", me.page.getByRole("status"));

  await me.account(/^Current account/);
  await me.markCleared();
  await me.reconcile("Current account", "1867.50");
  await me.account(/^Cash/);
  await me.markCleared();
  await me.reconcile("Cash", "103", "Add an adjustment, −2.00");
  await me.go("Home");
  await me.reads("Nothing waits for you.");
}

/** The first of the next month: the same amounts again, and what the last one came to. */
async function next(me) {
  await me.go("Budget");
  await me.heading("April 2027");
  await me.press("Assign last month’s amounts");
  await me.reads("818.00 ready to assign");
  await me.go("Reports");
  await me.heading("Reports");
}

/** An input with every transaction of an account that is not cleared yet. */
const notCleared = (account) => async (session) => {
  const found = await session.call("find_transactions", { account, show: "not_cleared" });
  return { transactions: found.transactions.map(({ id }) => id) };
};

/**
 * The same as an assistant asks for it, day by day. An input that needs what was done before is made
 * from the session and the record of the last call.
 */
const ASKED = {
  [PAYDAY]: [
    ["start_budget", { currency: "EUR", account: { name: "Current account", balance: 1200 } }],
    ...Object.entries(GROUPS).flatMap(([group, categories]) => [
      ["manage_setup", { action: "add", what: "group", name: group }],
      ...categories.map((name) => [
        "manage_setup",
        { action: "add", what: "category", name, group },
      ]),
    ]),
    ["manage_setup", { action: "add", what: "account", name: "Cash", kind: "cash", balance: 60 }],
    [
      "manage_setup",
      { action: "add", what: "account", name: "Savings", kind: "savings", balance: 800 },
    ],
    [
      "manage_setup",
      {
        action: "add",
        what: "account",
        name: "Car loan",
        kind: "loan",
        balance: 2400,
        loan: { kind: "interest", payment: 200, rate: 6, category: "Car payment" },
      },
    ],
    [
      "add_transaction",
      {
        amount: 1850,
        direction: "received",
        payee: "Employer",
        category: "Ready to assign",
        account: "Current account",
        memo: "March pay",
      },
    ],
    ...Object.entries(ASSIGNED).map(([category, amount]) => ["assign", { category, amount }]),
    ["set_goal", { category: "Holiday", group: "Everyday", amount: 900, by: "2027-08" }],
    ["fund_targets", {}],
    [
      "add_transaction",
      { amount: 700, payee: "Landlord", category: "Rent", account: "Current account" },
    ],
    ["transfer", { from: "Current account", to: "Cash", amount: 100 }],
  ],
  [MIDDLE]: [
    ["record_loan_payment", { loan: "Car loan" }],
    [
      "add_transaction",
      {
        amount: "62.40+18.10",
        payee: "Supermarket",
        category: "Groceries",
        account: "Current account",
      },
    ],
    [
      "add_transaction",
      {
        amount: 90,
        payee: "Supermarket",
        account: "Current account",
        splits: [
          { category: "Groceries", amount: 70 },
          { category: "Eating out", amount: 20 },
        ],
      },
    ],
    ["add_transaction", { amount: 55, payee: "Café", category: "Eating out", account: "Cash" }],
    ["add_transaction", { amount: 12, payee: "Kiosk", account: "Current account" }],
    ["set_category", (_, last) => ({ transactions: [last], category: "Transport" })],
    ["cover_overspending", { category: "Eating out", from: "Ready to assign" }],
    ["reconcile", { account: "Savings", balance: 800 }],
    [
      "add_transaction",
      { amount: 500, payee: "Landlord", category: "Rent", account: "Current account" },
    ],
    ["undo", {}],
    ["mark_cleared", notCleared("Current account")],
    ["reconcile", { account: "Current account", balance: "1867.50" }],
    ["mark_cleared", notCleared("Cash")],
    ["reconcile", { account: "Cash", balance: 103, adjust: true }],
  ],
  [NEXT]: [["assign", { like: "last_month" }]],
};

/** What both budgets are asked at the end. */
const FIGURES = [
  ["get-overview"],
  ["get-month", "2027-03"],
  ["get-month", "2027-04"],
  ["get-setup"],
  ["list-goals"],
  ["get-loan", "Car loan"],
  ["spending-report"],
  ["income-report"],
  ["find-transactions", "--limit", "100"],
];

/** The words and the money of an answer, without the numbers of records and the times. */
function told(value) {
  if (Array.isArray(value)) return value.map(told);
  if (value === null || typeof value !== "object") return typeof value === "number" ? 0 : value;
  if ("milli" in value) return value.milli;
  const kept = Object.entries(value).filter(([name]) => name !== "latest" && name !== "at");
  return Object.fromEntries(kept.map(([name, one]) => [name, told(one)]));
}

function figures(env) {
  return FIGURES.map((command) => {
    const asked = spawnSync(kanz, [...command, "--json"], { env, encoding: "utf8" });
    assert.equal(asked.status, 0, `${command.join(" ")}: ${asked.stderr}`);
    return [command.join(" "), told(JSON.parse(asked.stdout))];
  });
}

async function inTheApp(here) {
  for (const [day, doThem] of [
    [PAYDAY, payday],
    [MIDDLE, middle],
    [NEXT, next],
  ]) {
    here.env.KANZ_TODAY = day;
    const { app, page, complaints } = await here.open(() => document.querySelector("h1"));
    page.setDefaultTimeout(5000);
    try {
      await doThem(person(page));
    } catch (error) {
      console.error(await page.locator("body").ariaSnapshot());
      throw error;
    }
    // The browser tells every refusal: one, of the cash that is not what the budget has.
    const refused = complaints.filter((one) => one.includes("409 (Conflict)"));
    assert.equal(refused.length, day === MIDDLE ? 1 : 0);
    assert.equal(complaints.length, refused.length, complaints.join("\n"));
    await quit(app);
  }
}

async function byAsking(here) {
  const made = spawnSync(kanz, ["init"], { env: here.env, encoding: "utf8" });
  assert.equal(made.status, 0, made.stderr);
  let last;
  for (const [day, calls] of Object.entries(ASKED)) {
    here.env.KANZ_TODAY = day;
    const session = await assistant(here.env);
    for (const [name, input] of calls) {
      const given = typeof input === "function" ? await input(session, last) : input;
      const done = await session.call(name, given);
      last = done.record;
    }
    await session.leave();
    await stop(here);
  }
}

export async function month() {
  const app = place();
  const asked = place();
  try {
    await Promise.all([inTheApp(app), byAsking(asked)]);
    const [seen, told] = [figures(app.env), figures(asked.env)];
    for (const [at, [name, answer]] of seen.entries()) assert.deepEqual(answer, told[at][1], name);
    console.log("month: the same figures in the app and through MCP");
  } catch (error) {
    console.error(app.log());
    throw error;
  } finally {
    app.clean();
    asked.clean();
  }
}
