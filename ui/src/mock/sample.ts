import { Rules } from "../store/rules";
import { Store } from "../store/Store";
import { MockServer, type RecordedRead, type Sample } from "./MockServer";
import budget from "./recorded/budget.json";

const recorded = import.meta.glob<RecordedRead[]>("./recorded/*-reads.json", {
  eager: true,
  import: "default",
});

/** The sample budget behind the real store, with no server and no network. */
export async function sampleStore(
  module: WebAssembly.Module,
): Promise<{ readonly store: Store; readonly server: MockServer }> {
  const server = new MockServer(
    await Rules.start(module),
    budget as unknown as Sample,
    Object.values(recorded).flat(),
  );
  const store = new Store(await Rules.start(module), server, await server.snapshot());
  return { store, server };
}
