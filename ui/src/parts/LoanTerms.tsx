import { AmountField, Segmented, TextField } from "./Fields";
import "./LoanTerms.css";

export type LoanKind = "interest" | "flexible" | "lent";

/** The terms of a loan as they are typed. */
export interface LoanFields {
  readonly kind: LoanKind;
  /** In percent a year. */
  readonly rate: string;
  /** What is paid each month. Empty for no set payment. */
  readonly payment: string;
  /** The day of the month it is paid. */
  readonly day: string;
  /** Who it is owed to, or by. */
  readonly who: string;
}

export const NO_TERMS: LoanFields = { kind: "interest", rate: "", payment: "", day: "", who: "" };

/** The same as an operation takes them. A loan without interest has no rate and no set payment. */
export const termsOf = ({ kind, rate, payment, day, who }: LoanFields) =>
  kind === "interest"
    ? {
        kind,
        rate: rate.trim() || "0",
        payment: payment.trim() || "0",
        ...(day.trim() !== "" && { payment_day: Number(day) }),
        who,
      }
    : { kind, who };

const KINDS = [
  { id: "interest", name: "With interest" },
  { id: "flexible", name: "No interest" },
  { id: "lent", name: "Money I lent" },
] as const;

interface LoanTermsProps {
  readonly value: LoanFields;
  readonly onChange: (value: LoanFields) => void;
  readonly currency: string;
  /** Another kind cannot be chosen, for a loan that has begun. */
  readonly keepsKind?: boolean;
  /** The field to start at. */
  readonly startAt?: "payment" | "rate" | "who";
}

/** The fields of a loan's terms, for a new loan and for one there is. */
export function LoanTerms(props: LoanTermsProps) {
  const { value, onChange, currency, keepsKind = false, startAt } = props;
  const { kind, rate, payment, day, who } = value;
  const set = (one: Partial<LoanFields>) => onChange({ ...value, ...one });
  return (
    <div className="loan-terms">
      {!keepsKind && (
        <Segmented<LoanKind>
          label="Kind of loan"
          options={KINDS}
          value={kind}
          onChange={(next) => set({ kind: next })}
        />
      )}
      {kind === "interest" && (
        <>
          <AmountField
            label="Payment each month"
            value={payment}
            unit={currency}
            onChange={(next) => set({ payment: next })}
            autoFocus={startAt === "payment"}
          />
          <TextField
            label="Day of the month"
            value={day}
            placeholder="1 to 31"
            onChange={(next) => set({ day: next.replace(/\D/g, "") })}
          />
          <AmountField
            label="Interest"
            value={rate}
            unit="% a year"
            onChange={(next) => set({ rate: next })}
            autoFocus={startAt === "rate"}
          />
        </>
      )}
      <TextField
        label={kind === "lent" ? "Owed by" : "Owed to"}
        value={who}
        onChange={(next) => set({ who: next })}
        autoFocus={startAt === "who"}
      />
    </div>
  );
}
