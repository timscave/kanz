import { EmptyState } from "../../parts/EmptyState";

/** In place of the whole app while there is no budget. Its issue fills it. */
export function FirstRun() {
  return (
    <main>
      <h1>Set up your budget</h1>
      <EmptyState sentence="This screen is not built yet." />
    </main>
  );
}
