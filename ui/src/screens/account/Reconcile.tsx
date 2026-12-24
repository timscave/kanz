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

/** Compares what is really in an account with what is cleared. `onDone` when it is reconciled. */
export function useReconcile(account: AccountView, onDone: () => void) {
  const { typed, type, clear, restore } = useDraft<{ readonly balance: string }>(
    `reconcile ${account.id}`,
  );
  const balance = typed.balance ?? "";
  const run = useWrite();
  const [problem, setProblem] = useState<Problem>();
  const [sending, setSending] = useState(false);
  const real = useAmount(balance).amount;
  const difference = useAmount(real ? `${real.text}−${account.cleared.text}` : "").amount;
  const isOff = problem?.code === "differs" && difference && difference.milli !== 0;

  const send = async (adjust: boolean) => {
    if (sending) return;
    const input = { account: account.id, balance, ...(adjust && { adjust }) };
    const sent: Sent = run("reconcile", input, { quiet: () => sent.predicted === undefined });
    if (sent.predicted) {
      clear();
      onDone();
      if ((await sent).problem) restore();
      return;
    }
    setSending(true);
    const { problem: refused } = await sent;
    setSending(false);
    setProblem(refused);
    if (refused) return;
    clear();
    onDone();
  };

  return {
    account,
    balance,
    problem,
    sending,
    send,
    clear,
    /** What the bank says and by how much the app is off, once that was checked. */
    differs: isOff && real ? { real, by: difference } : undefined,
    checkAgain: () => setProblem(undefined),
    type: (text: string) => {
      setProblem(undefined);
      type({ balance: text });
    },
  };
}

interface CheckProps {
  readonly check: ReturnType<typeof useReconcile>;
}

/** What to compare: the bank or the wallet with the figure of the app. */
export function ReconcileWords({ check }: CheckProps) {
  const { name, kind, cleared } = check.account;
  if (check.differs) {
    return (
      <Hint>
        You have <b>{check.differs.real.text}</b>. The app has <b>{cleared.text}</b> cleared.
      </Hint>
    );
  }
  return (
    <Hint>
      {`${kind === "cash" ? "Count" : "Look up"} what is really in ${name}. The app has `}
      <b>{cleared.text}</b> cleared.
    </Hint>
  );
}

interface ReconcileFormProps extends CheckProps {
  readonly autoFocus?: boolean;
  /** Where the form can be left, it has Cancel. */
  readonly onCancel?: () => void;
}

/** The field for the real balance, and what can be done when it differs. */
export function ReconcileForm({ check, autoFocus, onCancel }: ReconcileFormProps) {
  const { account, differs, problem, sending, send } = check;
  const { currency } = useSettings();
  if (differs) {
    return (
      <div>
        <Hint>Find the missing or wrong transaction, or add an adjustment.</Hint>
        <Actions>
          <Button disabled={sending} onClick={() => send(true)}>
            Add an adjustment, {differs.by.text}
          </Button>
          <Button onClick={check.checkAgain}>Check again</Button>
        </Actions>
        <Hint>
          {!account.on_budget
            ? `${account.name} is beside the budget, so an adjustment changes no category.`
            : differs.by.milli < 0
              ? "An adjustment comes out of Ready to assign."
              : "An adjustment goes to Ready to assign."}
        </Hint>
      </div>
    );
  }
  const submit = (event: FormEvent) => {
    event.preventDefault();
    send(false);
  };
  return (
    <form onSubmit={submit}>
      <Hint>Real balance</Hint>
      <Actions>
        <AmountField
          look="line"
          label="Real balance"
          value={check.balance}
          unit={currency}
          autoFocus={autoFocus}
          onChange={check.type}
        />
        <Button look="dark" type="submit" disabled={sending}>
          Check
        </Button>
        {onCancel && (
          <Button look="quiet" onClick={onCancel}>
            Cancel
          </Button>
        )}
      </Actions>
      {problem ? (
        <Refusal problem={problem} />
      ) : (
        <Hint>When it matches, the cleared transactions are locked.</Hint>
      )}
    </form>
  );
}

interface ReconcileProps {
  readonly account: AccountView;
  readonly onClose: () => void;
}

/** The band of an account that is reconciled, with what is not cleared yet. */
export function Reconcile({ account, onClose }: ReconcileProps) {
  const check = useReconcile(account, onClose);
  const { differs, clear } = check;
  const title = `Reconcile ${account.name}`;
  const cancel = () => {
    clear();
    onClose();
  };
  return (
    <Band label={title} columns={COLUMNS} onClose={onClose}>
      <div role={differs ? "alert" : undefined}>
        <BandTitle title={differs ? `It differs by ${unsigned(differs.by.text)}` : title} />
        <ReconcileWords check={check} />
      </div>
      <ReconcileForm check={check} autoFocus onCancel={cancel} />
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
