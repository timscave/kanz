import { Icon } from "./Icon";
import "./ClearedMark.css";

const NAMES = {
  no: "Not cleared yet",
  yes: "Cleared",
  reconciled: "Locked by a reconciliation",
} as const;

/** The mark of a transaction: a ring, a dot, or a lock once its account was reconciled. */
export function ClearedMark({ cleared }: { readonly cleared: keyof typeof NAMES }) {
  return (
    <span className="cleared" title={NAMES[cleared]}>
      {cleared === "reconciled" ? <Icon name="lock" size={12} /> : <i className={cleared} />}
      <span className="unseen">{NAMES[cleared]}</span>
    </span>
  );
}
