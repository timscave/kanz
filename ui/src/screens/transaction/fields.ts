import type {
  AccountView,
  EditTransactionInput,
  SplitInput,
  TransactionView,
  Writes,
} from "../../store";

export type Kind = "spending" | "income" | "transfer";

/** A line of a split, as it is typed. */
export interface Part {
  /** Tells it from the others while the form is open. */
  readonly id: number;
  readonly category: number | null;
  readonly amount: string;
  readonly memo: string;
}

/** What the form holds. Amounts are as they were typed: `kanz-core` reads them. */
export interface Fields {
  readonly kind: Kind;
  readonly amount: string;
  /** The number of a payee, or the name of a new one. */
  readonly payee: number | string | null;
  /** 0 is Ready to assign. */
  readonly category: number | null;
  /** The lines of a split, or nothing for one category. */
  readonly parts: readonly Part[] | null;
  readonly date: string;
  /** The account, or the one a transfer leaves. */
  readonly account: number | null;
  /** The account a transfer goes to. */
  readonly to: number | null;
  readonly memo: string;
  readonly cleared: boolean;
  readonly unlock: boolean;
}

/** An amount without its sign, which the kind already tells. */
export const unsigned = (text: string): string => text.replace(/^−/, "");

/** `count` of a thing: "1 transaction", "2 transactions". */
export const countOf = (count: number, thing: string): string =>
  `${count} ${thing}${count === 1 ? "" : "s"}`;

/** The fields of a transaction that is there. */
export function fieldsOf(one: TransactionView): Fields {
  const out = one.amount.milli < 0;
  const other = one.transfer?.id ?? null;
  return {
    kind: one.transfer ? "transfer" : out ? "spending" : "income",
    amount: unsigned(one.amount.text),
    payee: one.payee?.id ?? null,
    category: one.lines[0]?.category?.id ?? null,
    parts:
      one.lines.length > 1
        ? one.lines.map((line, id) => ({
            id,
            category: line.category?.id ?? null,
            amount: `${line.amount.milli < 0 === out ? "" : "−"}${unsigned(line.amount.text)}`,
            memo: line.memo,
          }))
        : null,
    date: one.date,
    account: one.transfer && !out ? other : one.account.id,
    to: one.transfer ? (out ? other : one.account.id) : null,
    memo: one.memo,
    cleared: one.cleared !== "uncleared",
    unlock: false,
  };
}

type FormWrite = "add_transaction" | "transfer" | "edit_transaction";
export type Write = {
  readonly [Name in FormWrite]: { readonly name: Name; readonly input: Writes[Name] };
}[FormWrite];

const direction = (kind: Kind) => (kind === "income" ? "received" : "spent");

function splitsOf(parts: readonly Part[]): readonly SplitInput[] {
  const typed = parts.filter((part) => part.category !== null || part.amount.trim() !== "");
  return (typed.length > 0 ? typed : parts.slice(0, 1)).map(({ category, amount, memo }) => ({
    category,
    amount,
    ...(memo && { memo }),
  }));
}

/** Whether money goes from the budget to an account beside it. A loan has a category of its own. */
export const leavesBudget = (from?: AccountView, to?: AccountView): boolean =>
  Boolean(from?.on_budget && to && !to.on_budget && to.kind !== "loan");

/** The write that adds what was typed. */
export function addOf(now: Fields, from?: AccountView, to?: AccountView): Write {
  const { amount, date, memo, cleared, category } = now;
  if (now.kind === "transfer") {
    const named = leavesBudget(from, to) && category !== null && { category };
    const accounts = { from: now.account ?? "", to: now.to ?? "" };
    return { name: "transfer", input: { amount, ...accounts, date, memo, cleared, ...named } };
  }
  const place = !from?.on_budget ? {} : now.parts ? { splits: splitsOf(now.parts) } : { category };
  return {
    name: "add_transaction",
    input: {
      amount,
      direction: direction(now.kind),
      account: now.account,
      ...(now.payee !== null && { payee: now.payee }),
      date,
      memo,
      cleared,
      ...place,
    },
  };
}

/** The write that changes what is not as it was. Nothing when all of it is. */
export function editOf(
  one: TransactionView,
  before: Fields,
  now: Fields,
  onBudget: boolean,
): Write | undefined {
  const turned = now.amount !== before.amount || now.kind !== before.kind;
  const splitAgain = now.parts && (now.parts !== before.parts || turned);
  const onePlace = !now.parts && (before.parts !== null || now.category !== before.category);
  const changes: Omit<EditTransactionInput, "transaction"> = {
    ...(now.amount !== before.amount && { amount: now.amount }),
    ...(now.kind !== before.kind && { direction: direction(now.kind) }),
    ...(now.account !== before.account && { account: now.account }),
    ...(now.payee !== before.payee && { payee: now.payee }),
    ...(now.date !== before.date && { date: now.date }),
    ...(now.memo !== before.memo && { memo: now.memo }),
    ...(now.cleared !== before.cleared && { cleared: now.cleared }),
    ...(onBudget && splitAgain && now.parts && { splits: splitsOf(now.parts) }),
    ...(onBudget && onePlace && { category: now.category }),
    ...(now.unlock && { unlock: true }),
  };
  if (Object.keys(changes).length === 0) return undefined;
  return { name: "edit_transaction", input: { transaction: one.id, ...changes } };
}
