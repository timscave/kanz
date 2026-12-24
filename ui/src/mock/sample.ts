import { Rules } from "../store/rules";
import { Store } from "../store/Store";
import { MockServer, type RecordedRead, type Sample } from "./MockServer";
import budget from "./recorded/budget.json";

const recorded = import.meta.glob<RecordedRead[]>("./recorded/*-reads.json", {
  eager: true,
  import: "default",
});

/** A budget behind the real store, with no server and no network: the sample, or the one given. */
export async function sampleStore(
  module: WebAssembly.Module,
  sample: Sample = budget as unknown as Sample,
): Promise<{ readonly store: Store; readonly server: MockServer }> {
  const server = new MockServer(await Rules.start(module), sample, Object.values(recorded).flat());
  const store = new Store(await Rules.start(module), server, await server.snapshot());
  return { store, server };
}
