import { useState } from "react";
import { useSearchParams } from "react-router";
import type { AccountView, CategoryView, ToDo, TransactionView } from "../../store";

/** What a thing to do is about. `key` names it in the address: `cover-14`. */
export type Thing = { readonly key: string; readonly name: string } & (
  | { readonly kind: "sort"; readonly transaction: TransactionView }
  | { readonly kind: "cover" | "fund"; readonly category: CategoryView }
  | { readonly kind: "reconcile"; readonly account: AccountView }
);

/** In the order of the list. */
export const thingsOf = (toDo: ToDo): readonly Thing[] => [
  ...toDo.needs_category.map((transaction) => ({
    key: `sort-${transaction.id}`,
    name: transaction.title,
    kind: "sort" as const,
    transaction,
  })),
  ...toDo.overspent.map((category) => ({
    key: `cover-${category.id}`,
    name: category.name,
    kind: "cover" as const,
    category,
  })),
  ...toDo.underfunded.map((category) => ({
    key: `fund-${category.id}`,
    name: category.name,
    kind: "fund" as const,
    category,
  })),
  ...toDo.reconcile.map((account) => ({
    key: `reconcile-${account.id}`,
    name: account.name,
    kind: "reconcile" as const,
    account,
  })),
];

/**
 * The thing that is open: the one in the address, else the first. When it is settled, the one that
 * takes its place in the list.
 */
export function useChosen(things: readonly Thing[]): Thing | undefined {
  const asked = useSearchParams()[0].get("open");
  const [last, setLast] = useState({ asked, key: asked, at: 0 });
  const key = asked === last.asked ? last.key : asked;
  const found = things.findIndex((thing) => thing.key === key);
  const at = found >= 0 ? found : Math.max(0, Math.min(last.at, things.length - 1));
  const chosen = things[at];
  const now = { asked, key: chosen?.key ?? null, at };
  if (now.asked !== last.asked || now.key !== last.key || now.at !== last.at) setLast(now);
  return chosen;
}
