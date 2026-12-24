import { useState } from "react";
import { accounts, categories } from "../../mock/sample";
import { SearchDialog } from "../../parts/SearchDialog";

const starts = (name: string, text: string) =>
  text !== "" && name.toLowerCase().startsWith(text.toLowerCase());
/** The order of the mock. */
const FOUND = ["Car insurance", "Car tax", "Car loan payment"];

/** The dialog of the Search mock, over what the scene shows. */
export function SearchScene() {
  const [text, setText] = useState("ca");
  const [open, setOpen] = useState(true);
  if (!open) return null;
  const close = () => setOpen(false);
  const sections = [
    {
      title: "Categories",
      hits: categories
        .filter((one) => starts(one.name, text))
        .map(({ name, group, colour, available }) => ({
          id: name,
          name,
          words: group,
          colour,
          figure: available,
        }))
        .sort((a, b) => FOUND.indexOf(a.name) - FOUND.indexOf(b.name)),
    },
    {
      title: "Accounts",
      hits: accounts
        .filter((one) => starts(one.name, text))
        .map(({ id, name, balance }) => ({
          id: `account ${id}`,
          name,
          words: balance.milli < 0 ? "Loan" : "Account",
          figure: balance,
        })),
    },
    {
      title: "Payees",
      hits: starts("Café du coin", text)
        ? [{ id: "payee", name: "Café du coin", words: "2 transactions this month" }]
        : [],
    },
  ];
  return (
    <SearchDialog
      text={text}
      onText={setText}
      sections={sections}
      onOpen={close}
      onTransactions={close}
      onClose={close}
    />
  );
}
