import { useParams } from "react-router";
import { useFrame } from "../../frame/FrameData";
import { Page, PageHeader } from "../../frame/Page";
import { EmptyState } from "../../parts/EmptyState";
import { useRead } from "../../store";
import { Loan } from "../loan/Loan";

/** An account, or a loan. */
export function Account() {
  const { id } = useParams();
  const account = useFrame().accounts.find((one) => String(one.id) === id);
  // From the overview, which has the closed ones too.
  const loan = useRead("get_overview", {}).data?.accounts.find(
    (one) => one.loan && String(one.id) === id,
  );
  if (loan) return <Loan account={loan} />;
  return (
    <Page>
      <PageHeader title={account?.name ?? "Account"} />
      <EmptyState
        sentence={account ? "This screen is not built yet." : "There is no such account."}
      />
    </Page>
  );
}
