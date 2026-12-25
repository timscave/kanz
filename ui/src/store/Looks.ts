import type { Problem } from "../api/generated";
import type { Reply } from "./server";
import { waitBefore } from "./server";

/** What a read of the file has shown so far. */
export interface Look {
  readonly data: unknown;
  readonly problem: Problem | undefined;
  /** Another answer is on its way. */
  readonly waiting: boolean;
}

export const NOTHING_YET: Look = { data: undefined, problem: undefined, waiting: true };

interface Entry {
  look: Look;
  /** The state of the budget it was asked at. */
  stamp: string | undefined;
  asking: boolean;
  /** How often it was asked for anew, whatever the budget is. */
  turn: number;
  tries: number;
  readers: number;
  ask: () => Promise<Reply>;
}

/** How many answers nobody shows are kept, for a screen that is opened again. */
const KEPT = 40;

/**
 * The answers that need the file, so they come from the server. Each question has a place of its
 * own: an answer that comes late cannot stand for another question. While a new answer is on its way
 * the old one stays.
 */
export class Looks {
  readonly #entries = new Map<string, Entry>();
  readonly #changed: () => void;
  #stamp = "";
  /** How often the whole budget was loaded: it may be of another file each time. */
  #load = 0;

  constructor(changed: () => void) {
    this.#changed = changed;
  }

  get(key: string): Look {
    return this.#entries.get(key)?.look ?? NOTHING_YET;
  }

  /**
   * Keeps a question answered while somebody shows it. A `fresh` one is asked each time it is shown:
   * its answer changes when the budget does not.
   */
  open(key: string, ask: () => Promise<Reply>, fresh = false): () => void {
    const entry: Entry = this.#entries.get(key) ?? {
      look: NOTHING_YET,
      stamp: undefined,
      asking: false,
      turn: 0,
      tries: 0,
      readers: 0,
      ask,
    };
    // The last one opened is the last one dropped.
    this.#entries.delete(key);
    this.#entries.set(key, entry);
    entry.ask = ask;
    entry.readers += 1;
    if (fresh) this.#anew(entry);
    this.#refresh(entry);
    this.#drop();
    return () => {
      entry.readers -= 1;
    };
  }

  /**
   * The budget is another one: everything that is shown is asked again. After another `load` too,
   * when nothing else tells the two apart: two files can have the same version.
   */
  moved(state: string, load: number) {
    const stamp = `${load} ${state}`;
    if (stamp === this.#stamp) return;
    this.#stamp = stamp;
    this.#load = load;
    for (const entry of this.#entries.values()) this.#refresh(entry);
  }

  /** Something else than the budget changed what this one answers. */
  again(key: string) {
    const entry = this.#entries.get(key);
    if (!entry) return;
    this.#anew(entry);
    this.#refresh(entry);
  }

  #anew(entry: Entry) {
    entry.stamp = undefined;
    entry.turn += 1;
  }

  /** The server is there again. */
  retry() {
    for (const entry of this.#entries.values()) this.#refresh(entry);
  }

  async #refresh(entry: Entry) {
    if (entry.readers === 0 || entry.asking || entry.stamp === this.#stamp) return;
    entry.asking = true;
    const stamp = this.#stamp;
    const load = this.#load;
    const { turn } = entry;
    if (!entry.look.waiting) this.#show(entry, { ...entry.look, waiting: true });
    try {
      const { result, problem } = await entry.ask();
      entry.tries = 0;
      // One that was asked before the budget was loaded again may be of another file.
      if (load === this.#load) {
        entry.stamp = turn === entry.turn ? stamp : undefined;
        this.#show(entry, { data: result, problem, waiting: entry.stamp !== this.#stamp });
      }
    } catch {
      entry.tries += 1;
      setTimeout(() => this.#refresh(entry), waitBefore(entry.tries));
    } finally {
      entry.asking = false;
    }
    // One question at a time: what changed meanwhile is asked once, after it.
    if (entry.tries === 0) this.#refresh(entry);
  }

  #show(entry: Entry, look: Look) {
    entry.look = look;
    this.#changed();
  }

  #drop() {
    let spare = [...this.#entries.values()].filter((one) => one.readers === 0).length - KEPT;
    for (const [key, entry] of this.#entries) {
      if (spare <= 0) return;
      if (entry.readers > 0) continue;
      this.#entries.delete(key);
      spare -= 1;
    }
  }
}
