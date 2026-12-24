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

  constructor(changed: () => void) {
    this.#changed = changed;
  }

  get(key: string): Look {
    return this.#entries.get(key)?.look ?? NOTHING_YET;
  }

  /** Keeps a question answered while somebody shows it. */
  open(key: string, ask: () => Promise<Reply>): () => void {
    const entry: Entry = this.#entries.get(key) ?? {
      look: NOTHING_YET,
      stamp: undefined,
      asking: false,
      tries: 0,
      readers: 0,
      ask,
    };
    // The last one opened is the last one dropped.
    this.#entries.delete(key);
    this.#entries.set(key, entry);
    entry.ask = ask;
    entry.readers += 1;
    this.#refresh(entry);
    this.#drop();
    return () => {
      entry.readers -= 1;
    };
  }

  /** The budget is another one: everything that is shown is asked again. */
  moved(stamp: string) {
    if (stamp === this.#stamp) return;
    this.#stamp = stamp;
    for (const entry of this.#entries.values()) this.#refresh(entry);
  }

  /** The server is there again. */
  retry() {
    for (const entry of this.#entries.values()) this.#refresh(entry);
  }

  async #refresh(entry: Entry) {
    if (entry.readers === 0 || entry.asking || entry.stamp === this.#stamp) return;
    entry.asking = true;
    const stamp = this.#stamp;
    if (!entry.look.waiting) this.#show(entry, { ...entry.look, waiting: true });
    try {
      const { result, problem } = await entry.ask();
      entry.stamp = stamp;
      entry.tries = 0;
      this.#show(entry, { data: result, problem, waiting: stamp !== this.#stamp });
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
