import { type FormEvent, type ReactNode, useState } from "react";
import { Actions, Band, BandTitle, Facts, Hint } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { type LoanFields, LoanTerms, termsOf } from "../../parts/LoanTerms";
import { MONTHS_AHEAD, MonthField } from "../../parts/MonthField";
import { Says } from "../../parts/Says";
import {
  type LoanView,
  type Preview,
  useMonths,
  useOpened,
  usePreview,
  useSettings,
  useUnsaved,
  useWrite,
} from "../../store";
import { PaidFrom } from "./PaidFrom";

const COLUMNS =
  "clamp(150px, 35.2cqi - 136px, 230px) minmax(0, 1fr) clamp(180px, 30.8cqi - 70px, 250px)";

interface FormProps {
  readonly view: LoanView;
  readonly onClose: () => void;
}

/** The terms of the loan: what is paid and when, the interest, who it is with and the category. */
export function TermsBand({ view, onClose }: FormProps) {
  const { loan, payment, payment_day, rate_text } = view;
  const { currency } = useSettings();
  const opened = useOpened();
  const run = useWrite();
  const [before] = useState<LoanFields>({
    kind: loan.kind,
    rate: rate_text?.replace("%", "") ?? "",
    payment: payment.milli > 0 ? payment.text : "",
    day: payment_day ? String(payment_day) : "",
    who: loan.who,
  });
  const [fields, setFields] = useState(before);
  const [category, setCategory] = useState(loan.category?.id);
  const isSame = fields === before && category === loan.category?.id;
  const input = { loan: loan.account.id, ...termsOf(fields), category };
  const preview = usePreview("set_loan", isSame ? undefined : input);
  useUnsaved(!isSame);

  const save = async () => {
    const sent = run("set_loan", input, { basedOn: opened });
    if (sent.predicted || (await sent).result) onClose();
  };
  return (
    <FormBand
      title="The terms"
      hint={
        loan.kind === "interest"
          ? "The plan is worked out again from what is still owed."
          : undefined
      }
      view={view}
      preview={preview}
      onSave={save}
      onClose={onClose}
    >
      <LoanTerms
        value={fields}
        onChange={setFields}
        currency={currency}
        keepsKind={loan.kind === "lent"}
        startAt={fields.kind === "interest" ? "payment" : "who"}
      />
      {fields.kind !== "lent" && (
        <PaidFrom value={category} onChange={setCategory} now={loan.category?.id} />
      )}
    </FormBand>
  );
}

/** The month a loan without interest is to be paid off by. */
export function TargetBand({ view, onClose }: FormProps) {
  const { loan, category } = view;
  const target = category?.target;
  const months = useMonths(MONTHS_AHEAD);
  const opened = useOpened();
  const run = useWrite();
  const [by, setBy] = useState(target?.due ?? undefined);
  const input =
    category && by && by !== target?.due
      ? { category: category.id, kind: "pay_off" as const, loan: loan.account.id, by }
      : undefined;
  const preview = usePreview("set_goal", input);
  useUnsaved(input !== undefined);

  const save = async () => {
    if (!input) return;
    const sent = run("set_goal", input, { basedOn: opened });
    if (sent.predicted || (await sent).result) onClose();
  };
  return (
    <FormBand
      title="The target"
      hint={target?.outlook ?? undefined}
      view={view}
      preview={preview}
      onSave={save}
      onClose={onClose}
    >
      <Actions>
        <span className="loan-words">To finish by</span>
        <MonthField label="To finish by" months={months} value={by} onChange={setBy} autoFocus />
      </Actions>
    </FormBand>
  );
}

interface FormBandProps extends FormProps {
  readonly title: string;
  readonly hint?: string;
  readonly preview: Preview;
  readonly onSave: () => void;
  readonly children: ReactNode;
}

function FormBand(props: FormBandProps) {
  const { title, hint, view, preview, onSave, onClose, children } = props;
  const { account, owed } = view.loan;
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (preview.result) onSave();
  };
  return (
    <Band label={`${title} of ${account.name}`} columns={COLUMNS} onClose={onClose}>
      <div className="loan-about">
        <BandTitle title={title} />
        <Facts facts={[["Still owed", owed.text]]} />
        {hint && <Hint>{hint}</Hint>}
      </div>
      <form id="loan-form" onSubmit={submit}>
        {children}
      </form>
      <div>
        <Actions>
          <Button
            look="main"
            type="submit"
            form="loan-form"
            disabled={!preview.result}
            why={preview.problem ? undefined : "Nothing is changed yet"}
          >
            Save changes
          </Button>
          <Button onClick={onClose}>Cancel</Button>
        </Actions>
        <Says text={preview.result?.effect.notes.join(" ")} problem={preview.problem} />
      </div>
    </Band>
  );
}
