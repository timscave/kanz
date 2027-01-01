import { useNavigate, useParams, useSearchParams } from "react-router";
import { budgetAt } from "../../frame/addresses";

export const SHOWS = ["all", "overspent", "underfunded", "available"] as const;
export type Show = (typeof SHOWS)[number];

/** What Budget shows, as its address has it: the month, the filter and the open category. */
export function useBudgetAddress() {
  const { month } = useParams();
  const [search] = useSearchParams();
  const navigate = useNavigate();
  const show = SHOWS.find((one) => one === search.get("show")) ?? "all";
  const open = Number(search.get("open")) || undefined;

  /** `replace` takes the place of the entry that Back goes to. */
  const go = (to: { month?: string; show?: Show; open?: number }, replace = false) => {
    const next = { month, show, open, ...to };
    const query = new URLSearchParams();
    if (next.show !== "all") query.set("show", next.show);
    if (next.open !== undefined) query.set("open", String(next.open));
    navigate({ pathname: budgetAt(next.month), search: query.toString() }, { replace });
  };
  return { month, show, open, go };
}
