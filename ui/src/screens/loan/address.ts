import { useSearchParams } from "react-router";

export const FORMS = ["payment", "terms", "target"] as const;
export type Form = (typeof FORMS)[number];

interface Place {
  /** The form that is open: a payment, the terms or the month to finish by. */
  readonly open?: Form;
  /** Every payment is listed. */
  readonly all?: boolean;
}

/** What the screen of a loan shows, as its address has it. */
export function useLoanAddress(): Place & { readonly go: (to: Place) => void } {
  const [search, setSearch] = useSearchParams();
  const open = FORMS.find((one) => one === search.get("open"));
  const all = search.has("all");
  const go = (to: Place) => {
    const next = { open, all, ...to };
    const query = new URLSearchParams();
    if (next.open) query.set("open", next.open);
    if (next.all) query.set("all", "yes");
    setSearch(query);
  };
  return { open, all, go };
}
