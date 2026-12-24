import { Page, PageHeader } from "../../frame/Page";
import { EmptyState } from "../../parts/EmptyState";

export function Budget() {
  return (
    <Page>
      <PageHeader title="Budget" />
      <EmptyState sentence="This screen is not built yet." />
    </Page>
  );
}
