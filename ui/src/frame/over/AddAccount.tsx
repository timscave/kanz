import { type FormEvent, useState } from "react";
import { useNavigate } from "react-router";
import { Actions, Band, BandTitle, Hint } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { AmountField, Checkbox, Segmented, TextField } from "../../parts/Fields";
import { LoanTerms, NO_TERMS, termsOf } from "../../parts/LoanTerms";
import { Says } from "../../parts/Says";
import { PaidFrom } from "../../screens/loan/PaidFrom";
import {
  type AccountKind,
  type ManageSetupInput,
  useAmount,
  usePreview,
  useSettings,
  useUnsaved,
  useWrite,
} from "../../store";
import { accountAt } from "../addresses";
import type { OverProps } from "./types";
import "./AddAccount.css";

const COLUMNS =
  "clamp(150px, 35.2cqi - 136px, 230px) minmax(0, 1fr) clamp(180px, 30.8cqi - 70px, 250px)";
const KINDS = [
  { id: "current", name: "Current" },
  { id: "savings", name: "Savings" },
  { id: "cash", name: "Cash" },
  { id: "loan", name: "Loan" },
] as const satisfies readonly { id: AccountKind; name: string }[];

/** A new account: its name, its kind and what is in it today. A loan has its terms too. */
export function AddAccount({ onClose }: OverProps) {
  const { currency } = useSettings();
  const run = useWrite();
  const navigate = useNavigate();
  const [name, setName] = useState("");
  const [kind, setKind] = useState<AccountKind>("current");
  const [balance, setBalance] = useState("");
  const [onBudget, setOnBudget] = useState(true);
  const [terms, setTerms] = useState(NO_TERMS);
  const [category, setCategory] = useState<number>();
  /** What is missing is told after the first try, and not while the fields are being filled. */
  const [tried, setTried] = useState(false);
  useUnsaved(name.trim() !== "" || balance.trim() !== "");
  const isLoan = kind === "loan";
  const isLent = isLoan && terms.kind === "lent";

  const input: ManageSetupInput = {
    action: "add",
    what: "account",
    name,
    kind,
    ...(balance.trim() && { balance }),
    ...(kind === "savings" && { on_budget: onBudget }),
    ...(isLoan && { loan: { ...termsOf(terms), ...(!isLent && category && { category }) } }),
  };
  const preview = usePreview("manage_setup", input);
  const typed = useAmount(balance);
  const wrongAmount = balance.trim() ? typed.problem : undefined;
  const problem = name.trim() || tried ? preview.problem : wrongAmount;

  const add = async (event: FormEvent) => {
    event.preventDefault();
    setTried(true);
    if (!preview.result) return;
    // The page shows it when the server has given it its number.
    const { result } = await run("manage_setup", input);
    if (!result) return;
    onClose();
    if (result.record) navigate(accountAt(result.record));
  };

  return (
    <Band label="Add account" columns={COLUMNS} onClose={onClose}>
      <div>
        <BandTitle title="Add account" />
        <Hint>
          {isLoan
            ? "A loan is beside the budget. Its payments come out of a category."
            : "What is in it today goes to Ready to assign."}
        </Hint>
      </div>
      <form id="add-account" className="add-account" onSubmit={add} noValidate>
        <Segmented label="Kind of account" options={KINDS} value={kind} onChange={setKind} />
        <div className="add-account-fields">
          <TextField label="Name" value={name} onChange={setName} autoFocus />
          <AmountField
            label={
              isLent ? "Still owed to you" : isLoan ? "Still owed today" : "What is in it today"
            }
            value={balance}
            unit={currency}
            onChange={setBalance}
          />
        </div>
        {kind === "savings" && (
          <Checkbox label="Its money is in the budget" checked={onBudget} onChange={setOnBudget} />
        )}
        {isLoan && <LoanTerms value={terms} onChange={setTerms} currency={currency} />}
        {isLoan && !isLent && <PaidFrom value={category} onChange={setCategory} />}
      </form>
      <div>
        <Actions>
          <Button look="dark" type="submit" form="add-account">
            Add the account
          </Button>
          <Button look="quiet" onClick={onClose}>
            Cancel
          </Button>
        </Actions>
        <Says text={preview.result?.effect.notes.join(" ")} problem={problem} />
      </div>
    </Band>
  );
}
