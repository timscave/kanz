import { useCallback, useMemo } from "react";
import { spendingAt } from "../../frame/addresses";
import { Row, RowFigure, RowName } from "../../parts/Row";
import type { Amount, TransactionView } from "../../store";
import { useDay } from "../../store";

const COLUMNS = "var(--report-day) minmax(0, 1fr) var(--report-place) var(--report-entry)";

/** A transaction, or the part of a split one that is in the report. */
export interface Entry {
  readonly key: string;
  readonly transaction: TransactionView;
  readonly category: string;
  readonly amount: Amount;
}

/** The parts of the transactions that count in these categories. */
export function useEntries(
  transactions: readonly TransactionView[],
  categories: ReadonlySet<number>,
): readonly Entry[] {
  return useMemo(
    () =>
      transactions.flatMap((transaction) =>
        transaction.lines.flatMap(({ category, amount }, index) =>
          category && categories.has(category.id)
            ? [{ key: `${transaction.id} ${index}`, transaction, category: category.name, amount }]
            : [],
        ),
      ),
    [transactions, categories],
  );
}

/** A line of the report that leads to its transaction in Spending. */
export function EntryRow({
  entry,
  place,
}: {
  readonly entry: Entry;
  /** What stands before the amount. */
  readonly place: "category" | "account";
}) {
  const { transaction, category, amount } = entry;
  const day = useDay(transaction.date);
  return (
    <Row columns={COLUMNS} to={spendingAt({ open: transaction.id })}>
      <span className="report-words">{day?.short}</span>
      <RowName>
        <span className="report-name">{transaction.title}</span>
      </RowName>
      <span className="report-words">
        {place === "category" ? category : transaction.account.name}
      </span>
      <RowFigure>{amount.text}</RowFigure>
    </Row>
  );
}

export const keyOfEntry = (entry: Entry) => entry.key;
export const useAccountRow = () =>
  useCallback((entry: Entry) => <EntryRow entry={entry} place="account" />, []);
