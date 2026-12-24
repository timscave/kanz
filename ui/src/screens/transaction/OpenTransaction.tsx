import { useState } from "react";
import { Actions, Band, BandTitle, Facts, Hint } from "../../parts/Band";
import { Button } from "../../parts/Button";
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
  readonly onClose: () => void;
}

/** A transaction in the band, by its number, whatever the list shows. */
export function OpenTransaction({ id, line, onClose }: OpenTransactionProps) {
  const { data, problem } = useRead("find_transactions", { transaction: id });
  const one = data?.transactions.find((found) => found.id === id) ?? line;
  if (one?.deleted) return <DeletedTransaction one={one} deleted={one.deleted} onClose={onClose} />;
  if (one) return <TransactionForm one={one} onClose={onClose} />;
  if (!problem) return null;
  return (
    <Band label="Transaction" onClose={onClose}>
      <div>
        <BandTitle title="Transaction" />
      </div>
      <div>
        <Refusal problem={problem} />
      </div>
      <div />
    </Band>
  );
}

interface DeletedTransactionProps {
  readonly one: TransactionView;
  readonly deleted: string;
  readonly onClose: () => void;
}

function DeletedTransaction({ one, deleted, onClose }: DeletedTransactionProps) {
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
    <Band label={one.title} onClose={onClose}>
      <div>
        <BandTitle title={one.title} figure={one.amount.text} />
        <Hint>Deleted {on}</Hint>
      </div>
      <div>
        <Facts
          facts={[
            ["Date", day],
            ["Account", one.account.name],
            ...(category ? [["Category", category] as const] : []),
            ...(one.memo ? [["Memo", one.memo] as const] : []),
          ]}
        />
        {problem ? (
          <Refusal problem={problem} />
        ) : (
          <Hint>It can be restored for 30 days after it was deleted.</Hint>
        )}
      </div>
      <div>
        <Actions>
          <Button look="dark" onClick={restore}>
            Restore
          </Button>
        </Actions>
      </div>
    </Band>
  );
}
