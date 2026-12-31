import { useSearchParams } from "react-router";

export type Show = "all" | "needed";
export const NEW = "new";

interface Place {
  readonly show: Show;
  /** The category of the open goal, or a new one. */
  readonly open?: number | typeof NEW;
  /** The open goal is being changed. */
  readonly change?: boolean;
}

/** `follow` takes the place of the address before, for a drawer that follows the arrows. */
type Go = (to: Partial<Place>, how?: "follow") => void;

/** What Goals shows, as its address has it. */
export function useGoalsAddress(): Place & { readonly go: Go } {
  const [search, setSearch] = useSearchParams();
  const asked = search.get("open");
  const place: Place = {
    show: search.get("show") === "needed" ? "needed" : "all",
    open: asked === NEW ? NEW : Number(asked) || undefined,
    change: search.has("change"),
  };
  const go: Go = (to, how) => {
    const { show, open, change } = { ...place, change: false, ...to };
    const next = new URLSearchParams();
    if (show !== "all") next.set("show", show);
    if (open !== undefined) next.set("open", String(open));
    if (change) next.set("change", "yes");
    setSearch(next, { replace: how === "follow" });
  };
  return { ...place, go };
}
