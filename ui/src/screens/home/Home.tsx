import { Page, PageHeader } from "../../frame/Page";
import { EmptyState } from "../../parts/EmptyState";

export function Home() {
  return (
    <Page>
      <PageHeader title="Home" />
      <EmptyState sentence="This screen is not built yet." />
    </Page>
  );
}
