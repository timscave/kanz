import { useEffect, useState } from "react";
import { useLocation, useMatch, useSearchParams } from "react-router";
import { TransactionForm } from "../../screens/transaction/TransactionForm";
import type { OverProps } from "./types";

/** The form of a new transaction, which starts with the account that is on the screen. */
export function AddTransaction({ onClose }: OverProps) {
  const [params] = useSearchParams();
  const account = useMatch("/accounts/:id")?.params.id ?? params.get("account");

  // What a person opens in the screen meanwhile takes the band.
  const { key } = useLocation();
  const [since] = useState(key);
  const isPassedBy = key !== since && params.has("open");
  useEffect(() => {
    if (isPassedBy) onClose();
  }, [isPassedBy, onClose]);

  return <TransactionForm account={account ? Number(account) : undefined} onClose={onClose} />;
}
