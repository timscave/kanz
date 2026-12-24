import sample from "../../../docs/design/sample.json";
import type { StripPart } from "../parts/Strip";
import type { Amount } from "../parts/types";

/** The formatter is in `kanz-core`. The mock has no server to ask, so it writes the sample's itself. */
export function amount(units: number): Amount {
  const [whole = "", decimals] = Math.abs(units).toFixed(2).split(".");
  const text = `${whole.replace(/\B(?=(\d{3})+$)/g, "\u202f")}.${decimals}`;
  return { milli: Math.round(units * 1000), text: units < 0 ? `\u2212${text}` : text };
}

export interface MockCategory {
  readonly name: string;
  readonly group: string;
  readonly colour: string;
  readonly assigned: Amount;
  readonly activity: Amount;
  readonly spent: Amount;
  readonly available: Amount;
  readonly goal?: Amount;
  readonly moreNeeded?: Amount;
}

interface MockGroup {
  readonly name: string;
  readonly colour: string;
  readonly categories: readonly MockCategory[];
  readonly assigned: Amount;
  readonly spent: Amount;
  readonly available: Amount;
}

type SampleCategory = {
  readonly name: string;
  readonly assigned: number;
  readonly activity: number;
  readonly available: number;
  readonly goalAmount?: number;
  readonly moreNeeded?: number;
};

const sum = (of: readonly SampleCategory[], key: "assigned" | "activity" | "available") =>
  of.reduce((total, one) => total + one[key], 0);

export const groups: readonly MockGroup[] = sample.groups.map(({ name, colour, categories }) => {
  const all: readonly SampleCategory[] = categories;
  return {
    name,
    colour,
    categories: all.map((one) => ({
      name: one.name,
      group: name,
      colour,
      assigned: amount(one.assigned),
      activity: amount(one.activity),
      spent: amount(-one.activity),
      available: amount(one.available),
      goal: one.goalAmount === undefined ? undefined : amount(one.goalAmount),
      moreNeeded: one.moreNeeded === undefined ? undefined : amount(one.moreNeeded),
    })),
    assigned: amount(sum(all, "assigned")),
    spent: amount(-sum(all, "activity")),
    available: amount(sum(all, "available")),
  };
});

export const categories = groups.flatMap((group) => group.categories);

export const totals = {
  ready: amount(sample.totals.rta),
  assigned: amount(sample.totals.as),
  spent: amount(sample.totals.spent),
  overspent: amount(sample.totals.over),
};

/** The groups with a twentieth of the month, the biggest first, and the others as one. */
export const stripParts: readonly StripPart[] = (() => {
  const month = totals.assigned.milli + totals.ready.milli;
  const named = groups
    .filter((group) => group.assigned.milli * 20 >= month)
    .sort((a, b) => b.assigned.milli - a.assigned.milli)
    .slice(0, 6);
  const others = groups.filter((group) => !named.includes(group));
  const total = (key: "assigned" | "spent") =>
    amount(others.reduce((all, group) => all + group[key].milli, 0) / 1000);
  return [
    ...named.map(({ name, colour, assigned, spent }) => ({ name, colour, had: assigned, spent })),
    { name: `${others.length} smaller groups`, had: total("assigned"), spent: total("spent") },
  ];
})();

export const accounts = sample.accounts.map(({ name, balance }, index) => ({
  id: index + 1,
  name,
  balance: amount(balance),
}));

export interface MockTransaction {
  readonly id: number;
  readonly day: number;
  readonly payee: string;
  readonly category?: MockCategory;
  /** In place of a category: a split or a transfer. */
  readonly between?: { readonly words: string; readonly icon: "split" | "swap" };
  readonly memo?: string;
  readonly account: string;
  readonly amount: Amount;
  readonly cleared: "no" | "yes" | "reconciled";
}

type SampleTransaction = Omit<(typeof sample.transactions)[number], "category"> & {
  readonly category: string | null;
  readonly memo?: string;
  readonly split?: readonly unknown[];
  readonly transferTo?: string;
};

function between(one: SampleTransaction): MockTransaction["between"] {
  if (one.split) return { words: `Split, ${one.split.length} categories`, icon: "split" };
  if (!one.transferTo) return undefined;
  return { words: `Transfer ${one.amount < 0 ? "to" : "from"} ${one.transferTo}`, icon: "swap" };
}

const payee = ({ payee: name, transferTo, amount: moved }: SampleTransaction): string =>
  transferTo ? `${moved < 0 ? "To" : "From"} ${name}` : name;

export const transactions: readonly MockTransaction[] = (
  sample.transactions as readonly SampleTransaction[]
).map((one, index) => ({
  id: index + 1,
  day: one.day,
  payee: payee(one),
  category: categories.find((category) => category.name === one.category && !one.transferTo),
  between: between(one),
  memo: one.memo,
  account: one.account,
  amount: amount(one.amount),
  cleared: one.cleared as MockTransaction["cleared"],
}));

const DAYS = ["Tue", "Wed", "Thu", "Fri", "Sat", "Sun", "Mon"];
/** A day of December 2026, seen on the 15th. */
export const dayText = (day: number): string =>
  day === 15 ? "Today" : day === 14 ? "Yesterday" : `${DAYS[(day - 1) % 7]} ${day}`;
