import { useParams } from "react-router";
import { useFrame } from "../../frame/FrameData";
import { Page, PageHeader } from "../../frame/Page";
import { EmptyState } from "../../parts/EmptyState";

/** An account, or a loan. */
export function Account() {
  const { id } = useParams();
  const account = useFrame().accounts.find((one) => String(one.id) === id);
  return (
    <Page>
      <PageHeader title={account?.name ?? "Account"} />
      <EmptyState
        sentence={account ? "This screen is not built yet." : "There is no such account."}
      />
    </Page>
  );
}
