import { useSearchParams } from "react-router";
import type { Show } from "../../store";

const SHOWS: readonly string[] = ["needs_category", "not_cleared", "deleted"];
const NARROWS = ["category", "group", "payee"] as const;
export type Narrow = (typeof NARROWS)[number];

export interface Place {
  readonly open?: number | "reconcile";
  readonly show: Show;
  readonly text: string;
  /** `2026-12`, `all`, or nothing for this month. */
  readonly month?: string;
  readonly account?: number;
  /** What another screen sent a person here to see. */
  readonly narrowed: { readonly [Name in Narrow]?: number };
}

type Field = "open" | "show" | "text" | "month" | "account" | Narrow;
type Changes = { readonly [Name in Field]?: string | number | undefined };

/** What the address of a list of transactions says. */
export function usePlace() {
  const [params, setParams] = useSearchParams();
  const number = (name: Field) => {
    const value = params.get(name);
    return value !== null && /^\d+$/.test(value) ? Number(value) : undefined;
  };
  const changed = (changes: Changes) => {
    const next = new URLSearchParams(params);
    for (const [name, value] of Object.entries(changes)) {
      if (value === undefined || value === "") next.delete(name);
      else next.set(name, String(value));
    }
    return next;
  };
  const narrowed = Object.fromEntries(
    NARROWS.map((name) => [name, number(name)] as const).filter(([, id]) => id !== undefined),
  );
  const show = params.get("show") ?? "";
  const isNarrowed = Object.keys(narrowed).length > 0;
  const place: Place = {
    open: params.get("open") === "reconcile" ? "reconcile" : number("open"),
    show: SHOWS.includes(show) ? (show as Show) : "all",
    text: params.get("text") ?? "",
    month: params.get("month") ?? (isNarrowed ? "all" : undefined),
    account: number("account"),
    narrowed,
  };
  return {
    place,
    /** Goes to the same list with these changed. `replace` leaves no step for Back. */
    go: (changes: Changes, replace = false) => setParams(changed(changes), { replace }),
    /** The query of that address, for a link. */
    query: (changes: Changes) => `?${changed(changes)}`,
  };
}
