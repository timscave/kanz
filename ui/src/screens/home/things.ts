import { useState } from "react";
import { useSearchParams } from "react-router";
import type { AccountView, CategoryView, Conflict, ToDo, TransactionView } from "../../store";

/** What a thing to do is about. `key` names it in the address: `cover-14`. */
export type Thing = { readonly key: string; readonly name: string } & (
  | { readonly kind: "conflict"; readonly conflict: Conflict }
  | { readonly kind: "sort"; readonly transaction: TransactionView }
  | { readonly kind: "cover" | "fund"; readonly category: CategoryView }
  | { readonly kind: "reconcile"; readonly account: AccountView }
);

/** The name of a conflict in the address of Home. */
export const conflictKey = (conflict: number) => `conflict-${conflict}`;

/** In the order of the list. */
export const thingsOf = (toDo: ToDo, conflicts: readonly Conflict[]): readonly Thing[] => [
  ...conflicts.map((conflict) => ({
    key: conflictKey(conflict.conflict),
    name: conflict.mine.did,
    kind: "conflict" as const,
    conflict,
  })),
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

interface Last {
  readonly asked: string | null;
  readonly key: string | null;
  readonly at: number;
  readonly thing?: Thing;
}

interface Chosen {
  readonly chosen: Thing | undefined;
  /** Lets one go that stayed. The one in its place in the list opens. */
  readonly leave: () => void;
}

/**
 * The thing that is open: the one in the address, else the first. When it is settled, the one that
 * takes its place in the list. One that is not in the list any more and `stays` waits for the person.
 * Without `things`, which are not all known yet, nothing is open.
 */
export function useChosen(
  things: readonly Thing[] | undefined,
  stays: (thing: Thing) => boolean,
): Chosen {
  const asked = useSearchParams()[0].get("open");
  const [last, setLast] = useState<Last>({ asked, key: asked, at: 0 });
  const leave = () => setLast(({ thing: _, ...rest }) => rest);
  if (!things) return { chosen: undefined, leave };
  const key = asked === last.asked ? last.key : asked;
  const found = things.findIndex((thing) => thing.key === key);
  const at = found >= 0 ? found : Math.max(0, Math.min(last.at, things.length - 1));
  const held = found < 0 && last.thing?.key === key && stays(last.thing) ? last.thing : undefined;
  const chosen = held ?? things[at];
  const now = { asked, key: chosen?.key ?? null, at, thing: chosen };
  // The thing itself is not known yet when its key came from the address.
  const isNew = now.key !== last.key || now.at !== last.at || (chosen && !last.thing);
  if (isNew || now.asked !== last.asked) setLast(now);
  return { chosen, leave };
}
