import type { IconName } from "../parts/Icon";
import type { KeyId } from "./keys";

/** The addresses of the screens, the one source for a link to them. */
const withQuery = (path: string, fields: Readonly<Record<string, string | number | undefined>>) => {
  const given = Object.entries(fields).filter(([, value]) => value !== undefined);
  const query = new URLSearchParams(given.map(([name, value]) => [name, String(value)]));
  return given.length > 0 ? `${path}?${query}` : path;
};

/** Home, with one of the things to do open: `cover-14`. */
export const homeAt = (open?: string) => withQuery("/", { open });

/** A month of Budget, with a category open in it. */
export const budgetAt = (month?: string, open?: number) =>
  withQuery(month ? `/budget/${month}` : "/budget", { open });

export interface SpendingPlace {
  /** The transaction that is open. */
  readonly open?: number;
  readonly show?: "needs_category" | "deleted";
  readonly category?: number;
  readonly group?: number;
  /**
   * `2026-12`, or `all`. Left out it is this month, or every month when a category or a group
   * is given.
   */
  readonly month?: string;
}
export const spendingAt = (place: SpendingPlace = {}) => {
  const { open, show, category, group, month } = place;
  return withQuery("/spending", { open, show, category, group, month });
};

/** Goals, with the one of a category open. */
export const goalsAt = (open?: number) => withQuery("/goals", { open });

export interface ReportsPlace {
  /** The second tab. Spending when left out. */
  readonly show?: "income";
  /** The level: a group's categories, or a category's transactions. */
  readonly group?: number;
  readonly category?: number;
  /** The chosen month. The last one when left out. */
  readonly month?: string;
  /** The last month of the period. This month when left out. */
  readonly last?: string;
}
export const reportsAt = (place: ReportsPlace = {}) => withQuery("/reports", { ...place });

/** History, with a change open in it. */
export const historyAt = (open?: number) => withQuery("/history", { open });

/** The conflicts, with one of them open. */
export const conflictsAt = (open?: number) => withQuery("/conflicts", { open });

/** An account, with a transaction or its reconciling open in it. */
export const accountAt = (id: number, open?: number | "reconcile") =>
  withQuery(`/accounts/${id}`, { open });
/** Settings, at the lines about the main server, or with a form of theirs open. */
export const mainServerAt = (open?: "connect" | "disconnect") =>
  open ? withQuery("/settings", { open }) : "/settings#main-server";
export const settingsAt = (section?: string) => (section ? `/settings/${section}` : "/settings");

interface Screen {
  readonly name: string;
  readonly at: string;
  readonly icon: IconName;
  readonly key: KeyId;
}

/** The six screens of the sidebar, in its order. */
export const SCREENS: readonly Screen[] = [
  { name: "Home", at: "/", icon: "home", key: "goHome" },
  { name: "Budget", at: "/budget", icon: "budget", key: "goBudget" },
  { name: "Spending", at: "/spending", icon: "receipt", key: "goSpending" },
  { name: "Goals", at: "/goals", icon: "target", key: "goGoals" },
  { name: "Reports", at: "/reports", icon: "chart", key: "goReports" },
  { name: "History", at: "/history", icon: "activity", key: "goHistory" },
];

/** Whether the screen at `at` is the one of this path, whatever is open in it. */
export const isAt = (path: string, at: string): boolean =>
  path === at || (at !== "/" && path.startsWith(`${at}/`));
