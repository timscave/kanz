import { type FormEvent, useState } from "react";
import { accountAt } from "../../frame/addresses";
import { Actions, Band, BandTitle, Hint, Lines } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { AmountField } from "../../parts/Fields";
import {
  type AccountView,
  type Problem,
  type Sent,
  type TransactionView,
  useAmount,
  useDay,
  useDraft,
  useRead,
  useSettings,
  useWrite,
} from "../../store";
import { countOf, unsigned } from "../transaction/fields";
import { Refusal } from "../transaction/TransactionForm";

const COLUMNS = "clamp(224px, 21.1vw, 270px) minmax(0, 1fr) clamp(190px, 18.44vw, 236px)";
/** As many as the band has room for. The list above has them all under Not cleared. */
const SHOWN = 4;

interface ReconcileProps {
  readonly account: AccountView;
  readonly onClose: () => void;
}

/** Compares what is really in the account with what is cleared. */
export function Reconcile({ account, onClose }: ReconcileProps) {
  const { typed, type, clear, restore } = useDraft<{ readonly balance: string }>(
    `reconcile ${account.id}`,
  );
  const balance = typed.balance ?? "";
  const { currency } = useSettings();
  const run = useWrite();
  const [problem, setProblem] = useState<Problem>();
  const [sending, setSending] = useState(false);
  const { cleared, name } = account;
  const real = useAmount(balance).amount;
  const difference = useAmount(real ? `${real.text}−${cleared.text}` : "").amount;
  const differs = problem?.code === "differs" && real && difference && difference.milli !== 0;

  const send = async (adjust: boolean) => {
    if (sending) return;
    const input = { account: account.id, balance, ...(adjust && { adjust }) };
    const sent: Sent = run("reconcile", input, { quiet: () => sent.predicted === undefined });
    if (sent.predicted) {
      clear();
      onClose();
      if ((await sent).problem) restore();
      return;
    }
    setSending(true);
    const { problem: refused } = await sent;
    setSending(false);
    setProblem(refused);
    if (refused) return;
    clear();
    onClose();
  };
  const check = (event: FormEvent) => {
    event.preventDefault();
    send(false);
  };

  return (
    <Band label={`Reconcile ${name}`} columns={COLUMNS} onClose={onClose}>
      <div role={differs ? "alert" : undefined}>
        <BandTitle
          title={differs ? `It differs by ${unsigned(difference.text)}` : `Reconcile ${name}`}
        />
        <Hint>
          {differs ? (
            <>
              You have <b>{real.text}</b>. The app has <b>{cleared.text}</b> cleared.
            </>
          ) : (
            <>
              {`${account.kind === "cash" ? "Count" : "Look up"} what is really in ${name}. The app has `}
              <b>{cleared.text}</b> cleared.
            </>
          )}
        </Hint>
      </div>
      {differs ? (
        <div>
          <Hint>Find the missing or wrong transaction, or add an adjustment.</Hint>
          <Actions>
            <Button disabled={sending} onClick={() => send(true)}>
              Add an adjustment, {difference.text}
            </Button>
            <Button onClick={() => setProblem(undefined)}>Check again</Button>
          </Actions>
          <Hint>
            {!account.on_budget
              ? `${name} is beside the budget, so an adjustment changes no category.`
              : difference.milli < 0
                ? "An adjustment comes out of Ready to assign."
                : "An adjustment goes to Ready to assign."}
          </Hint>
        </div>
      ) : (
        <form onSubmit={check}>
          <Hint>Real balance</Hint>
          <Actions>
            <AmountField
              look="line"
              label="Real balance"
              value={balance}
              unit={currency}
              autoFocus
              onChange={(text) => {
                setProblem(undefined);
                type({ balance: text });
              }}
            />
            <Button look="dark" type="submit" disabled={sending}>
              Check
            </Button>
            <Button
              look="quiet"
              onClick={() => {
                clear();
                onClose();
              }}
            >
              Cancel
            </Button>
          </Actions>
          {problem ? (
            <Refusal problem={problem} />
          ) : (
            <Hint>When it matches, the cleared transactions are locked.</Hint>
          )}
        </form>
      )}
      <NotCleared account={account.id} />
    </Band>
  );
}

function NotCleared({ account }: { readonly account: number }) {
  const { data } = useRead("find_transactions", { account, show: "not_cleared", limit: SHOWN });
  if (!data) return <div />;
  if (data.count === 0) return <Hint>Everything is cleared.</Hint>;
  return (
    <Lines
      title="Not cleared yet"
      words={countOf(data.count, "transaction")}
      lines={data.transactions.slice(0, SHOWN).map((one) => ({
        id: one.id,
        name: one.title,
        words: <Day of={one} />,
        figure: one.amount.text,
        to: accountAt(account, one.id),
      }))}
    />
  );
}

const Day = ({ of }: { readonly of: TransactionView }) => useDay(of.date)?.short;
