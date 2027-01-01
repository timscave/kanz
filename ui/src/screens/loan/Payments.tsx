import { type FormEvent, useState } from "react";
import { spendingAt } from "../../frame/addresses";
import { useKeys } from "../../frame/keys";
import { Button } from "../../parts/Button";
import { Actions, Hint, Lead } from "../../parts/Details";
import { EmptyState } from "../../parts/EmptyState";
import { AmountField } from "../../parts/Fields";
import { GroupHeading } from "../../parts/GroupHeading";
import { List } from "../../parts/List";
import { Row } from "../../parts/Row";
import { Says } from "../../parts/Says";
import { Select } from "../../parts/Select";
import { VirtualList } from "../../parts/VirtualList";
import {
  type LoanView,
  type TransactionView,
  useDay,
  useLines,
  useMonths,
  useOpened,
  usePreview,
  useRead,
  useSettings,
  useUnsaved,
  useWrite,
} from "../../store";

const SHOWN = 8;
const SHOWN_WITH_FORM = 4;
const COLUMNS = "auto minmax(0, 1fr) auto";

interface PaymentsProps {
  readonly view: LoanView;
  readonly closed: boolean;
  readonly paying: boolean;
  readonly onPay: (paying: boolean) => void;
  readonly all: boolean;
  readonly onAll: (all: boolean) => void;
}

/** What was paid, borrowed and added as interest, newest first, and the form of a new payment. */
export function Payments({ view, closed, paying, onPay, all, onAll }: PaymentsProps) {
  const { loan, history } = view;
  const { lines, more, waiting, problem } = useLines("find_transactions", {
    account: loan.account.id,
  });
  const [first] = useMonths(1, history[0]?.month);
  const [wasPaying, setWasPaying] = useState(false);
  const canPay = !closed && loan.owed.milli > 0;
  const isPaying = paying && canPay;
  const count = isPaying ? SHOWN_WITH_FORM : SHOWN;
  const close = () => {
    setWasPaying(true);
    onPay(false);
  };
  const what = loan.kind === "interest" ? "All payments and interest" : "All payments";

  return (
    <div>
      <GroupHeading
        name="Payments"
        action={
          canPay &&
          !isPaying && (
            <Button onClick={() => onPay(true)} autoFocus={wasPaying}>
              Record a payment
            </Button>
          )
        }
      />
      {isPaying && <PaymentForm view={view} usual={usualAccount(lines)} onClose={close} />}
      {problem && <Hint>{problem.message}</Hint>}
      {lines.length === 0 && !waiting && !problem && (
        <EmptyState sentence="There are no payments yet." />
      )}
      {all ? (
        <VirtualList label="Payments" items={lines} keyOf={keyOf} row={drawRow} onEnd={more} />
      ) : (
        <List label="Payments">
          {lines.slice(0, count).map((one) => (
            <PaymentRow key={one.id} one={one} />
          ))}
        </List>
      )}
      {(all || lines.length > count) && (
        <button type="button" className="loan-more" onClick={() => onAll(!all)}>
          {all ? "The latest ones only" : `${what}, since ${first?.text}`}
        </button>
      )}
    </div>
  );
}

const keyOf = (one: TransactionView) => one.id;
const drawRow = (one: TransactionView) => <PaymentRow one={one} />;
const usualAccount = (lines: readonly TransactionView[]) =>
  lines.find((one) => one.transfer)?.transfer?.id;

/** A payment is a transfer, and opens as the transaction of the account it went through. */
function PaymentRow({ one }: { readonly one: TransactionView }) {
  const day = useDay(one.date);
  return (
    <Row
      columns={COLUMNS}
      gap={10}
      to={one.other_side ? spendingAt({ open: one.other_side }) : undefined}
      label={one.other_side ? `${one.title}, ${day?.short}, ${one.amount.text}` : undefined}
    >
      <span className="payment-title">{one.title}</span>
      <span className="payment-day">{day?.short}</span>
      <b className="payment-amount">{one.amount.text}</b>
    </Row>
  );
}

interface PaymentFormProps {
  readonly view: LoanView;
  /** The account the last payment went through. */
  readonly usual: number | undefined;
  readonly onClose: () => void;
}

function PaymentForm({ view, usual, onClose }: PaymentFormProps) {
  const { loan, category, paid_this_month } = view;
  const { currency } = useSettings();
  const opened = useOpened();
  const run = useWrite();
  const isLent = loan.kind === "lent";
  const accounts =
    useRead("get_overview", {}).data?.accounts.filter((one) => one.on_budget && !one.closed) ?? [];
  const [expected] = useState(() => {
    if (paid_this_month || loan.monthly.milli === 0) return "";
    return (loan.monthly.milli < loan.owed.milli ? loan.monthly : loan.owed).text;
  });
  const [amount, setAmount] = useState(expected);
  const [chosen, setChosen] = useState<number>();
  useUnsaved(amount !== expected || chosen !== undefined);
  useKeys({ close: onClose });

  const usualOpen = accounts.find((one) => one.id === usual);
  const account =
    chosen ?? (usualOpen ?? accounts.find((one) => one.kind === "current") ?? accounts[0])?.id;
  const input =
    amount.trim() !== "" && account !== undefined
      ? { loan: loan.account.id, amount, account }
      : undefined;
  const preview = usePreview("record_loan_payment", input);
  const notes = preview.result?.effect.notes ?? [];

  const record = async (event: FormEvent) => {
    event.preventDefault();
    if (!input || !preview.result) return;
    const sent = run("record_loan_payment", input, { basedOn: opened });
    if (sent.predicted || (await sent).result) onClose();
  };
  if (accounts.length === 0) {
    return (
      <div className="loan-pay">
        <Hint>There is no account to pay from. Add one first.</Hint>
      </div>
    );
  }
  const taken = category ? `, taken from ${category.name}` : ". It will need a category";
  const isExtra = paid_this_month && loan.kind === "interest";
  return (
    <form className="loan-pay" aria-label="Record a payment" onSubmit={record}>
      <Actions>
        <AmountField
          look="line"
          minWidth={118}
          label="Amount"
          value={amount}
          unit={currency}
          onChange={setAmount}
          autoFocus
        />
        <Lead>{isLent ? "into" : "from"}</Lead>
        <Select
          look="line"
          minWidth={0}
          label="Account"
          options={accounts.map(({ id, name }) => ({ id, name }))}
          value={account ?? null}
          onChange={(id) => setChosen(Number(id))}
        />
      </Actions>
      <Hint>
        {isLent ? "The money goes to Ready to assign." : `A transfer${taken}.`}
        {isExtra && " This month’s payment is already recorded, so this one is extra."}
      </Hint>
      {notes.length > 1 ? (
        <Says problem={{ message: notes[0] ?? "" }} />
      ) : (
        <Says text={notes[0]} problem={preview.problem} />
      )}
      <Actions>
        <Button
          look="main"
          type="submit"
          disabled={!preview.result}
          why={amount.trim() === "" ? "Type an amount" : undefined}
        >
          Record
        </Button>
        <Button onClick={onClose}>Cancel</Button>
      </Actions>
    </form>
  );
}
