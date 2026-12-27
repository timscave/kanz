import type { Problem } from "../api/generated";
import type { Rules } from "../store/rules";
import type { Follower, Input, Loaded, Operation, Reply, Server } from "../store/server";

interface Request {
  /** Runs it on the server, once it gets there. */
  readonly run: () => unknown;
  readonly done: (answer: never) => void;
  readonly lost: (error: Error) => void;
  /** What the server answered, on its way back. */
  answer?: { readonly value: unknown };
}

interface Published {
  readonly version: number;
}

/** What `kanz_ops::replaced` says. */
const REPLACED = "The budget was replaced by another one in the meantime.";
const historyOf = (opened: string) => opened.split("-")[0];

/**
 * A server with a network in front of it where nothing moves by itself: the test says what arrives,
 * what is lost and when. The server is the stand-in of the mock mode, so it runs the real rules.
 */
export class Network implements Server {
  /** The budget at each version it ever had, by the file and the version. */
  readonly history = new Map<string, string>();
  readonly #rules: Rules;
  readonly #requests: Request[] = [];
  /** The keys of the writes that were done on this history. */
  #keys = new Set<unknown>();
  /** How many histories there were, and how many files. */
  #histories = 1;
  #files = 1;
  #stream:
    | { after: number; readonly opened: string; readonly follower: Follower; open: boolean }
    | undefined;

  constructor(rules: Rules, start: object) {
    this.#rules = rules;
    rules.must({ stand_in: { open: { start, transactions: [] } } });
    this.#remember();
  }

  // ---- What the store sees ----

  readonly snapshot = (): Promise<Loaded> => this.#ask(() => this.loaded());
  readonly call = (name: Operation, input: Input, opened?: string): Promise<Reply> =>
    this.#ask(() => this.write(name, input, opened));

  readonly follow = (after: number, opened: string, follower: Follower): (() => void) => {
    const stream = { after, opened, follower, open: false };
    this.#stream = stream;
    return () => {
      if (this.#stream === stream) this.#stream = undefined;
    };
  };

  #ask<T>(run: () => unknown): Promise<T> {
    return new Promise<T>((done, lost) => {
      this.#requests.push({ run, done, lost });
    });
  }

  // ---- What the test does ----

  /** The file that is served. */
  get opened(): string {
    return `${this.#histories}-${this.#files}`;
  }

  /** The server is started again on its file, or serves another one of the same history. */
  serveAgain() {
    this.#files += 1;
    this.#remember();
  }

  /** The server gets another budget. What was done on this one is gone, with its keys. */
  replace(start: object) {
    this.#rules.must({ stand_in: { open: { start, transactions: [] } } });
    this.#histories += 1;
    this.#keys = new Set();
    this.serveAgain();
  }

  /** What anybody writes on the server itself, or the page with the file it was for. */
  write(name: Operation, input: Input, madeFor = this.opened): Reply {
    const { opened } = this;
    const key = input.idempotency_key;
    if (historyOf(madeFor) !== historyOf(opened) && !this.#keys.has(key)) {
      return { opened, problem: { code: "stale", message: REPLACED } };
    }
    const answer = this.#rules.ask({ stand_in: { write: { name, input } } });
    if (answer === "unknown") throw new Error(`The stand-in cannot do ${name}.`);
    this.#remember();
    if (answer.problem) return { opened, problem: answer.problem };
    if (key) this.#keys.add(key);
    return { opened, result: answer.ok };
  }

  /** A request gets to the server, which answers it. */
  arrive(at: number): boolean {
    const going = this.#requests.filter((one) => !one.answer);
    const one = going[at % going.length];
    if (one) one.answer = { value: one.run() };
    return one !== undefined;
  }

  /** A write gets to a copy that cannot reach its main server any more: it is kept in the queue. */
  queue(at: number, did: string) {
    const going = this.#requests.filter((one) => !one.answer);
    const one = going[at % going.length];
    const { version } = this.now();
    const result = { did, version, queued: true, change: null, undo: null, dry_run: false };
    if (one) one.answer = { value: { opened: this.opened, result } };
  }

  /** The same on a copy that goes on alone: it was made on the budget there, and has its number. */
  queued(at: number) {
    const some = this.#requests.filter((one) => one.answer);
    const value = some[at % some.length]?.answer?.value as { result?: object } | undefined;
    if (value?.result) Object.assign(value.result, { queued: true });
  }

  /** A write gets to the server, which refuses it. */
  refuse(at: number, problem: Problem) {
    const going = this.#requests.filter((one) => !one.answer);
    const one = going[at % going.length];
    if (one) one.answer = { value: { opened: this.opened, problem } };
  }

  /** An answer gets back to the page. */
  answer(at: number): boolean {
    return this.#end(at, (one) => one.answer !== undefined && one.done(one.answer.value as never));
  }

  /** The connection of a request breaks, before or after the server had it. */
  lose(at: number): boolean {
    return this.#end(at, (one) => one.lost(new TypeError("Failed to fetch")), true);
  }

  #end(at: number, end: (one: Request) => void, any = false): boolean {
    const some = this.#requests.filter((one) => any || one.answer);
    const one = some[at % some.length];
    if (!one) return false;
    this.#requests.splice(this.#requests.indexOf(one), 1);
    end(one);
    return true;
  }

  /** The stream opens, or gives its next change. */
  event(): boolean {
    const stream = this.#stream;
    if (!stream) return false;
    if (!stream.open) {
      stream.open = true;
      stream.follower.connected(true);
      return true;
    }
    if (stream.opened !== this.opened) {
      this.restart();
      return true;
    }
    const [next] = this.#rules.must<Published[]>({
      stand_in: { missed: { after: stream.after } },
    });
    if (!next) return false;
    stream.after = next.version;
    stream.follower.change(JSON.stringify(next));
    return true;
  }

  /** The stream breaks. It comes back where it was. */
  cut() {
    if (!this.#stream?.open) return;
    this.#stream.open = false;
    this.#stream.follower.connected(false);
  }

  /** The server says that the page is too far behind. */
  restart() {
    const stream = this.#stream;
    this.#stream = undefined;
    stream?.follower.restart();
  }

  /** The snapshot, as it is now. */
  loaded = (today?: string): Loaded => ({
    opened: this.opened,
    start: new TextEncoder().encode(JSON.stringify({ ...this.now(), ...(today && { today }) })),
  });

  now(): Now {
    return this.#rules.must<Now>({ stand_in: "start" });
  }

  #remember() {
    const { version, snapshot } = this.now();
    this.history.set(`${this.opened} ${version}`, JSON.stringify(snapshot));
  }
}

export interface Now {
  readonly version: number;
  readonly snapshot: object;
  readonly undo: object | null;
  readonly redo: object | null;
}
