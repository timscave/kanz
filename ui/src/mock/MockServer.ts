import { type Admin, ROUTES } from "../api/generated";
import type { Rules } from "../store/rules";
import type { Follower, Input, Operation, Reply, Server } from "../store/server";
import { Owner } from "./Owner";

/** A read of the file as `crates/kanz-wasm/tests/recorded.rs` recorded it. */
export interface RecordedRead {
  readonly name: string;
  readonly input: Input;
  readonly answer: unknown;
}

export interface Sample {
  readonly start: object;
  readonly transactions: readonly object[];
  readonly changes: readonly object[];
}

const isAdmin = (name: Operation): name is keyof Admin =>
  ROUTES[name].path.startsWith("/v1/admin/");

const LISTS: Readonly<Record<string, string>> = {
  find_transactions: "transactions",
  list_changes: "changes",
};

/** The same text for the same question, whatever order its fields came in. */
function asked(name: string, input: Input): string {
  const fields = Object.entries(input)
    .filter(([field, value]) => {
      const isPage = name in LISTS && (field === "limit" || field === "offset");
      return !isPage && value !== undefined && value !== null && value !== "" && value !== "all";
    })
    .sort(([a], [b]) => (a < b ? -1 : 1));
  return `${name} ${JSON.stringify(Object.fromEntries(fields))}`;
}

/**
 * In place of `kanz serve`: the sample budget in memory. Writes are planned and applied by the same
 * rules, and nothing is kept. The reads that need the file have the answers that were recorded, so
 * they do not change with a write.
 */
export class MockServer implements Server {
  readonly #rules: Rules;
  readonly #recorded: ReadonlyMap<string, unknown>;
  readonly #owner = new Owner();
  readonly #followers = new Set<{ after: number; readonly follower: Follower }>();

  constructor(rules: Rules, sample: Sample, recorded: readonly RecordedRead[]) {
    this.#rules = rules;
    this.#recorded = new Map(recorded.map((one) => [asked(one.name, one.input), one.answer]));
    rules.must({ stand_in: { open: sample } });
  }

  readonly snapshot = async (): Promise<Uint8Array> =>
    new TextEncoder().encode(JSON.stringify(this.#rules.must({ stand_in: "start" })));

  readonly follow = (after: number, follower: Follower): (() => void) => {
    const one = { after, follower };
    this.#followers.add(one);
    queueMicrotask(() => {
      if (!this.#followers.has(one)) return;
      follower.connected(true);
      this.#publish();
    });
    return () => this.#followers.delete(one);
  };

  readonly call = async (name: Operation, input: Input): Promise<Reply> => {
    if (isAdmin(name)) return this.#owner.answer(name, input);
    const key = asked(name, input);
    if (name in LISTS || name === "get_change" || name === "explain") {
      if (this.#recorded.has(key)) return { result: page(name, input, this.#recorded.get(key)) };
      console.warn(`The mock mode has no answer for ${key}`);
      return {
        problem: {
          code: "not_found",
          message: "The sample has no answer for this.",
          next: "Add the call to ui/src/mock/calls and record it.",
        },
      };
    }
    const answer = this.#rules.ask({ stand_in: { write: { name, input } } });
    if (answer === "unknown") throw new Error(`The mock mode cannot do ${name}.`);
    if (answer.problem) return { problem: answer.problem };
    queueMicrotask(() => this.#publish());
    return { result: answer.ok };
  };

  #publish() {
    for (const one of this.#followers) {
      const missed = this.#rules.must<readonly { readonly version: number }[]>({
        stand_in: { missed: { after: one.after } },
      });
      for (const published of missed) {
        one.after = published.version;
        one.follower.change(JSON.stringify(published));
      }
    }
  }
}

/** The page of a list that was recorded whole. */
function page(name: string, input: Input, answer: unknown): unknown {
  const list = LISTS[name];
  if (!list) return answer;
  const whole = answer as Record<string, unknown>;
  const lines = whole[list] as readonly unknown[];
  const from = Number(input.offset ?? 0);
  const to = from + Number(input.limit ?? 50);
  return { ...whole, [list]: lines.slice(from, to), next: to < lines.length ? to : null };
}
