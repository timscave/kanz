import { type ReactNode, useRef } from "react";
import { Button } from "../../parts/Button";
import { classes } from "../../parts/classes";
import { Hint } from "../../parts/Details";
import { AmountField } from "../../parts/Fields";
import { GroupHeading } from "../../parts/GroupHeading";
import type { AccountView, LoanView, WhatIf } from "../../store";
import { useSettings, useWrite } from "../../store";
import type { Form } from "./address";

interface PlanProps {
  readonly account: AccountView;
  readonly view: LoanView;
  /** What is typed to see what it would change, and why it cannot be read. */
  readonly tried: string;
  readonly problem?: string;
  readonly onTry: (text: string) => void;
  readonly whatIf?: WhatIf | null;
  readonly onForm: (form: Form) => void;
}

/** The plan in figures. A line of it opens the form that changes it. */
export function Plan(props: PlanProps) {
  const { account, view } = props;
  const { loan } = view;
  if (account.closed || loan.owed.milli === 0) return <Ended account={account} view={view} />;
  if (loan.kind === "interest") return <WithInterest {...props} />;
  if (loan.kind === "flexible") return <Flexible {...props} />;
  return (
    <div>
      <GroupHeading name="Plan" />
      <Who {...props} name="Owed by" />
      <div className="loan-result">
        <Hint>Record what comes back as a payment. The money goes to Ready to assign.</Hint>
      </div>
    </div>
  );
}

function WithInterest(props: PlanProps) {
  const { view, onForm } = props;
  const { loan, plan, payment, payment_text, rate_text } = view;
  return (
    <div>
      <GroupHeading name="Payoff plan" />
      {loan.who && <Who {...props} name="Owed to" />}
      <Term name="Payment" words={plan ? payment_text : undefined} onOpen={() => onForm("terms")}>
        {plan ? `${payment.text} a month` : "Not set"}
      </Term>
      <Term name="Interest" words="Added on the 1st" onOpen={() => onForm("terms")}>
        {rate_text ? `${rate_text} a year` : "None"}
      </Term>
      {plan && (
        <Term name="Paid off" words={plan.never ?? plan.text} isWrong={Boolean(plan.never)}>
          {plan.paid_off_text ?? "Never"}
        </Term>
      )}
      <Try
        {...props}
        name={plan ? "Pay more each month" : "Pay a set amount"}
        words={plan ? "See what it would change" : "See when it would end"}
      />
    </div>
  );
}

function Flexible(props: PlanProps) {
  const { view, onForm } = props;
  const { category, payment_text } = view;
  const target = category?.target;
  const due = target?.due_text && `to finish by ${target.due_text}`;
  const isPaused = target?.state === "paused";
  return (
    <div>
      <GroupHeading name="Plan" />
      <Who {...props} name="Owed to" />
      <Term
        name="Target"
        words={[payment_text, due].filter(Boolean).join(", ")}
        onOpen={() => onForm(category ? "target" : "terms")}
      >
        {isPaused ? "Paused" : target ? `${target.monthly.text} a month` : "No date"}
      </Term>
      {category && target && !isPaused && (
        <Term name="This month" words={`${category.assigned.text} assigned`}>
          {target.more_needed.milli > 0 ? (
            <span className="loan-words need">{target.more_needed.text} more needed</span>
          ) : (
            <span className="loan-words">Nothing more needed</span>
          )}
        </Term>
      )}
      <Try {...props} name="Pay a set amount instead" words="See when it would end" />
    </div>
  );
}

function Who({ view, name, onForm }: PlanProps & { readonly name: string }) {
  return (
    <Term name={name} onOpen={() => onForm("terms")}>
      {view.loan.who || "Nobody named"}
    </Term>
  );
}

interface TermProps {
  readonly name: string;
  readonly words?: string | null;
  readonly isWrong?: boolean;
  readonly onOpen?: () => void;
  /** The figure at its end. */
  readonly children: ReactNode;
}

function Term({ name, words, isWrong, onOpen, children }: TermProps) {
  return (
    <div className={classes("loan-term", onOpen && "opens")}>
      {onOpen && (
        <button type="button" aria-label={`Change: ${name}`} title="Change" onClick={onOpen} />
      )}
      <span className="loan-term-name">{name}</span>
      <span className={classes("loan-words", isWrong && "need")} title={words ?? undefined}>
        {words}
      </span>
      <b>{children}</b>
    </div>
  );
}

/** Another payment is tried here, and can become the payment of a loan with interest. */
function Try(props: PlanProps & { readonly name: string; readonly words: string }) {
  const { view, tried, problem, onTry, whatIf, name, words } = props;
  const { currency } = useSettings();
  const run = useWrite();
  const field = useRef<HTMLDivElement>(null);
  const { id } = view.loan.account;

  const adopt = (payment: string) => {
    run("set_loan", { loan: id, payment });
    onTry("");
    field.current?.querySelector("input")?.focus();
  };
  return (
    <>
      <div
        ref={field}
        className={classes("loan-term", view.loan.kind === "flexible" && "wide", "field-term")}
      >
        <span className="loan-term-name">{name}</span>
        <span className="loan-words">{words}</span>
        <AmountField
          look="line"
          minWidth={120}
          label={name}
          value={tried}
          unit={currency}
          onChange={onTry}
        />
      </div>
      {(whatIf || problem) && (
        <div className="loan-result">
          <div role="status">
            {whatIf && <b>{whatIf.headline}</b>}
            <Hint>{whatIf?.text ?? problem}</Hint>
          </div>
          {whatIf && !whatIf.plan.never && view.loan.kind === "interest" && (
            <Button onClick={() => adopt(whatIf.plan.payment.text)}>Make it my payment</Button>
          )}
        </div>
      )}
    </>
  );
}

/** A loan with nothing left to pay is closed, and one that was closed can come back. */
function Ended({ account, view }: { readonly account: AccountView; readonly view: LoanView }) {
  const run = useWrite();
  const { closed, id } = account;
  const isLent = view.loan.kind === "lent";
  const change = (action: "close" | "reopen") =>
    run("manage_setup", { what: "account", action, target: id });
  return (
    <div>
      <GroupHeading name="Plan" />
      <div className="loan-result first">
        <div>
          <b>
            {closed ? "This loan is closed" : isLent ? "All of it came back" : "It is paid off"}
          </b>
          <Hint>
            {closed
              ? "It keeps its payments, and is left out of the sidebar and of Goals."
              : "Close it to take it out of the sidebar and of Goals. Its payments stay."}
          </Hint>
        </div>
        <Button onClick={() => change(closed ? "reopen" : "close")}>
          {closed ? "Reopen the loan" : "Close the loan"}
        </Button>
      </div>
    </div>
  );
}
