import { useState } from "react";
import { Page, PageHeader } from "../../frame/Page";
import { EmptyState } from "../../parts/EmptyState";
import type { HeaderFigure } from "../../parts/Header";
import { hue } from "../../parts/types";
import { type AccountView, type LoanView, useAmount, useRead } from "../../store";
import { useLoanAddress } from "./address";
import { Chart } from "./Chart";
import "./Loan.css";
import { Payments } from "./Payments";
import { Plan } from "./Plan";
import { TargetBand, TermsBand } from "./Terms";

/** The screen of an account that is a loan. */
export function Loan({ account }: { readonly account: AccountView }) {
  const { data, problem } = useRead("get_loan", { loan: account.id });
  if (problem) {
    return (
      <Page>
        <PageHeader title={account.name} />
        <EmptyState sentence={problem.message} />
      </Page>
    );
  }
  return <Opened key={account.id} account={account} view={data} />;
}

interface OpenedProps {
  readonly account: AccountView;
  readonly view: LoanView;
}

function Opened({ account, view }: OpenedProps) {
  const { loan, plan, history } = view;
  const { open, all, go } = useLoanAddress();
  const [tried, setTried] = useState("");
  const typed = useAmount(tried);
  const canTry = typed.amount !== undefined && typed.amount.milli > 0;
  const more = plan ? { extra: tried } : { payment: tried };
  const other = useRead("get_loan", { loan: account.id, ...(canTry && more) });
  const whatIf = canTry ? other.data?.what_if : undefined;
  const wrong = tried.trim() === "" ? undefined : (typed.problem ?? other.problem)?.message;
  const close = () => go({ open: undefined });

  const hasTarget = loan.kind === "flexible" && view.category;
  let band = null;
  if (open === "terms") band = <TermsBand key={open} view={view} onClose={close} />;
  else if (open === "target" && hasTarget) {
    band = <TargetBand key={open} view={view} onClose={close} />;
  }
  return (
    <Page band={band}>
      <PageHeader title={account.name} figures={figures(view)} />
      {loan.kind === "interest" ? (
        <Chart
          loan={loan}
          history={history}
          plan={loan.owed.milli > 0 ? plan : undefined}
          other={whatIf?.plan}
          otherWords={
            typed.amount && `with ${typed.amount.text} ${plan ? "more a month" : "a month"}`
          }
        />
      ) : (
        <PaidStrip view={view} />
      )}
      <div className="loan-two">
        <Plan
          account={account}
          view={view}
          tried={tried}
          problem={wrong}
          onTry={setTried}
          whatIf={whatIf}
          onForm={(form) => go({ open: form })}
        />
        <Payments
          view={view}
          closed={account.closed}
          paying={open === "payment"}
          onPay={(paying) => go({ open: paying ? "payment" : undefined })}
          all={all ?? false}
          onAll={(next) => go({ all: next })}
        />
      </div>
    </Page>
  );
}

function figures({ loan, rate_text }: LoanView): HeaderFigure[] {
  const { kind, owed, paid, original } = loan;
  const isLent = kind === "lent";
  const interest = rate_text ? { value: rate_text, words: "a year" } : { words: "no interest" };
  return [
    { value: owed.text, words: isLent ? "still owed to you" : "still owed" },
    { value: paid.text, words: `${isLent ? "paid back" : "paid"} of ${original.text}` },
    ...(isLent ? [] : [interest]),
  ];
}

/** What is paid of a loan without interest, and what is not. */
function PaidStrip({ view }: { readonly view: LoanView }) {
  const { kind, colour, paid, owed, original } = view.loan;
  const isLent = kind === "lent";
  const share = original.milli > 0 ? Math.min(100, (paid.milli / original.milli) * 100) : 0;
  return (
    <div className="loan-paid" style={hue(colour ?? "var(--slate)")}>
      <div className="loan-strip" aria-hidden="true">
        <i style={{ width: `${share}%` }} />
      </div>
      <div className="loan-key">
        <span>
          <b>{isLent ? "Paid back" : "Paid"}</b> {paid.text}
        </span>
        <span>
          <b>{isLent ? "Still owed to you" : "Still owed"}</b> {owed.text}
        </span>
      </div>
    </div>
  );
}
