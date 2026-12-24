import { useMemo } from "react";
import type { SelectOption } from "../../parts/Select";
import { type AccountView, type TransactionView, useRead } from "../../store";

/** Ready to assign, where a category is named. */
export const READY = 0;

/** The options that are there, and the chosen ones that are hidden from the others. */
const withMissing = (options: readonly SelectOption[], chosen: readonly SelectOption[]) => {
  const missing = chosen.filter(({ id }) => !options.some((option) => option.id === id));
  return missing.length > 0 ? [...options, ...missing] : options;
};

/**
 * The categories in the order of Budget, with what is available this month. `ready` offers Ready to
 * assign before them. Those of `one` are there even when they are hidden.
 */
export function useCategoryOptions(ready: boolean, one?: TransactionView): readonly SelectOption[] {
  const month = useRead("get_month", {}).data;
  const lines = one?.lines;
  return useMemo(() => {
    const options: SelectOption[] = (month?.groups ?? [])
      .filter((group) => !group.hidden)
      .flatMap(({ colour, categories }) =>
        categories
          .filter((category) => !category.hidden)
          .map(({ id, name, available }) => ({ id, name, colour, words: available.text })),
      );
    if (ready && month) {
      const words = month.ready_to_assign.amount.text;
      options.unshift({ id: READY, name: "Ready to assign", words });
    }
    const own = (lines ?? []).flatMap(({ category, colour }) =>
      category ? [{ ...category, colour: colour ?? undefined }] : [],
    );
    return withMissing(options, own);
  }, [month, ready, lines]);
}

/** The payees by name, each with its usual category. */
export function usePayees(one?: TransactionView) {
  const payees = useRead("get_setup", {}).data?.payees;
  const own = one?.payee;
  const options = useMemo(() => {
    const known = (payees ?? [])
      .filter((payee) => !payee.hidden)
      .map(({ id, name, usual_category: usual }) => ({
        id,
        name,
        words: usual ? `usually ${usual.name}` : undefined,
      }));
    return withMissing(known, own ? [own] : []);
  }, [payees, own]);
  const usualOf = (id: number | string | null) =>
    payees?.find((payee) => payee.id === id)?.usual_category;
  return { options, usualOf };
}

const NO_ACCOUNTS: readonly AccountView[] = [];
/** Every account, closed ones and those beside the budget too. */
export const useAccounts = (): readonly AccountView[] =>
  useRead("get_overview", {}).data?.accounts ?? NO_ACCOUNTS;

/** The accounts that are open, and the chosen one, with what they hold. */
export const accountOptions = (
  accounts: readonly AccountView[],
  chosen: number | null,
): readonly SelectOption[] =>
  accounts
    .filter(({ id, closed }) => !closed || id === chosen)
    .map(({ id, name, balance }) => ({ id, name, words: balance.text }));
