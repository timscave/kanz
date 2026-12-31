import { type ReactNode, useState } from "react";
import { Facts, Hint } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { type LoanFields, LoanTerms, termsOf } from "../../parts/LoanTerms";
import { Modal } from "../../parts/Modal";
import { MONTHS_AHEAD, MonthField } from "../../parts/MonthField";
import { Says } from "../../parts/Says";
import {
  type LoanView,
  type Preview,
  type Problem,
  useMonths,
  useOpened,
  usePreview,
  useSettings,
  useUnsaved,
  useWrite,
} from "../../store";
import { useCommit } from "../goals/useCommit";
import { PaidFrom } from "./PaidFrom";

interface FormProps {
  readonly view: LoanView;
  readonly onClose: () => void;
}

/** The terms of the loan: what is paid and when, the interest, who it is with and the category. */
export function TermsModal({ view, onClose }: FormProps) {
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

  const { commit, problem } = useCommit(input, onClose);
  const save = () => commit((quiet) => run("set_loan", input, { basedOn: opened, quiet }));
  return (
    <FormModal
      title="The terms"
      // Money that was lent has one field, and keeps its kind.
      width={loan.kind === "lent" ? 380 : 660}
      hint={
        loan.kind === "interest"
          ? "The plan is worked out again from what is still owed."
          : undefined
      }
      view={view}
      problem={problem}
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
        <PaidFrom value={category} onChange={setCategory} now={loan.category?.id} labelled />
      )}
    </FormModal>
  );
}

/** The month a loan without interest is to be paid off by. */
export function TargetModal({ view, onClose }: FormProps) {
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

  const { commit, problem } = useCommit(input, onClose);
  const save = () => {
    if (input) commit((quiet) => run("set_goal", input, { basedOn: opened, quiet }));
  };
  return (
    <FormModal
      title="The target"
      width={380}
      hint={target?.outlook ?? undefined}
      view={view}
      problem={problem}
      preview={preview}
      onSave={save}
      onClose={onClose}
    >
      <MonthField label="To finish by" months={months} value={by} onChange={setBy} autoFocus />
    </FormModal>
  );
}

interface FormModalProps extends FormProps {
  readonly title: string;
  readonly width: 380 | 660;
  readonly hint?: string;
  /** Why the server refused it, and else what it would do. */
  readonly problem?: Problem;
  readonly preview: Preview;
  readonly onSave: () => void;
  readonly children: ReactNode;
}

function FormModal(props: FormModalProps) {
  const { title, width, hint, view, preview, onSave, onClose, children } = props;
  const { account, owed } = view.loan;
  const problem = props.problem ?? preview.problem;
  return (
    <Modal
      title={`${title} of ${account.name}`}
      width={width}
      onClose={onClose}
      onSubmit={() => preview.result && onSave()}
      foot={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button
            look="main"
            type="submit"
            disabled={!preview.result}
            why={problem ? undefined : "Nothing is changed yet"}
          >
            Save changes
          </Button>
        </>
      }
    >
      <section>
        <Facts facts={[["Still owed", owed.text]]} />
        {hint && <Hint>{hint}</Hint>}
      </section>
      {children}
      <Says text={preview.result?.effect.notes.join(" ")} problem={problem} />
    </Modal>
  );
}
