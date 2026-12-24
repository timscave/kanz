import { Page, PageHeader } from "../../frame/Page";
import { EmptyState } from "../../parts/EmptyState";

export function History() {
  return (
    <Page>
      <PageHeader title="History" />
      <EmptyState sentence="This screen is not built yet." />
    </Page>
  );
}
