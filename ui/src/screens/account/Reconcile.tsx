import { type FormEvent, useLayoutEffect, useState } from "react";
import { Actions, Band, BandTitle, Hint } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { AmountField } from "../../parts/Fields";
import { useMeant } from "../../parts/useMeant";
import {
  type AccountView,
  type Amount,
  type Problem,
  type Sent,
  useAmount,
  useDraft,
  useSettings,
  useWrite,
} from "../../store";
import { unsigned } from "../transaction/fields";
import { Refusal } from "../transaction/TransactionForm";

const COLUMNS = "clamp(224px, 33.3cqi, 340px) minmax(0, 1fr)";

/** Compares what is really in an account with its balance here. `onDone` when it is reconciled. */
export function useReconcile(account: AccountView, onDone: () => void) {
  const { typed, type, clear, restore } = useDraft<{ readonly balance: string }>(
    `reconcile ${account.id}`,
  );
  const balance = typed.balance ?? "";
  const run = useWrite();
  const [problem, setProblem] = useState<Problem>();
  const [sending, setSending] = useState(false);
  const real = useAmount(balance).amount;
  const difference = useAmount(real ? `${real.text}−${account.balance.text}` : "").amount;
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
  const { name, kind, balance } = check.account;
  if (check.differs) {
    return (
      <Hint>
        You have <b>{check.differs.real.text}</b>. The budget has <b>{balance.text}</b>.
      </Hint>
    );
  }
  return (
    <Hint>
      {`${kind === "cash" ? "Count" : "Look up"} what is really in ${name}. The budget has `}
      <b>{balance.text}</b>.
    </Hint>
  );
}

/**
 * What can be done when it differs. It comes where Check was, so a second click there is not for the
 * adjustment.
 */
function Differs({ check, by }: CheckProps & { readonly by: Amount }) {
  const { account, sending, send } = check;
  const { begins, guard } = useMeant();
  useLayoutEffect(begins, [begins]);
  return (
    <div {...guard}>
      <Hint>Find the missing or wrong transaction, or add an adjustment.</Hint>
      <Actions>
        <Button disabled={sending} onClick={() => send(true)}>
          Add an adjustment, {by.text}
        </Button>
        <Button onClick={check.checkAgain}>Check again</Button>
      </Actions>
      <Hint>
        {!account.on_budget
          ? `${account.name} is beside the budget, so an adjustment changes no category.`
          : by.milli < 0
            ? "An adjustment comes out of Ready to assign."
            : "An adjustment goes to Ready to assign."}
      </Hint>
    </div>
  );
}

interface ReconcileFormProps extends CheckProps {
  readonly autoFocus?: boolean;
  /** Where the form can be left, it has Cancel. */
  readonly onCancel?: () => void;
}

/** The field for the real balance, and what can be done when it differs. */
export function ReconcileForm({ check, autoFocus, onCancel }: ReconcileFormProps) {
  const { differs, problem, sending, send } = check;
  const { currency } = useSettings();
  if (differs) return <Differs check={check} by={differs.by} />;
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
      {problem && <Refusal problem={problem} />}
    </form>
  );
}

interface ReconcileProps {
  readonly account: AccountView;
  readonly onClose: () => void;
}

/** The band of an account that is reconciled. */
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
    </Band>
  );
}
