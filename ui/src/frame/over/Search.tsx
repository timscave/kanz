import { useMemo, useState } from "react";
import { useNavigate } from "react-router";
import { type Hit, type HitSection, SearchDialog } from "../../parts/SearchDialog";
import { useRead } from "../../store";
import { accountAt, budgetAt, spendingAt } from "../addresses";
import type { OverProps } from "./types";

/** Where a hit is, and where its transactions are. */
interface Found extends Hit {
  readonly at: string;
  readonly transactions: string;
}

/** Ctrl K, from any screen: a category or an account by a part of its name. */
export function Search({ onClose }: OverProps) {
  const [text, setText] = useState("");
  const navigate = useNavigate();
  const { data } = useRead("search", { text });

  const sections = useMemo((): readonly HitSection<Found>[] => {
    if (!data || text.trim() === "") return [];
    return [
      {
        title: "Categories",
        hits: data.categories.map(({ id, name, group, colour, available }) => ({
          id: `category ${id}`,
          name,
          words: group,
          colour,
          figure: available,
          at: budgetAt(undefined, id),
          transactions: spendingAt({ category: id }),
        })),
      },
      {
        title: "Accounts",
        hits: data.accounts.map((account) => ({
          id: `account ${account.id}`,
          name: account.name,
          words: account.kind === "loan" ? "Loan" : "Account",
          figure: account.balance,
          at: accountAt(account.id),
          transactions: accountAt(account.id),
        })),
      },
    ];
  }, [data, text]);

  const go = (to: string) => {
    onClose();
    navigate(to);
  };
  return (
    <SearchDialog
      text={text}
      onText={setText}
      sections={sections}
      onOpen={(hit) => go(hit.at)}
      onTransactions={(hit) => go(hit.transactions)}
      onClose={onClose}
    />
  );
}
