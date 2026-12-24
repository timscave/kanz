import { Page, PageHeader } from "../../frame/Page";
import { EmptyState } from "../../parts/EmptyState";

export function Goals() {
  return (
    <Page>
      <PageHeader title="Goals" />
      <EmptyState sentence="This screen is not built yet." />
    </Page>
  );
}
