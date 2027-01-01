import { useState } from "react";
import { useNavigate } from "react-router";
import { Button } from "../../parts/Button";
import { Hint } from "../../parts/Details";
import { AmountField, Checkbox, Segmented, TextField } from "../../parts/Fields";
import { LoanTerms, NO_TERMS, termsOf } from "../../parts/LoanTerms";
import { Modal } from "../../parts/Modal";
import { Says } from "../../parts/Says";
import { PaidFrom } from "../../screens/loan/PaidFrom";
import {
  type AccountKind,
  type ManageSetupInput,
  useAmount,
  useCommit,
  usePreview,
  useSettings,
  useUnsaved,
  useWrite,
} from "../../store";
import { accountAt } from "../addresses";
import type { OverProps } from "./types";
import "./AddAccount.css";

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
  const { commit, problem: refused } = useCommit(input, onClose);
  const problem = refused ?? (name.trim() || tried ? preview.problem : wrongAmount);

  const add = () => {
    setTried(true);
    if (!preview.result) return;
    commit((quiet) => {
      const sent = run("manage_setup", input, { quiet });
      // Its page can be opened when the server has given it its number. One that is queued has none.
      sent.then(({ result }) => result?.record && navigate(accountAt(result.record)));
      return sent;
    });
  };

  return (
    <Modal
      title="Add account"
      onClose={onClose}
      onSubmit={add}
      foot={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button look="main" type="submit">
            Add the account
          </Button>
        </>
      }
    >
      <Hint>
        {isLoan
          ? "A loan is beside the budget. Its payments come out of a category."
          : "What is in it today goes to Ready to assign."}
      </Hint>
      <Segmented label="Kind of account" options={KINDS} value={kind} onChange={setKind} />
      <div className="add-account-fields">
        <TextField label="Name" value={name} onChange={setName} autoFocus />
        <AmountField
          label={isLent ? "Still owed to you" : isLoan ? "Still owed today" : "What is in it today"}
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
      <Says text={preview.result?.effect.notes.join(" ")} problem={problem} />
    </Modal>
  );
}
