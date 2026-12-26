import type { Problem } from "../api/generated";
import type { Status } from "./rules";
import { type Reply, waitBefore } from "./server";

/** A version of a file: the one that something on the screen is of. */
export interface Shown {
  /** Which opening of a budget file. */
  readonly opened: string;
  readonly version: number;
}

/** What a read of the file has shown so far. */
export interface Look {
  readonly data: unknown;
  readonly problem: Problem | undefined;
  /** Another answer is on its way. */
  readonly waiting: boolean;
  /** What it was asked at: it has every change up to there. */
  readonly seen?: Shown;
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
  /** Those who wait until it was asked anew. */
  readonly waiters: Set<() => void>;
}

/** How many answers nobody shows are kept, for a screen that is opened again. */
const KEPT = 40;

/**
 * The answers that need the file, so they come from the server. Each question has a place of its
 * own: an answer that comes late cannot stand for another question. While a new answer is on its way
 * the old one stays.
 *
 * The server may change to another file. An answer is only shown when it is of the file that the rest
 * of the page shows (R51).
 */
export class Looks {
  readonly #entries = new Map<string, Entry>();
  readonly #changed: () => void;
  readonly #heard: (opened: string | undefined) => void;
  #stamp = "";
  #shown: Shown = { opened: "", version: 0 };
  #history = "";

  /** `heard` is told of which file each answer is. */
  constructor(changed: () => void, heard: (opened: string | undefined) => void) {
    this.#changed = changed;
    this.#heard = heard;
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
      waiters: new Set(),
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
      if (entry.readers === 0) this.#answered(entry);
    };
  }

  /**
   * The budget is another one: everything that is shown is asked again. Of another history nothing
   * stays meanwhile, since a number there may stand for another record.
   */
  moved({ opened, history, version, today }: Status) {
    const stamp = `${opened} ${version} ${today}`;
    if (stamp === this.#stamp) return;
    this.#stamp = stamp;
    this.#shown = { opened, version };
    if (history !== this.#history) {
      this.#history = history;
      for (const [key, entry] of this.#entries) {
        if (entry.readers === 0) this.#entries.delete(key);
        else entry.look = NOTHING_YET;
      }
      this.#changed();
    }
    for (const entry of this.#entries.values()) this.#refresh(entry);
  }

  /**
   * Something else than the budget changed what this one answers. Ends once the new answer is shown, or
   * at once when nobody shows it or the server is not there.
   */
  again(key: string): Promise<void> {
    const entry = this.#entries.get(key);
    if (!entry) return Promise.resolve();
    this.#anew(entry);
    if (entry.readers === 0) return Promise.resolve();
    const shown = new Promise<void>((done) => entry.waiters.add(done));
    this.#refresh(entry);
    return shown;
  }

  #answered(entry: Entry) {
    for (const done of entry.waiters) done();
    entry.waiters.clear();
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
    const seen = this.#shown;
    const { turn } = entry;
    if (!entry.look.waiting) this.#show(entry, { ...entry.look, waiting: true });
    try {
      const { result, problem, opened = seen.opened } = await entry.ask();
      entry.tries = 0;
      // When nothing was loaded meanwhile, it is asked again once another budget is shown.
      if (seen.opened === this.#shown.opened) {
        entry.stamp = turn === entry.turn ? stamp : undefined;
        if (opened === seen.opened) {
          const waiting = entry.stamp !== this.#stamp;
          this.#show(entry, { data: result, problem, waiting, seen });
          if (!waiting) this.#answered(entry);
        }
      }
      this.#heard(opened);
    } catch {
      entry.tries += 1;
      this.#answered(entry);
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
