import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { useState } from "react";
import { expect, test } from "vitest";
import { openApp, renderOnSample } from "../test/page";
import {
  useAmount,
  useConnection,
  useDay,
  useLines,
  useMonth,
  useOpened,
  usePreview,
  useRead,
  useSettings,
  useToday,
  useWrite,
} from ".";

const GROCERIES = "Groceries";
const text = (label: string) => screen.getByLabelText(label).textContent;

function Groceries() {
  const { data } = useRead("get_category", { category: GROCERIES });
  const run = useWrite();
  return (
    <>
      <output aria-label="Available">{data?.category.available.text}</output>
      <button type="button" onClick={() => run("assign", { category: GROCERIES, add: "100+20" })}>
        Assign
      </button>
      <button type="button" onClick={() => run("assign", { category: "No such one", amount: 1 })}>
        Fail
      </button>
    </>
  );
}

test("a write shows before the server has answered, and its answer changes nothing", async () => {
  const { store } = await renderOnSample(<Groceries />);
  const before = text("Available");
  const { version } = store.status();
  fireEvent.click(screen.getByRole("button", { name: "Assign" }));
  // No promise was waited for: this is the same frame.
  const shown = text("Available");
  expect(shown).not.toBe(before);
  expect(store.waiting()).toBe(1);
  expect(store.status().version).toBe(version);
  expect(store.notice()?.text).toBe("Assigned 120.00 to Groceries");
  await waitFor(() => expect(store.waiting()).toBe(0));
  expect(store.status().version).toBe(version + 1);
  expect(text("Available")).toBe(shown);
});

test("a refusal is in the notice, with what to do next", async () => {
  const { store } = await renderOnSample(<Groceries />);
  const before = text("Available");
  fireEvent.click(screen.getByRole("button", { name: "Fail" }));
  await waitFor(() => expect(store.notice()?.refused).toBe(true));
  expect(store.notice()?.text).toMatch(/No such one/);
  expect(text("Available")).toBe(before);
});

test("a notice that was closed does not come back with the answer", async () => {
  const { store } = await renderOnSample(<Groceries />);
  await act(async () => {
    const sent = store.run("assign", { category: GROCERIES, add: 5 });
    store.dismissNotice();
    await sent;
  });
  expect(store.notice()).toBeUndefined();
});

function Form() {
  const [typed, setTyped] = useState("");
  const { amount, problem } = useAmount(typed);
  const move = { from: "Vacation", to: GROCERIES, amount: typed };
  const { result } = usePreview("move_money", amount && move);
  const left = result?.effect.categories.find((one) => one.name === "Vacation")?.after.text;
  return (
    <>
      <input aria-label="Amount" value={typed} onChange={(event) => setTyped(event.target.value)} />
      <output aria-label="Read">{amount?.text ?? problem?.message}</output>
      <output aria-label="Leaves">{left}</output>
    </>
  );
}

test("a form reads a sum and says what the write would leave, and changes nothing", async () => {
  const { store } = await renderOnSample(<Form />);
  const { turn } = store.status();
  expect(text("Read")).toBe("Enter an amount.");
  fireEvent.change(screen.getByLabelText("Amount"), { target: { value: "100+50" } });
  expect(text("Read")).toBe("150.00");
  const vacation = store.read("get_category", { category: "Vacation" });
  if (vacation === "unknown" || vacation.problem) throw new Error("There is no Vacation");
  expect(text("Leaves")).not.toBe(vacation.ok.category.available.text);
  expect(text("Leaves")).toMatch(/^\d/);
  expect(store.status().turn).toBe(turn);
  expect(store.waiting()).toBe(0);
});

function Deleting({ transaction }: { readonly transaction: number }) {
  const { result, problem, waiting } = usePreview("delete_transaction", { transaction });
  return <output aria-label="Preview">{waiting ? "…" : (result?.did ?? problem?.message)}</output>;
}

test("a preview the page cannot work out comes from the server", async () => {
  // The latest one, which has its category: the budget in memory does not hold it.
  await renderOnSample(<Deleting transaction={550} />);
  expect(text("Preview")).toBe("…");
  await waitFor(() => expect(text("Preview")).toMatch(/^Deleted .*Marché central/));
});

function Search() {
  const [typed, setTyped] = useState("");
  const { data, lines, waiting } = useLines("find_transactions", { text: typed || undefined });
  return (
    <>
      <input aria-label="Search" value={typed} onChange={(event) => setTyped(event.target.value)} />
      <output aria-label="Found">{data?.count}</output>
      <output aria-label="Lines">{lines.length}</output>
      <output aria-label="Waiting">{String(waiting)}</output>
    </>
  );
}

test("a list keeps its lines until the next answer is there", async () => {
  await renderOnSample(<Search />);
  expect(text("Found")).toBe("");
  await waitFor(() => expect(text("Found")).toBe("368"));
  expect(text("Lines")).toBe("100");
  fireEvent.change(screen.getByLabelText("Search"), { target: { value: "caf" } });
  expect([text("Found"), text("Waiting")]).toEqual(["368", "true"]);
  await waitFor(() => expect(text("Waiting")).toBe("false"));
  expect(Number(text("Found"))).toBeLessThan(20);
});

function More() {
  const { lines, more } = useLines("find_transactions", {});
  return (
    <button type="button" onClick={more}>
      {lines.length}
    </button>
  );
}

test("a list has more lines when it is asked for them, and stops at the last", async () => {
  await renderOnSample(<More />);
  const button = screen.getByRole("button");
  await waitFor(() => expect(button.textContent).toBe("100"));
  fireEvent.click(button);
  await waitFor(() => expect(button.textContent).toBe("368"));
  fireEvent.click(button);
  await act(async () => {});
  expect(button.textContent).toBe("368");
});

function Facts() {
  const { currency } = useSettings();
  const month = useMonth("2026-12");
  const facts = {
    currency,
    today: useToday(),
    day: useDay("2026-12-13")?.text,
    noDay: useDay("nonsense"),
    title: month?.title,
    next: month?.next,
    thisMonth: useMonth()?.month,
    ...useConnection(),
    seen: useOpened().writes,
  };
  return <output aria-label="Facts">{JSON.stringify(facts)}</output>;
}

test("settings, today, days, months and the connection", async () => {
  await renderOnSample(<Facts />);
  await waitFor(() => expect(text("Facts")).toContain('"connected":true'));
  expect(JSON.parse(text("Facts") ?? "")).toEqual({
    currency: "MAD",
    today: "2026-12-15",
    day: "Sun 13",
    title: "December 2026",
    next: "2027-01",
    thisMonth: "2026-12",
    connected: true,
    waiting: 0,
    seen: 0,
  });
});

test("the frame has the accounts, the things to do, Undo and Redo of the budget", async () => {
  const { store } = await openApp("/");
  expect(await screen.findByRole("link", { name: /Savings 35\u202f043\.00/ })).toBeDefined();
  expect(screen.getByRole("link", { name: /Home/ }).textContent).toBe("Home9 to do");
  const undo = () => screen.getByRole<HTMLButtonElement>("button", { name: "Undo" });
  await waitFor(() => expect(undo().disabled).toBe(false));

  await act(async () => void (await store.run("assign", { category: GROCERIES, add: 50 })));
  const notice = screen.getByRole("status");
  expect(notice.textContent).toContain("Assigned 50.00 to Groceries");
  await act(async () => void (await store.undo()));
  expect(screen.getByRole("status").textContent).toBe("Undone: Assigned 50.00 to Groceries");
  expect(store.status().redo?.did).toBe("Assigned 50.00 to Groceries");
});

test("the keys and buttons for what has no form yet open its place", async () => {
  await openApp("/");
  fireEvent.keyDown(await screen.findByRole("heading", { level: 1 }), { key: "k", ctrlKey: true });
  expect(await screen.findByRole("dialog", { name: "Search" })).toBeDefined();
});
