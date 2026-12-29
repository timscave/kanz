import {
  type ChangeDetail,
  type ChangeList,
  type ChangeView,
  type Found,
  type LaterChange,
  ROUTES,
  type Syncs,
  type WriteResult,
} from "../api/generated";
import type { Rules } from "../store/rules";
import type { Follower, Input, Loaded, Operation, Reply, Server } from "../store/server";
import { Follows } from "./Follows";
import { type OfTheFile, Owner } from "./Owner";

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

const isAdmin = (name: Operation): name is OfTheFile => ROUTES[name].path.startsWith("/v1/admin/");

const isSync = (name: Operation): name is keyof Syncs =>
  /^\/v1\/sync(\/|$)/.test(ROUTES[name].path);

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
 * they do not change with a write. Only what is undone and redone shows in the changes, and what is
 * queued: on a copy the last changes are.
 */
export class MockServer implements Server {
  readonly #rules: Rules;
  readonly #recorded: ReadonlyMap<string, unknown>;
  readonly #owner = new Owner();
  /** How it follows a main server. Alone at first: a test or `?sync=` says otherwise. */
  readonly follows = new Follows(
    () => this.#tellSync(),
    (name, input) => this.#write(name, input),
  );
  /** In place of the dialog of the desktop window. Taken away, the page is in a browser. */
  chooseFile: Server["chooseFile"] = async () => "/media/usb/laptop.kanz";
  /**
   * How many of the last changes are queued. All of them are until the queue is empty, as on a copy,
   * which goes back to the file of the confirmed budget only then.
   */
  #queued = 0;
  #file = 1;
  #history = "sample";
  /** The budget on the main server, for one that was not started here and connects. */
  readonly #main: Sample | undefined;
  /** The changes of History that were undone or redone since. */
  readonly #undone = new Map<number, boolean>();
  readonly #followers = new Set<{ after: number; readonly follower: Follower }>();

  constructor(
    rules: Rules,
    sample: Sample,
    recorded: readonly RecordedRead[],
    main: Sample | undefined = undefined,
  ) {
    this.#rules = rules;
    this.#main = main;
    this.#recorded = new Map(recorded.map((one) => [asked(one.name, one.input), one.answer]));
    rules.must({ stand_in: { open: sample } });
  }

  get #opened() {
    return `${this.#history}-${this.#file}`;
  }

  readonly snapshot = async (): Promise<Loaded> => ({
    opened: this.#opened,
    start: new TextEncoder().encode(JSON.stringify(this.#rules.must({ stand_in: "start" }))),
  });

  readonly follow = (after: number, _: string, follower: Follower): (() => void) => {
    const one = { after, follower };
    this.#followers.add(one);
    queueMicrotask(() => {
      if (!this.#followers.has(one)) return;
      follower.connected(true);
      // Of a main server that nobody took the place of the stream says nothing.
      const { view } = this.follows;
      if (view.role === "copy" || view.reason || view.conflicts > 0) follower.sync(view);
      this.#publish();
    });
    return () => this.#followers.delete(one);
  };

  readonly call = async (name: Operation, input: Input): Promise<Reply> => {
    // One file is of a main server far away, to see the wait.
    if (name === "connect_main" && String(input.file).endsWith("/slow.kanz")) {
      await new Promise((done) => setTimeout(done, 20_000));
    }
    if (name === "settle_conflict" && input.keep === "mine" && this.follows.takes > 0) {
      await new Promise((done) => setTimeout(done, this.follows.takes));
    }
    return { ...this.#answer(name, input), opened: this.#opened };
  };

  #answer(name: Operation, input: Input): Reply {
    if (isAdmin(name)) return this.#owner.answer(name, input);
    if (isSync(name)) {
      const answer = this.follows.answer(name, input);
      // What was kept is in the budget now.
      if (name === "settle_conflict") queueMicrotask(() => this.#publish());
      if (name === "connect_main" && answer.result && this.#main) this.#download(this.#main);
      return answer;
    }
    const key = asked(name, input);
    if (name in LISTS || name === "get_change" || name === "explain") {
      if (input.transaction) {
        const found = this.#transaction(Number(input.transaction));
        if (found) return { result: found };
      }
      if (this.#recorded.has(key)) {
        return { result: page(name, input, this.#marked(this.#recorded.get(key))) };
      }
      console.warn(`The mock mode has no answer for ${key}`);
      return {
        problem: {
          code: "not_found",
          message: "The sample has no answer for this.",
          next: "Add the call to ui/src/mock/calls and record it.",
        },
      };
    }
    if (input.choice === "balance") {
      return { problem: { code: "refused", message: "The sample cannot show this." } };
    }
    const alone = { ...input };
    if (input.choice === "undo_later") {
      for (const { change } of this.#later(Number(input.change))) this.#write("undo", { change });
      // Those were just undone, so what this one touches is not as it was seen.
      delete alone.based_on;
    }
    const answer = this.#write(name, alone);
    queueMicrotask(() => this.#publish());
    return answer;
  }

  /** The budget of the main server comes in the place of one that was not started. */
  #download(main: Sample) {
    const { version } = this.#rules.must<{ readonly version: number }>({ stand_in: "start" });
    if (version > 0) return;
    this.#rules.must({ stand_in: { open: main } });
    this.#history = "main";
    this.#file += 1;
  }

  #write(name: Operation, input: Input): Reply {
    const answer = this.#rules.ask<WriteResult>({ stand_in: { write: { name, input } } });
    if (answer === "unknown") throw new Error(`The mock mode cannot do ${name}.`);
    if (answer.problem) return { problem: answer.problem };
    const { change, dry_run } = answer.ok;
    if (change && !dry_run && (name === "undo" || name === "redo")) {
      this.#undone.set(change, name === "undo");
    }
    return { result: answer.ok };
  }

  #later(change: number): readonly LaterChange[] {
    const detail = this.#recorded.get(asked("get_change", { change })) as ChangeDetail | undefined;
    return (detail?.depends ?? []).filter((one) => !this.#undone.get(one.change));
  }

  /** A recorded answer, with the changes in it undone or redone as they are now. */
  #marked(answer: unknown): unknown {
    if (this.#undone.size === 0 && this.#queued === 0) return answer;
    const waits = this.#waiting();
    const mark = (change: ChangeView): ChangeView => {
      const undone = this.#undone.get(change.id);
      const one = waits.has(change.id) ? { ...change, queued: true } : change;
      return undone === undefined ? one : { ...one, undone, can_undo: !undone, can_redo: undone };
    };
    if (hasField<ChangeList>(answer, "changes")) {
      return { ...answer, changes: answer.changes.map(mark) };
    }
    if (hasField<ChangeDetail>(answer, "change")) {
      const change = mark(answer.change);
      const turned = change.undone !== answer.change.undone;
      const depends = change.undone ? [] : this.#later(change.id);
      return {
        ...answer,
        change,
        depends,
        choices: depends.length > 0 ? answer.choices : [],
        taking_back: turned ? "The sample does not say what this does." : answer.taking_back,
      };
    }
    return answer;
  }

  /** The changes that are queued. What the budget did by itself never is. */
  #waiting(): ReadonlySet<number> {
    const all = this.#recorded.get(asked("list_changes", {})) as ChangeList | undefined;
    const own = (all?.changes ?? []).filter((one) => !one.automatic);
    return new Set(own.slice(0, this.#queued).map((one) => one.id));
  }

  /** One transaction, from the first recorded list that has it. */
  #transaction(id: number): Found | undefined {
    for (const answer of this.#recorded.values()) {
      if (!isFound(answer)) continue;
      const one = answer.transactions.find((line) => line.id === id);
      if (one)
        return { ...answer, count: 1, next: null, transactions: [{ ...one, balance: null }] };
    }
    return undefined;
  }

  #tellSync() {
    const { role, queued } = this.follows.view;
    const now = role === "copy" && queued > 0 ? Math.max(this.#queued, queued) : 0;
    const isAnother = now !== this.#queued;
    this.#queued = now;
    if (isAnother) this.#file += 1;
    for (const { follower } of [...this.#followers]) {
      follower.sync(this.follows.view);
      if (isAnother) follower.restart();
    }
  }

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

const hasField = <T>(answer: unknown, field: keyof T): answer is T =>
  typeof answer === "object" && answer !== null && field in answer;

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

const isFound = (answer: unknown): answer is Found =>
  Array.isArray((answer as Found | null)?.transactions);
