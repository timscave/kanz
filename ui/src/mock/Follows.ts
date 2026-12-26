import type { Syncs } from "../api/generated";
import type { Input, Reply } from "../store/server";
import { choiceOf, NO_SUCH_CONFLICT, NOT_A_FILE, ownChangesOf, REFUSALS, SYNCS } from "./syncing";

const KEPT = "/home/sample/.local/share/kanz/backups/replaced-2026-12-15.db";
const KEPT_QUEUE = KEPT.replace(/db$/, "queue.db");

/** In place of `kanz-sync`: how the sample follows a main server, and what is asked about it. */
export class Follows {
  #view: Syncs["get_sync"]["result"] = SYNCS.alone;
  readonly #changed: () => void;
  /** Whether the budget is on this machine and can be read. */
  isHere = true;

  constructor(changed: () => void) {
    this.#changed = changed;
  }

  get view() {
    return this.#view;
  }

  is(view: Syncs["get_sync"]["result"]) {
    this.#view = view;
    this.#changed();
  }

  answer(name: keyof Syncs, input: Input): Reply {
    switch (name) {
      case "get_sync":
      case "sync_now":
        return { result: this.#view };
      case "connect_main":
        return this.#connect(String(input.file), input.replace === true);
      case "disconnect_main":
        return this.#disconnect(input.even_if_queued === true);
      // They come into the sample with their screen: https://github.com/timscave/kanz/issues/124.
      case "list_conflicts":
        return { result: { version: 0, conflicts: [] } };
      case "settle_conflict":
        return { problem: NO_SUCH_CONFLICT };
    }
  }

  /** The name of the file says what comes of it. `other.kanz` is of another budget, and `changed.kanz`
   * of the same one without what was changed here. */
  #connect(file: string, replaces: boolean): Reply {
    const name = /([^/]+)\.kanz$/.exec(file)?.[1];
    if (!name) return { problem: NOT_A_FILE };
    if (name in REFUSALS) return { problem: REFUSALS[name as keyof typeof REFUSALS] };
    const isOther = name === "other" || name === "changed";
    const { queued, conflicts } = this.#view;
    const hasQueue = name === "other" && queued + conflicts > 0;
    // What is lost cannot be kept, and is no reason to ask. What waits for it is one.
    if (isOther && !replaces && (this.isHere || hasQueue)) {
      const asks = name === "other" ? choiceOf(this.#view, this.isHere) : ownChangesOf(this.#view);
      return { problem: asks };
    }
    // What waited for another budget goes with that one.
    const stays = name === "changed" ? queued + conflicts : 0;
    this.is({ ...SYNCS.connected, conflicts: stays });
    const did = "Connected to the main server. This computer has a copy of its budget.";
    const kept = isOther && this.isHere ? KEPT : null;
    this.isHere = true;
    return { result: { did, kept, kept_queue: hasQueue ? KEPT_QUEUE : null, sync: this.#view } };
  }

  #disconnect(evenIfQueued: boolean): Reply {
    if (!this.isHere) {
      return {
        problem: {
          code: "no_budget",
          message: "The budget is not on this computer yet, so it cannot go on by itself.",
          next: "Disconnect once the budget is here.",
        },
      };
    }
    const { queued } = this.#view;
    if (queued > 0 && !evenIfQueued) {
      return {
        problem: {
          code: "needs_choice",
          message: `${queued} ${queued === 1 ? "change is" : "changes are"} still queued.`,
          next:
            queued === 1
              ? "To make it in the budget here and send it no more, disconnect with `even_if_queued`. If it does not fit, it is set aside."
              : "To make them in the budget here and send them no more, disconnect with `even_if_queued`. One that does not fit is set aside.",
        },
      };
    }
    this.is(SYNCS.alone);
    const did = "Disconnected from the main server. This computer goes on by itself.";
    return { result: { did, kept: null, kept_queue: null, sync: this.#view } };
  }
}
