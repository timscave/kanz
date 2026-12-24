import { useRead } from "../../store";
import { Transactions } from "../transaction/Transactions";

/** Every transaction of the budget, newest first. */
export function Spending() {
  const all = useRead("get_overview", {}).data;
  return (
    <Transactions
      title="Spending"
      figures={
        all
          ? [
              { value: all.in_accounts.text, words: "in the budget accounts" },
              { value: all.cleared.text, words: "cleared" },
              { value: all.not_cleared.text, words: "not cleared yet" },
            ]
          : []
      }
    />
  );
}
