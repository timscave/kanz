import { useRouteError } from "react-router";
import { EmptyState } from "../parts/EmptyState";
import { Page, PageHeader } from "./Page";

/** In place of a screen that failed. The frame around it goes on working. */
export function ScreenError() {
  console.error(useRouteError());
  return (
    <Page>
      <PageHeader title="Something went wrong" />
      <EmptyState
        sentence="This screen could not be drawn. Your budget is not affected."
        action={{ name: "Load it again", onClick: () => location.reload() }}
      />
    </Page>
  );
}
