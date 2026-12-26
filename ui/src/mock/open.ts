import rules from "../../wasm/kanz-mock.wasm?url";
import { compile } from "../store/rules";
import { NO_BUDGET } from "./empty";
import { sampleStore } from "./sample";
import { SYNCS, type SyncName } from "./syncing";

/**
 * The sample budget, or at `/?new` one that was not started. `/?sync=revoked&queued=3&conflicts=2` has
 * it follow a main server, in a state of `syncing.ts`. With `&missing` the file of its budget is lost.
 */
export const openMock = async () => {
  const asked = new URLSearchParams(window.location.search);
  const isNew = asked.has("new");
  const sample = isNew ? { start: NO_BUDGET, transactions: [], changes: [] } : undefined;
  const { store, server } = await sampleStore(await compile(rules), sample);
  const view = SYNCS[(asked.get("sync") ?? "alone") as SyncName] ?? SYNCS.alone;
  server.follows.isHere = !asked.has("missing");
  server.follows.is({
    ...view,
    queued: Number(asked.get("queued") ?? view.queued),
    conflicts: Number(asked.get("conflicts") ?? 0),
  });
  return store;
};
