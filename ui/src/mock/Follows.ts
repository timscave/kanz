import type { Conflict, Keep, Settled, Syncs, WriteResult } from "../api/generated";
import type { Input, Operation, Reply } from "../store/server";
import { conflictsOf, NO_SUCH_CONFLICT, WRITES } from "./conflicts";
import { choiceOf, NOT_A_FILE, REFUSALS, SYNCS } from "./syncing";

const KEPT = "/home/sample/.local/share/kanz/backups/replaced-2026-12-15.db";
const KEPT_QUEUE = KEPT.replace(/db$/, "queue.db");

/** In place of `kanz-sync`: how the sample follows a main server, and what is asked about it. */
export class Follows {
  #view: Syncs["get_sync"]["result"] = SYNCS.alone;
  readonly #changed: () => void;
  readonly #write: (name: Operation, input: Input) => Reply;
  #conflicts: readonly Conflict[] = [];
  /** Those whose change was left out, which can still be kept. */
  readonly #left = new Map<number, Conflict>();
  /** How long Keep mine takes, in milliseconds. On a copy the main server is asked. */
  takes = 0;
  /** Whether the budget is on this machine and can be read. */
  isHere = true;

  constructor(changed: () => void, write: (name: Operation, input: Input) => Reply) {
    this.#changed = changed;
    this.#write = write;
  }

  get view() {
    return this.#view;
  }

  get conflicts() {
    return this.#conflicts;
  }

  /** With as many conflicts as it says. */
  is(view: Syncs["get_sync"]["result"]) {
    if (view.conflicts !== this.#conflicts.length) this.#conflicts = conflictsOf(view.conflicts);
    this.#view = view;
    this.#changed();
  }

  /** The list as an assistant, the command line or the log leaves it. */
  lists(conflicts: readonly Conflict[]) {
    this.#conflicts = conflicts;
    this.is({ ...this.#view, conflicts: conflicts.length });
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
      case "list_conflicts":
        return { result: { version: 0, conflicts: this.#conflicts } };
      case "settle_conflict":
        return this.#settle(Number(input.conflict), input.keep as Keep);
    }
  }

  #settle(number: number, keep: Keep): Reply {
    const isIt = ({ conflict }: Conflict) => conflict === number;
    const one = this.#conflicts.find(isIt) ?? this.#left.get(number);
    if (!one) return { problem: NO_SUCH_CONFLICT };
    const { message, next, choices, with: later } = one;
    if (!choices.includes(keep)) return { problem: { code: "refused", message, next } };
    const changes: number[] = [];
    let did = "";
    if (keep === "mine") {
      for (const [name, input] of WRITES[number] ?? []) {
        const { result, problem } = this.#write(name, input);
        if (problem) return { problem };
        const done = result as WriteResult;
        did ||= done.did;
        if (done.change) changes.push(done.change);
      }
      did ||= "The budget has this already. Nothing was changed.";
      this.#left.delete(number);
    } else {
      const left = later.length + 1;
      did = `Kept theirs. ${left} ${left === 1 ? "change was" : "changes were"} left out.`;
      this.#left.set(number, one);
    }
    this.lists(this.#conflicts.filter((other) => !isIt(other)));
    const settled: Settled = {
      did,
      changes,
      queued: keep === "mine" && this.#view.state === "offline",
      conflicts: this.#conflicts.length,
    };
    return { result: settled };
  }

  /** The name of the file says what comes of it. `other.kanz` is of another budget, and `changed.kanz`
   * of the same one without a change that was made here. */
  #connect(file: string, replaces: boolean): Reply {
    const name = /([^/]+)\.kanz$/.exec(file)?.[1];
    if (!name) return { problem: NOT_A_FILE };
    if (name in REFUSALS) return { problem: REFUSALS[name as keyof typeof REFUSALS] };
    const isOther = name === "other";
    const isApart = isOther || name === "changed";
    const { queued, conflicts } = this.#view;
    const hasQueue = isOther && queued + conflicts > 0;
    // What is lost cannot be kept, and is no reason to ask. What waits for it is one.
    if (isOther && !replaces && (this.isHere || hasQueue)) {
      return { problem: choiceOf(this.#view, this.isHere) };
    }
    // What waited for another budget goes with that one. What only this machine has of the same one is a
    // conflict.
    const own = isApart && !isOther ? 1 : 0;
    this.is({ ...SYNCS.connected, conflicts: isOther ? 0 : conflicts + own });
    const more = own > 0 ? " 1 change that only this computer had is under Conflicts." : "";
    const did = `Connected to the main server. This computer has a copy of its budget.${more}`;
    const kept = isApart && this.isHere ? KEPT : null;
    this.isHere = true;
    const kept_queue = hasQueue ? KEPT_QUEUE : null;
    return { result: { did, kept, kept_queue, only_here: own, sync: this.#view } };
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
    return { result: { did, kept: null, kept_queue: null, only_here: 0, sync: this.#view } };
  }
}
