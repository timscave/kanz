import { Rules } from "../store/rules";
import { Store } from "../store/Store";
import { MockServer, type RecordedRead, type Sample } from "./MockServer";
import budget from "./recorded/budget.json";

const recorded = import.meta.glob<RecordedRead[]>("./recorded/*-reads.json", {
  eager: true,
  import: "default",
});

const SAMPLE = budget as unknown as Sample;

/** A budget behind the real store, with no server and no network: the sample, or the one given. */
export async function sampleStore(
  module: WebAssembly.Module,
  sample: Sample = SAMPLE,
): Promise<{ readonly store: Store; readonly server: MockServer }> {
  const reads = Object.values(recorded).flat();
  const server = new MockServer(await Rules.start(module), sample, reads, SAMPLE);
  const store = new Store(await Rules.start(module), server, await server.snapshot());
  return { store, server };
}
