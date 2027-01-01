import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import { Button } from "../../parts/Button";
import { Actions, Hint } from "../../parts/Details";
import { Drawer } from "../../parts/Drawer";
import { AmountField, DateField, Segmented } from "../../parts/Fields";
import { Modal } from "../../parts/Modal";
import { Select } from "../../parts/Select";
import { SuggestField } from "../../parts/SuggestField";
import {
  type Problem,
  type Sent,
  type TransactionView,
  useAmount,
  useDay,
  useDraft,
  useOpened,
  usePreview,
  useSettings,
  useToday,
  useWrite,
} from "../../store";
import { addOf, editOf, type Fields, fieldsOf, type Kind, leavesBudget } from "./fields";
import { SplitLines, splitFrom, withLine } from "./SplitLines";
import { accountOptions, READY, useAccounts, useCategoryOptions, useTitles } from "./useOptions";
import "./transaction.css";

const KINDS = [
  { id: "spending", name: "Spending" },
  { id: "income", name: "Income" },
  { id: "transfer", name: "Transfer" },
] as const;
const NO_PLACE: Problem = { code: "invalid_input", message: "Choose the account it goes to." };

/** Where the form of one that is open starts. */
const AMOUNT = ".look-big input";
const PLACE = ".transaction-place input";

interface TransactionFormProps {
  /** The one to change. Without it the form adds one. */
  readonly one?: TransactionView;
  /** The account a new one starts with. */
  readonly account?: number;
  /** The arrows opened it and go on in the list, so the focus stays there. */
  readonly beside?: boolean;
  readonly onClose: () => void;
}

/**
 * The form of a transaction: a modal that adds one, or the drawer of the one that is open. What is typed
 * stays when it is closed, until it is saved or cancelled. Give it the `key` of the transaction.
 */
export function TransactionForm({ one, account, beside, onClose }: TransactionFormProps) {
  const { typed, type, clear, restore } = useDraft<Fields>(
    one ? `transaction ${one.id}` : "new transaction",
  );
  const lastUsed = useDraft<{ readonly account: number }>("account used last", {
    isMemory: true,
  });
  const accounts = useAccounts();
  const today = useToday();
  const run = useWrite();
  const opened = useOpened();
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
        title: "",
        category: null,
        parts: null,
        date: today,
        account: usual ?? null,
        to: null,
      };

  const kind = typed.kind ?? before.kind;
  const titles = useTitles(typed.title ?? before.title);
  /** A title brings its usual category, until another is chosen. */
  const brought = () => {
    if (kind === "transfer") return null;
    const of = typed.title ? titles.usual : undefined;
    return of?.id ?? (!one && kind === "income" ? READY : null);
  };
  const now: Fields = { ...before, category: before.category ?? brought(), ...typed };
  const { parts } = now;

  const from = accounts.find((of) => of.id === now.account);
  const to = accounts.find((of) => of.id === now.to);
  const isTransfer = now.kind === "transfer";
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
    const basedOn = one && opened;
    send((quiet) => run(write.name, write.input, { basedOn, quiet }));
  };
  const remove = () => {
    if (!one) return;
    const input = { transaction: one.id };
    send((quiet) => run("delete_transaction", input, { basedOn: opened, quiet }));
  };
  const cancel = () => {
    clear();
    onClose();
  };
  // The drawer has taken the focus by then, also when the arrows had opened it before.
  const startsAt = one?.needs_category ? PLACE : AMOUNT;
  // biome-ignore lint/correctness/useExhaustiveDependencies: only when it opens, not when it has changed
  useLayoutEffect(() => {
    const drawer = document.activeElement;
    if (!beside && drawer?.matches(".drawer")) {
      drawer.querySelector<HTMLElement>(startsAt)?.focus();
    }
  }, [beside]);

  const toggleSplit = () =>
    change(
      parts
        ? { parts: null, category: now.category ?? parts[0]?.category ?? null }
        : { parts: splitFrom(now.category) },
    );

  const hint = (): ReactNode => {
    if (isSplit) return null;
    if (from && !takesCategory && !isTransfer) {
      return `${from.name} is beside the budget, so it takes no category.`;
    }
    if (!one) {
      const sum = "The amount takes a sum too, like 120+35.50.";
      return isTransfer ? sum : `${sum} A title used before brings its category.`;
    }
    if (!category?.words || category.id === READY) return null;
    return (
      <>
        {category.name} has <b>{category.words}</b> available this month.
      </>
    );
  };

  const foot = (
    <>
      <Button onClick={cancel}>Cancel</Button>
      <Button look="main" type="submit" disabled={sending}>
        {one ? "Save" : "Add"}
      </Button>
    </>
  );
  const accountField = (name: "account" | "to", label: string, other?: number | null) => (
    <Select
      label={label}
      options={accountOptions(accounts, now[name]).filter(({ id }) => id !== other)}
      value={now[name]}
      disabled={isTransfer && one !== undefined}
      onChange={(id) => change({ [name]: Number(id) })}
    />
  );
  const explains = hint();
  const fields = (
    <>
      <Segmented<Kind>
        label="Kind"
        options={KINDS.map((option) => ({
          ...option,
          disabled: (one && (option.id === "transfer") !== (one.transfer != null)) || undefined,
        }))}
        value={now.kind}
        onChange={(chosen) => change({ kind: chosen })}
      />
      <Amount value={now.amount} autoFocus={!one} onChange={(amount) => change({ amount })} />
      <SuggestField
        label="Title"
        placeholder="Optional"
        options={titles.options}
        value={now.title}
        onChange={(title) => change({ title })}
      />
      {isTransfer && accountField("account", "From", now.to)}
      {isTransfer && accountField("to", "To", now.account)}
      {takesCategory && (
        <section className="transaction-place">
          {isSplit ? (
            <SplitLines
              parts={parts}
              options={categories}
              onChange={(changed) => change({ parts: changed })}
            />
          ) : (
            <Select
              label="Category"
              options={categories}
              value={now.category}
              onChange={(id) => change({ category: Number(id) })}
              onClear={() => change({ category: null })}
            />
          )}
          {isSplit && !problem && split.problem && <Told role="status" problem={split.problem} />}
          {!isTransfer && (
            <Actions>
              {isSplit && (
                <Button look="minor" icon="plus" onClick={() => change({ parts: withLine(parts) })}>
                  Add a line
                </Button>
              )}
              <Button look="minor" icon="split" onClick={toggleSplit}>
                {isSplit ? "Use one category" : "Split over categories"}
              </Button>
            </Actions>
          )}
        </section>
      )}
      <DateField
        label="Date"
        value={now.date}
        text={day ? (now.date === today ? `${day.text}, ${day.short}` : day.full) : ""}
        onChange={(date) => change({ date })}
      />
      {!isTransfer && accountField("account", "Account")}
      {problem ? <Refusal problem={problem} /> : explains && <Hint>{explains}</Hint>}
    </>
  );

  if (!one) {
    return (
      <Modal title="New transaction" onClose={onClose} onSubmit={save} foot={foot}>
        {fields}
      </Modal>
    );
  }
  return (
    <Drawer title={one.title} beside={beside} onClose={onClose} onSubmit={save} foot={foot}>
      {fields}
      <Actions apart>
        <Button look="danger" icon="trash" disabled={sending} onClick={remove}>
          Delete
        </Button>
      </Actions>
    </Drawer>
  );
}

interface AmountProps {
  readonly value: string;
  readonly autoFocus: boolean;
  readonly onChange: (value: string) => void;
}

/** The amount, and what it makes while a sum is typed. */
function Amount({ value, ...rest }: AmountProps) {
  const { currency } = useSettings();
  const { amount } = useAmount(value);
  const zero = useAmount("0").amount?.text;
  const isSum = /[\d.,\s][-+*/x×÷−]/i.test(value);
  const unit = isSum && amount ? `${amount.text} ${currency}` : currency;
  return (
    <AmountField look="big" label="Amount" value={value} placeholder={zero} unit={unit} {...rest} />
  );
}

function Told({ role, problem }: { readonly role: "status" | "alert"; readonly problem: Problem }) {
  const text: ReactNode = problem.next ? `${problem.message} ${problem.next}` : problem.message;
  const told = useRef<HTMLParagraphElement>(null);
  // A long form scrolls, and why it was refused is at its end.
  // biome-ignore lint/correctness/useExhaustiveDependencies: once for each refusal
  useLayoutEffect(() => {
    if (role === "alert") told.current?.scrollIntoView?.({ block: "nearest" });
  }, [role, problem]);
  return (
    <p ref={told} className="transaction-told" role={role}>
      {text}
    </p>
  );
}

/** Why the server did not take it, and what to do. */
export const Refusal = ({ problem }: { readonly problem: Problem }) => (
  <Told role="alert" problem={problem} />
);
