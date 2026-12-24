import type { Rules } from "../store/rules";
import type { Follower, Input, Operation, Reply, Server } from "../store/server";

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

/**
 * A server with a network in front of it where nothing moves by itself: the test says what arrives,
 * what is lost and when. The server is the stand-in of the mock mode, so it runs the real rules.
 */
export class Network implements Server {
  /** The budget at each version it ever had. */
  readonly history = new Map<number, string>();
  readonly #rules: Rules;
  readonly #requests: Request[] = [];
  #stream: { after: number; readonly follower: Follower; open: boolean } | undefined;

  constructor(rules: Rules, start: object) {
    this.#rules = rules;
    rules.must({ stand_in: { open: { start, transactions: [] } } });
    this.#remember();
  }

  // ---- What the store sees ----

  readonly snapshot = (): Promise<Uint8Array> => this.#ask(() => this.bytes());
  readonly call = (name: Operation, input: Input): Promise<Reply> =>
    this.#ask(() => this.write(name, input));

  readonly follow = (after: number, follower: Follower): (() => void) => {
    const stream = { after, follower, open: false };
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

  /** What anybody writes on the server itself. */
  write(name: Operation, input: Input): Reply {
    const answer = this.#rules.ask({ stand_in: { write: { name, input } } });
    if (answer === "unknown") throw new Error(`The stand-in cannot do ${name}.`);
    this.#remember();
    return answer.problem ? { problem: answer.problem } : { result: answer.ok };
  }

  /** A request gets to the server, which answers it. */
  arrive(at: number): boolean {
    const going = this.#requests.filter((one) => !one.answer);
    const one = going[at % going.length];
    if (one) one.answer = { value: one.run() };
    return one !== undefined;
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

  bytes = (): Uint8Array => new TextEncoder().encode(JSON.stringify(this.now()));

  now(): Now {
    return this.#rules.must<Now>({ stand_in: "start" });
  }

  #remember() {
    const { version, snapshot } = this.now();
    this.history.set(version, JSON.stringify(snapshot));
  }
}

export interface Now {
  readonly version: number;
  readonly snapshot: object;
  readonly undo: object | null;
  readonly redo: object | null;
}
