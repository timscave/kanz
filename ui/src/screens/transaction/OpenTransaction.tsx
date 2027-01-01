import { useState } from "react";
import { Button } from "../../parts/Button";
import { Facts, Hint } from "../../parts/Details";
import { Drawer } from "../../parts/Drawer";
import {
  type Problem,
  type Sent,
  type TransactionView,
  useDay,
  useRead,
  useWrite,
} from "../../store";
import { Refusal, TransactionForm } from "./TransactionForm";

interface OpenTransactionProps {
  readonly id: number;
  /** The same one from the list, when it is there: it is shown until the server gave its own. */
  readonly line?: TransactionView;
  /** The arrows opened it and go on in the list. */
  readonly beside: boolean;
  readonly onClose: () => void;
}

/** The drawer of a transaction, by its number, whatever the list shows. */
export function OpenTransaction({ id, line, beside, onClose }: OpenTransactionProps) {
  const { data, problem } = useRead("find_transactions", { transaction: id });
  const one = data?.transactions.find((found) => found.id === id) ?? line;
  if (one?.deleted) {
    return <DeletedTransaction one={one} deleted={one.deleted} beside={beside} onClose={onClose} />;
  }
  if (one) return <TransactionForm one={one} beside={beside} onClose={onClose} />;
  if (!problem) return null;
  return (
    <Drawer title="Transaction" beside={beside} onClose={onClose}>
      <Refusal problem={problem} />
    </Drawer>
  );
}

interface DeletedTransactionProps {
  readonly one: TransactionView;
  readonly deleted: string;
  readonly beside: boolean;
  readonly onClose: () => void;
}

function DeletedTransaction({ one, deleted, beside, onClose }: DeletedTransactionProps) {
  const run = useWrite();
  const [problem, setProblem] = useState<Problem>();
  const on = useDay(deleted)?.short;
  const day = useDay(one.date)?.full ?? "";
  const category = one.lines.map((line) => line.category?.name ?? "none yet").join(", ");
  const restore = async () => {
    const sent: Sent = run(
      "restore_transaction",
      { transaction: one.id },
      { quiet: () => sent.predicted === undefined },
    );
    const { problem: refused } = sent.predicted ? {} : await sent;
    if (refused) setProblem(refused);
    else onClose();
  };
  return (
    <Drawer
      title={one.title}
      words={`Deleted ${on}`}
      figure={one.amount.text}
      beside={beside}
      onClose={onClose}
      foot={
        <Button look="main" onClick={restore}>
          Restore
        </Button>
      }
    >
      <Facts
        facts={[
          ["Date", day],
          ["Account", one.account.name],
          ...(category ? [["Category", category] as const] : []),
        ]}
      />
      {problem ? (
        <Refusal problem={problem} />
      ) : (
        <Hint>It can be restored for 30 days after it was deleted.</Hint>
      )}
    </Drawer>
  );
}
