import { useParams } from "react-router";
import { Page, PageHeader } from "../../frame/Page";
import { Button } from "../../parts/Button";
import { EmptyState } from "../../parts/EmptyState";
import type { AccountView } from "../../store";
import { Loan } from "../loan/Loan";
import { Transactions } from "../transaction/Transactions";
import { useAccounts } from "../transaction/useOptions";
import { usePlace } from "../transaction/usePlace";
import { Reconcile } from "./Reconcile";

/** An account, or a loan. */
export function Account() {
  const { id } = useParams();
  const account = useAccounts().find((one) => String(one.id) === id);
  if (!account) {
    return (
      <Page>
        <PageHeader title="Account" />
        <EmptyState sentence="There is no such account." />
      </Page>
    );
  }
  if (account.kind === "loan") return <Loan account={account} />;
  return <Books key={id} account={account} />;
}

function Books({ account }: { readonly account: AccountView }) {
  const { place, go } = usePlace();
  const isReconciling = place.open === "reconcile" && !account.closed;
  return (
    <Transactions
      title={account.name}
      account={account}
      figures={[
        { value: account.balance.text, words: "working balance" },
        { value: account.cleared.text, words: "cleared" },
        { value: account.not_cleared.text, words: "not cleared yet" },
        { words: account.closed ? "Closed" : account.reconciled_text },
        ...(account.on_budget ? [] : [{ words: "Beside the budget" }]),
      ]}
      action={
        !account.closed && <Button onClick={() => go({ open: "reconcile" })}>Reconcile</Button>
      }
      band={
        isReconciling && <Reconcile account={account} onClose={() => go({ open: undefined })} />
      }
    />
  );
}
