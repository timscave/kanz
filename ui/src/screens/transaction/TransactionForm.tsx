import { type ReactNode, useState } from "react";
import { useKeys } from "../../frame/keys";
import { Actions, Band, BandTitle, Hint } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { AmountField, DateField, Segmented, TextField } from "../../parts/Fields";
import { Select } from "../../parts/Select";
import {
  type Problem,
  type Sent,
  type TransactionView,
  useAmount,
  useDay,
  useDraft,
  usePreview,
  useSeen,
  useSettings,
  useToday,
  useWrite,
} from "../../store";
import { addOf, editOf, type Fields, fieldsOf, type Kind, leavesBudget } from "./fields";
import { SplitLines, splitFrom } from "./SplitLines";
import { accountOptions, READY, useAccounts, useCategoryOptions, usePayees } from "./useOptions";
import "./transaction.css";

const KINDS = [
  { id: "spending", name: "Spending" },
  { id: "income", name: "Income" },
  { id: "transfer", name: "Transfer" },
] as const;
const CLEARED = [
  { id: "no", name: "Not yet" },
  { id: "yes", name: "Yes" },
];
const NO_PLACE: Problem = { code: "invalid_input", message: "Choose the account it goes to." };

const isTyping = () => document.activeElement?.closest(".band") != null;

interface TransactionFormProps {
  /** The one to change. Without it the form adds one. */
  readonly one?: TransactionView;
  /** The account a new one starts with. */
  readonly account?: number;
  readonly onClose: () => void;
}

/**
 * The band that adds a transaction or changes one. What is typed stays when it is closed, until it is
 * saved or cancelled. Give it the `key` of the transaction.
 */
export function TransactionForm({ one, account, onClose }: TransactionFormProps) {
  const { typed, type, clear, restore } = useDraft<Fields>(
    one ? `transaction ${one.id}` : "new transaction",
  );
  const lastUsed = useDraft<{ readonly account: number }>("account used last");
  const accounts = useAccounts();
  const payees = usePayees(one);
  const today = useToday();
  const run = useWrite();
  const see = useSeen();
  const [seen, setSeen] = useState(see);
  const [sending, setSending] = useState(false);
  const [problem, setProblem] = useState<Problem>();

  const isUsable = (id: number | undefined) =>
    accounts.some((of) => of.id === id && !of.closed && of.kind !== "loan");
  const first = accounts.find((of) => of.on_budget && !of.closed)?.id;
  const usual = [account, lastUsed.typed.account, first].find(isUsable);
  const before: Fields = one
    ? fieldsOf(one)
    : {
        kind: "spending",
        amount: "",
        payee: null,
        category: null,
        parts: null,
        date: today,
        account: usual ?? null,
        to: null,
        memo: "",
        cleared: false,
        unlock: false,
      };

  const kind = typed.kind ?? before.kind;
  /** A payee brings its usual category, until another is chosen. */
  const brought = () => {
    if (kind === "transfer") return null;
    const of = typed.payee === undefined ? undefined : payees.usualOf(typed.payee);
    return of?.id ?? (!one && kind === "income" ? READY : null);
  };
  const now: Fields = { ...before, category: before.category ?? brought(), ...typed };
  const { parts } = now;

  const from = accounts.find((of) => of.id === now.account);
  const to = accounts.find((of) => of.id === now.to);
  const isTransfer = now.kind === "transfer";
  const locked = one?.cleared === "reconciled" && !now.unlock;
  const takesCategory = isTransfer
    ? one
      ? one.lines.length > 0
      : leavesBudget(from, to)
    : from?.on_budget === true;
  const offersReady = now.kind === "income" || now.category === READY;
  const categories = useCategoryOptions(offersReady, one);
  const category = categories.find((of) => of.id === now.category);
  const day = useDay(now.date);

  const write = one ? editOf(one, before, now, takesCategory) : addOf(now, from, to);
  const isSplit = takesCategory && !isTransfer && parts !== null;
  const isStarted = isSplit && parts.some((part) => part.amount.trim() !== "");
  const split = usePreview(
    write?.name ?? "edit_transaction",
    isStarted && write ? write.input : undefined,
  );

  const change = (fields: Partial<Fields>) => {
    setProblem(undefined);
    type(fields);
  };

  const send = async (start: (quiet: () => boolean) => Sent) => {
    if (sending) return;
    setProblem(undefined);
    // Once the form is closed, the notice tells a refusal.
    const sent: Sent = start(() => sent.predicted === undefined);
    if (sent.predicted) {
      clear();
      onClose();
      if ((await sent).problem) restore();
      return;
    }
    setSending(true);
    const { problem: refused } = await sent;
    setSending(false);
    if (refused) {
      setProblem(refused);
      if (refused.code === "stale") setSeen(see());
      return;
    }
    clear();
    onClose();
  };
  const save = () => {
    if (!write) {
      clear();
      onClose();
      return;
    }
    if (isTransfer && now.to === null) {
      setProblem(NO_PLACE);
      return;
    }
    if (!one && now.account !== null) lastUsed.type({ account: now.account });
    const basedOn = one && seen;
    send((quiet) => run(write.name, write.input, { basedOn, quiet }));
  };
  const remove = () => {
    if (!one) return;
    const input = { transaction: one.id, ...(now.unlock && { unlock: true }) };
    send((quiet) => run("delete_transaction", input, { basedOn: seen, quiet }));
  };
  const cancel = () => {
    clear();
    onClose();
  };
  useKeys({ open: () => (isTyping() ? save() : false) });

  const toggleSplit = () =>
    change(
      parts
        ? { parts: null, category: now.category ?? parts[0]?.category ?? null }
        : { parts: splitFrom(now.category) },
    );

  const hint = (): ReactNode => {
    if (locked) {
      return `It was checked when ${one.account.name} was reconciled. Its amount, date, account and cleared mark are locked.`;
    }
    if (one && now.unlock) {
      return `${one.account.name} may then differ from the balance it was reconciled at.`;
    }
    if (isSplit) return null;
    if (from && !takesCategory && !isTransfer) {
      return `${from.name} is beside the budget, so it takes no category.`;
    }
    if (!one) {
      const sum = "The amount takes a sum too, like 120+35.50.";
      return isTransfer ? sum : `${sum} A known payee brings its usual category.`;
    }
    if (!category?.words || category.id === READY) return null;
    return (
      <>
        {category.name} has <b>{category.words}</b> available this month.
      </>
    );
  };

  const title = one?.title ?? "New transaction";
  const canUnlock = locked || (one !== undefined && problem?.code === "locked");
  return (
    <Band label={title} columns="var(--transaction-band)" onClose={onClose}>
      <div>
        <BandTitle title={title} />
        <Segmented<Kind>
          label="Kind"
          options={KINDS.map((option) => ({
            ...option,
            disabled:
              locked || (one && (option.id === "transfer") !== (one.transfer != null)) || undefined,
          }))}
          value={now.kind}
          onChange={(chosen) => change({ kind: chosen })}
        />
        <Amount
          value={now.amount}
          disabled={locked}
          autoFocus={!locked && !one?.needs_category}
          onChange={(amount) => change({ amount })}
        />
      </div>
      <div>
        <div className="transaction-form">
          {isTransfer ? (
            <>
              <Select
                label="From"
                options={accountOptions(accounts, now.account).filter(({ id }) => id !== now.to)}
                value={now.account}
                disabled={one !== undefined}
                onChange={(id) => change({ account: Number(id) })}
              />
              <Select
                label="To"
                options={accountOptions(accounts, now.to).filter(({ id }) => id !== now.account)}
                value={now.to}
                disabled={one !== undefined}
                onChange={(id) => change({ to: Number(id) })}
              />
            </>
          ) : (
            <Select
              label="Payee"
              placeholder="Type a name"
              options={payees.options}
              value={typeof now.payee === "number" ? now.payee : null}
              newName={typeof now.payee === "string" ? now.payee : undefined}
              onChange={(id) => change({ payee: Number(id) })}
              onNew={(name) => change({ payee: name })}
              onClear={() => change({ payee: null })}
              newWords={(name) => `Add “${name}” as a new payee`}
            />
          )}
          {takesCategory && !isSplit && (
            <Select
              label="Category"
              options={categories}
              value={now.category}
              autoFocus={one?.needs_category}
              onChange={(id) => change({ category: Number(id) })}
              onClear={() => change({ category: null })}
            />
          )}
          <DateField
            label="Date"
            value={now.date}
            text={day ? (now.date === today ? `${day.text}, ${day.short}` : day.full) : ""}
            disabled={locked}
            onChange={(date) => change({ date })}
          />
          {!isTransfer && (
            <Select
              label="Account"
              options={accountOptions(accounts, now.account)}
              value={now.account}
              disabled={locked}
              onChange={(id) => change({ account: Number(id) })}
            />
          )}
          <TextField
            label="Memo"
            placeholder="Optional"
            value={now.memo}
            onChange={(memo) => change({ memo })}
          />
          <Select
            label="Cleared"
            options={CLEARED}
            value={now.cleared ? "yes" : "no"}
            disabled={locked}
            onChange={(id) => change({ cleared: id === "yes" })}
          />
        </div>
        {isSplit && (
          <SplitLines
            parts={parts}
            options={categories}
            onChange={(changed) => change({ parts: changed })}
          />
        )}
        {problem ? (
          <Refusal problem={problem} />
        ) : isSplit && split.problem ? (
          <Told role="status" problem={split.problem} />
        ) : (
          <Hint>{hint()}</Hint>
        )}
      </div>
      <div>
        <Actions>
          <Button look="dark" disabled={sending} onClick={save}>
            {one ? "Save" : "Add"}
          </Button>
          <Button look="quiet" onClick={cancel}>
            Cancel
          </Button>
        </Actions>
        {takesCategory && !isTransfer && (
          <Actions>
            <Button look="quiet" onClick={toggleSplit}>
              {isSplit ? "Use one category" : "Split over categories"}
            </Button>
          </Actions>
        )}
        {canUnlock && (
          <Actions>
            <Button look="quiet" icon="lock" onClick={() => change({ unlock: true })}>
              Unlock
            </Button>
          </Actions>
        )}
        {one && !canUnlock && (
          <Actions>
            <Button look="red" disabled={sending} onClick={remove}>
              Delete
            </Button>
          </Actions>
        )}
      </div>
    </Band>
  );
}

interface AmountProps {
  readonly value: string;
  readonly disabled: boolean;
  readonly autoFocus: boolean;
  readonly onChange: (value: string) => void;
}

/** The amount, and what it makes while a sum is typed. */
function Amount({ value, ...rest }: AmountProps) {
  const { currency } = useSettings();
  const { amount } = useAmount(value);
  const isSum = /[\d.,\s][-+*/x×÷−]/i.test(value);
  const unit = isSum && amount ? `${amount.text} ${currency}` : currency;
  return <AmountField look="big" label="Amount" value={value} unit={unit} {...rest} />;
}

function Told({ role, problem }: { readonly role: "status" | "alert"; readonly problem: Problem }) {
  const text: ReactNode = problem.next ? `${problem.message} ${problem.next}` : problem.message;
  return (
    <p className="transaction-told" role={role}>
      {text}
    </p>
  );
}

/** Why the server did not take it, and what to do. */
export const Refusal = ({ problem }: { readonly problem: Problem }) => (
  <Told role="alert" problem={problem} />
);
