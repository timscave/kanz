import { useMatch, useSearchParams } from "react-router";
import { TransactionForm } from "../../screens/transaction/TransactionForm";
import type { OverProps } from "./types";

/** The modal of a new transaction, which starts with the account that is on the screen. */
export function AddTransaction({ onClose }: OverProps) {
  const [params] = useSearchParams();
  const account = useMatch("/accounts/:id")?.params.id ?? params.get("account");
  return <TransactionForm account={account ? Number(account) : undefined} onClose={onClose} />;
}
