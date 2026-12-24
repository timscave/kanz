import type { IconName } from "../parts/Icon";
import type { KeyId } from "./keys";

/** The addresses of the screens, the one source for a link to them. */
export const budgetAt = (month?: string) => (month ? `/budget/${month}` : "/budget");
export const accountAt = (id: number) => `/accounts/${id}`;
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
