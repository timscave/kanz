import { type FormEvent, type ReactNode, useLayoutEffect, useRef, useState } from "react";
import { Button } from "../../parts/Button";
import { Actions, Hint } from "../../parts/Details";
import { AmountField } from "../../parts/Fields";
import { Modal } from "../../parts/Modal";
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
import "./account.css";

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

/** Around what comes where Check was, so that a second click there is not for the adjustment. */
function AfterCheck({ children }: { readonly children: ReactNode }) {
  const { begins, guard } = useMeant();
  useLayoutEffect(begins, [begins]);
  return (
    <div className="after-check" {...guard}>
      {children}
    </div>
  );
}

const TO_DO = "Find the missing or wrong transaction, or add an adjustment.";

/** Where an adjustment goes. */
const adjusts = (account: AccountView, by: Amount): string =>
  !account.on_budget
    ? `${account.name} is beside the budget, so an adjustment changes no category.`
    : by.milli < 0
      ? "An adjustment comes out of Ready to assign."
      : "An adjustment goes to Ready to assign.";

/** The field for the real balance, and what can be done when it differs. In the page, as on Home. */
export function ReconcileForm({ check }: CheckProps) {
  const { account, differs, problem, sending, send } = check;
  const { currency } = useSettings();
  if (differs) {
    return (
      <AfterCheck>
        <Hint>{TO_DO}</Hint>
        <Actions>
          <Button figure={differs.by.text} disabled={sending} onClick={() => send(true)}>
            Add an adjustment
          </Button>
          <Button onClick={check.checkAgain}>Check again</Button>
        </Actions>
        <Hint>{adjusts(account, differs.by)}</Hint>
      </AfterCheck>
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
          onChange={check.type}
        />
        <Button look="main" type="submit" disabled={sending}>
          Check
        </Button>
      </Actions>
      {problem && <Refusal problem={problem} />}
    </form>
  );
}

interface ReconcileProps {
  readonly account: AccountView;
  readonly onClose: () => void;
}

/** The modal that compares an account with the bank, and says what can be done when it differs. */
export function Reconcile({ account, onClose }: ReconcileProps) {
  const check = useReconcile(account, onClose);
  const { differs, problem, sending, send, clear } = check;
  const { currency } = useSettings();
  const title = `Reconcile ${account.name}`;
  const leave = () => {
    clear();
    onClose();
  };
  const cancel = <Button onClick={leave}>Cancel</Button>;

  // The field that had the focus is gone. The modal has it then, so Enter adds no adjustment.
  const said = useRef<HTMLElement>(null);
  const isOff = differs !== undefined;
  useLayoutEffect(() => {
    if (isOff) said.current?.closest("dialog")?.focus();
  }, [isOff]);

  if (differs) {
    const by = `It differs by ${unsigned(differs.by.text)}`;
    return (
      <Modal
        title={by}
        label={title}
        onClose={onClose}
        foot={
          <AfterCheck>
            {cancel}
            <Button onClick={check.checkAgain}>Check again</Button>
            <Button
              look="main"
              figure={differs.by.text}
              disabled={sending}
              onClick={() => send(true)}
            >
              Add an adjustment
            </Button>
          </AfterCheck>
        }
      >
        <section ref={said}>
          <div role="alert">
            <span className="unseen">{by}. </span>
            <ReconcileWords check={check} />
          </div>
          <Hint>{TO_DO}</Hint>
          <Hint>{adjusts(account, differs.by)}</Hint>
        </section>
      </Modal>
    );
  }
  return (
    <Modal
      title={title}
      onClose={onClose}
      onSubmit={() => send(false)}
      foot={
        <>
          {cancel}
          <Button look="main" type="submit" disabled={sending}>
            Check
          </Button>
        </>
      }
    >
      <ReconcileWords check={check} />
      <AmountField
        label="Real balance"
        value={check.balance}
        unit={currency}
        onChange={check.type}
        autoFocus
      />
      {problem && <Refusal problem={problem} />}
    </Modal>
  );
}
