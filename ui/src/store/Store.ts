import type {
  Admin,
  Amount,
  Conflict,
  ConflictList,
  Keep,
  Problem,
  Reads,
  Settled,
  Syncs,
  SyncView,
  UndoInput,
  WriteResult,
  Writes,
} from "../api/generated";
import { Answers } from "./Answers";
import { type Look, Looks, type Shown } from "./Looks";
import type { Rules, RulesAnswer, Status } from "./rules";
import { type Joining, Syncing } from "./Syncing";
import {
  historyOf,
  type Input,
  type Loaded,
  NoBudget,
  type Operation,
  type Reply,
  type Server,
  waitBefore,
  withMonth,
} from "./server";

/** The reads that look into the file or the change log. The module answers all the others. */
export type FileRead = "find_transactions" | "list_changes" | "get_change" | "explain";
export type MemoryRead = Exclude<keyof Reads, FileRead>;
const FILE_READS: ReadonlySet<string> = new Set<FileRead>([
  "find_transactions",
  "list_changes",
  "get_change",
  "explain",
]);
export const isFileRead = (name: keyof Reads): name is FileRead => FILE_READS.has(name);

export type WriteName = keyof Writes;
/** The owner's other machines are for the command line alone, so the page cannot ask for them. */
type OfDevices = `${string}device` | `${string}devices`;
export type AdminWrite = Exclude<keyof Admin, "get_status" | "get_admin_log" | OfDevices>;

/** What became of a write. */
export type Outcome = Pick<Reply, "opened"> &
  (
    | { readonly result: WriteResult; readonly problem?: undefined }
    | { readonly problem: Problem; readonly result?: undefined }
  );

/** A write on its way: the server's word, and before it what the page expects. */
export interface Sent extends Promise<Outcome> {
  /** Nothing when the page cannot tell, and then the server will in a few milliseconds. */
  readonly predicted: WriteResult | undefined;
}

/** What a person had seen when a form was opened, or what the list shows that they act on. */
export interface Seen extends Shown {
  /** How many writes of the page were in it. Of a list, all of them: a person knows what they did. */
  readonly writes?: number;
}

export interface WriteOptions {
  /** Refuse it when what it touches changed since. From `useOpened`, or the `seen` of a list. */
  readonly basedOn?: Seen;
  /** The form tells a refusal itself, so the notice does not. Of some alone, as a function. */
  readonly quiet?: boolean | ((problem: Problem) => boolean);
}

export interface LookOptions {
  /** Asked in place of the server. */
  readonly ask?: Server["call"];
  /** Ask again each time it is shown. */
  readonly fresh?: boolean;
}

export interface StoreNotice {
  readonly id: number;
  readonly text: string;
  readonly refused: boolean;
  /** Takes back what the notice is about. */
  readonly undo: (() => void) | undefined;
  /**
   * It is about a choice between two sides. While it is there Undo does what its button does, and
   * nothing without one, so that it never takes back an older change by surprise.
   */
  readonly settles?: "mine" | "theirs";
}

type More = Partial<Pick<StoreNotice, "undo" | "settles">>;
/** What of a conflict a choice needs. */
type Chosen = Pick<Conflict, "conflict" | "choices">;

/** A choice that is on its way to the server. */
export interface Settling {
  readonly conflict: number;
  readonly keep: Keep;
}

/** A month in words, and the ones beside it. */
export interface MonthNames {
  readonly month: string;
  /** "December 2026". */
  readonly title: string;
  /** "December", and with its year when that is another one. */
  readonly name: string;
  readonly previous: string;
  readonly next: string;
}

/** A month of a calendar, or of a list to choose from. */
export interface CalendarMonth {
  readonly month: string;
  /** "Dec 2026". */
  readonly text: string;
  /** "Dec". */
  readonly name: string;
  readonly year: number;
  /** It starts its year. */
  readonly first: boolean;
}

/** A day in words. */
export interface DayNames {
  /** "Today", "Sun 13" or "Sun 13 Nov". */
  readonly text: string;
  /** "13 Nov", and "13 Nov 2025" in another year. */
  readonly short: string;
  /** In the format of Settings. */
  readonly full: string;
}

interface Waiting {
  readonly number: number;
  readonly key: string;
  readonly name: WriteName;
  readonly input: Input;
  /** The file its numbers are of. */
  readonly opened: string;
  readonly options: WriteOptions;
  /** Whether the notice told what it would do. */
  readonly told: boolean;
  /** An Undo or a Redo that names no change: the write of the page that it was pressed after. */
  readonly follows: number | undefined;
  /** It is the Undo of the notice of that write, and takes back no other. */
  readonly ofNotice: boolean;
  readonly done: (outcome: Outcome) => void;
}

/** A write of the page that the server did. */
interface Own extends Shown {
  readonly number: number;
  readonly name: WriteName;
  /** The change it made, or the one it undid or did again. */
  readonly change: number | null | undefined;
}

/** How many own writes are remembered for forms that were opened before them. */
const OWN = 200;

/** What an Undo or a Redo gets when the write it follows was refused. That refusal is told. */
const NOT_SAVED: Problem = {
  code: "refused",
  message: "There is nothing to take back, because the change was not saved.",
};

/** The same, when that write is in the queue of a copy and has no number yet. It is made all the same. */
const NOT_YET: Problem = {
  code: "refused",
  message: "The change is still queued, so it cannot be taken back yet.",
  next: "Do it in History once the main server has answered.",
};

/** Told each time another budget takes the place of the one that is shown. */
const REPLACED = "The budget was replaced by another one.";
/** The same, when a write was refused for it or something was typed and not saved. */
const NOT_IN_IT =
  "What you were changing is not in it, so make the change again if you still want it.";
const LOST = `${REPLACED} ${NOT_IN_IT}`;

function newKey(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

const lookKey = (name: Operation, input: Input) => `${name} ${JSON.stringify(input)}`;
const CONFLICTS = lookKey("list_conflicts", {});
const NO_ANSWER: Problem = {
  code: "internal",
  message: "Kanz did not answer.",
  next: "Try again.",
};
/**
 * What a connect of this page brings. Another budget is no surprise then. `lost` when something was
 * not saved in the one before, `loaded` when the new one is shown, and `kept` where the old one is.
 */
interface Expected {
  lost: boolean;
  loaded: boolean;
  kept?: string | null;
  /** The list of what waited for the old one. */
  kept_queue?: string | null;
  /** How many changes only this machine had. They are conflicts now. */
  only_here?: number;
  answered?: boolean;
}
/** What the page says itself. The words of the server have the address, which nobody needs here. */
const CONNECTED = "Connected. This computer has a copy of the budget now.";
/** Whether something that was refused with it may be done all the same. */
const mayBeDone = ({ code }: Problem) => ["internal", "server_unreachable"].includes(code);
/**
 * Whether it is only in the queue of a copy: it has no number, and the budget here is without it. One
 * that was made on the budget of a copy that is offline has its number, and is like any other.
 */
const onlyQueued = ({ queued, change }: WriteResult) => queued === true && change == null;
/** For a choice whose answer was lost, when its conflict has left the list. */
const MAY_BE_KEPT = {
  mine: "Kanz did not answer. Your change may have been kept, and History has it then.",
  theirs: "Kanz did not answer. Theirs may have been kept.",
};
const told = ({ message, next }: Problem): string => (next ? `${message} ${next}` : message);
const inTheQueue = (did: string) => `Queued until the main server answers: ${did}`;

/**
 * The budget as the page shows it, and the way to change it. The module holds the budget, and this
 * carries what comes and goes between it, the server and the screens.
 */
export class Store {
  readonly #rules: Rules;
  readonly #server: Server;
  readonly #listeners = new Set<() => void>();
  readonly #answers: Answers;
  readonly #looks: Looks;
  readonly #queue: Waiting[] = [];
  /** The page's own writes that were done, the last one at the end. */
  #own: Own[] = [];
  /** Those of its writes that a copy has queued without a number. */
  readonly #unnumbered = new Set<number>();
  /** What forms had seen when they were refused for it. */
  readonly #stale = new WeakSet<Seen>();
  #writes = 0;
  #sending = false;
  #status: Status;
  #connected = false;
  #missing: Problem | undefined;
  #notice: StoreNotice | undefined;
  #unfollow: (() => void) | undefined;
  #loading = false;
  /** The file that was loaded last. While a write has no answer, the one before is still shown. */
  #loaded = "";
  /** Every file that was heard of. */
  readonly #files = new Set<string>();
  #closed = false;
  /** What was typed and is not saved, in the forms that are open and in the drafts. */
  readonly #unsaved = new Set<object>();
  /** A write was refused for a budget that is not loaded yet. */
  #lost = false;
  /** How often it was told that the budget is another one. */
  #replaced = 0;
  readonly #syncing = new Syncing(() => this.#tell());
  /** Something on the screen asks how this machine follows its main server. */
  #asksSync = false;
  /** Another number for each time it is asked: only the last one goes on asking. */
  #asking = 0;
  #isAsking = false;
  #joining: Joining | undefined;
  /** How many forms show what becomes of a connect. Without one the notice does. */
  #watching = 0;
  /** The connect that is under way, or whose budget is not loaded yet. */
  #expects: Expected | undefined;
  /** The connect that the notice is about. */
  #connects: { readonly notice: number; readonly expects: Expected } | undefined;
  #settling: Settling | undefined;
  /** What was settled in this page. A conflict that leaves the list without it was settled elsewhere. */
  readonly #settled = new Set<number>();
  /** What waits for its next try. */
  readonly #pauses = new Set<() => void>();

  constructor(rules: Rules, server: Server, loaded: Loaded) {
    this.#rules = rules;
    this.#answers = new Answers(rules);
    this.#server = server;
    this.#looks = new Looks(
      () => {
        this.#cameBack();
        this.#tell();
      },
      (opened) => this.#heard(opened),
    );
    this.#status = this.#load(loaded);
    this.#looks.moved(this.#status);
    this.#follow();
  }

  close() {
    this.#closed = true;
    this.#unfollow?.();
    this.#syncing.close();
    this.#wake();
  }

  readonly subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  readonly status = (): Status => this.#status;
  readonly connected = (): boolean => this.#connected;
  /** Why the server has no budget to show, while it has none. */
  readonly missing = (): Problem | undefined => this.#missing;
  readonly notice = (): StoreNotice | undefined => this.#notice;
  /** How many writes wait for the server. */
  readonly waiting = (): number => this.#queue.length;

  readonly dismissNotice = () => {
    this.#notice = undefined;
    this.#tell();
  };

  /** Something was typed that is not saved, until the function it gives back is called. */
  unsaved(): () => void {
    const one = {};
    this.#unsaved.add(one);
    return () => void this.#unsaved.delete(one);
  }

  seen(): Seen {
    const { opened, version } = this.#status;
    return { opened, version, writes: this.#writes };
  }

  // ---- Reading ----

  /** What the budget in memory answers, now. The same object until the answer is another one. */
  read<Name extends MemoryRead>(
    name: Name,
    input: Reads[Name]["input"],
  ): RulesAnswer<Reads[Name]["result"]> {
    return this.#answer({ read: { name, input } });
  }

  /** What a write would do. `unknown` when only the server can tell. */
  preview<Name extends WriteName>(name: Name, input: Writes[Name]): RulesAnswer<WriteResult> {
    return this.#answer({ preview: { name, input } });
  }

  amount(text: string): RulesAnswer<Amount> {
    return this.#answer({ amount: { text } });
  }

  day(date: string): RulesAnswer<DayNames> {
    return this.#answer({ date_text: { date } });
  }

  month(month: string | undefined): RulesAnswer<MonthNames> {
    return this.#answer({ month: { month } });
  }

  /** Months in a row, from this one when none is given. */
  months(count: number, from: string | undefined): RulesAnswer<readonly CalendarMonth[]> {
    return this.#answer({ months: { from, count } });
  }

  /** Asks the server, for what is no write. */
  readonly call: Server["call"] = (name, input) =>
    this.#server.call(name, withMonth(name, input, this.#status.today));

  /** What the server answered last, from the file. */
  look(name: Operation, input: Input): Look {
    return this.#looks.get(lookKey(name, input));
  }

  /** Keeps `look` answered until the function it gives back is called. */
  openLook(
    name: Operation,
    input: Input,
    { ask = this.call, fresh }: LookOptions = {},
  ): () => void {
    const answer = async () => {
      const real = this.#rules.ask<Input>({ real: { input } });
      if (real === "unknown") throw new Error("There is no input.");
      if (real.problem) return { problem: real.problem };
      return ask(name, real.ok);
    };
    return this.#looks.open(lookKey(name, input), answer, fresh);
  }

  #answer<T>(question: object): RulesAnswer<T> {
    return this.#answers.get(question, this.#status.turn);
  }

  // ---- Writing ----

  /**
   * Shows a write at once when it can be told what it does, and sends it. `takesBack` is for the Undo
   * of a notice: the write that the notice is about.
   */
  readonly run = <Name extends WriteName>(
    name: Name,
    input: Writes[Name],
    options: WriteOptions = {},
    takesBack?: number,
  ): Sent => {
    this.#writes += 1;
    const number = this.#writes;
    const key = newKey();
    const call = { name, input: withMonth(name, input as Input, this.#status.today) };
    const { basedOn } = options;
    // The refusal told it, and what the form is about shows as it is now.
    if (basedOn && this.#stale.has(basedOn)) options = { ...options, basedOn: this.seen() };
    const opened = options.basedOn?.opened ?? this.#status.opened;
    const { predicted, status } = this.#rules.must<{
      predicted: WriteResult | null;
      status: Status;
    }>({ write: { key, opened, call } });
    this.#status = status;
    const names = (name !== "undo" && name !== "redo") || "change" in input;
    // What still waits for the budget before says nothing about this one.
    const isHere = (one: Waiting) => historyOf(one.opened) === historyOf(opened);
    const last = this.#queue.findLast(isHere) ?? this.#newest();
    const follows = takesBack ?? (names ? undefined : last?.number);
    const ofNotice = takesBack !== undefined;
    const sent = new Promise<Outcome>((done) => {
      const told = predicted !== null;
      const about = { number, key, ...call, opened, options, told };
      this.#queue.push({ ...about, follows, ofNotice, done });
    });
    if (predicted) this.#say(number, name, predicted);
    this.#tell();
    this.#send();
    return Object.assign(sent, { predicted: predicted ?? undefined });
  };

  /**
   * Does what is about the file and the connected apps: connecting one, checking the books. It is not
   * in History and cannot be undone. Nothing comes back when it was not done, and the notice says why.
   */
  readonly admin = async <Name extends AdminWrite>(
    name: Name,
    input: Admin[Name]["input"],
    /** A form that is open tells a refusal itself, and says so with `true`. */
    tells: (problem: Problem) => boolean = () => false,
  ): Promise<Admin[Name]["result"] | undefined> => {
    const reply = await this.#ask(name, input as Input);
    if (reply.problem) {
      if (!tells(reply.problem)) this.#inform(told(reply.problem), true);
    }
    // Its line says the time in minutes, so a second check would look as if nothing was done.
    else if (name === "check_books") {
      const { text, fine } = reply.result as Admin["check_books"]["result"];
      this.#inform(text, !fine);
    }
    this.#heard(reply.opened);
    this.#looks.again(lookKey("get_status", {}));
    return reply.result as Admin[Name]["result"] | undefined;
  };

  /** What the server answers to something that is no write of the budget. */
  async #ask(name: Operation, input: Input): Promise<Reply> {
    this.#writes += 1;
    return this.#reach(name, input);
  }

  /** The same for a question. It is nothing that a person did, so notices go on as they were. */
  async #reach(name: Operation, input: Input, opened?: string): Promise<Reply> {
    try {
      return await this.#server.call(name, input, opened);
    } catch {
      return { problem: NO_ANSWER };
    }
  }

  /** A notice about something that is no write. Undo does not take it back, unless it says how. */
  #inform(text: string, refused: boolean, more: More = {}) {
    this.#writes += 1;
    this.#notice = { id: this.#writes, text, refused, undo: undefined, ...more };
    this.#tell();
  }

  // ---- The main server ----

  /** How this machine follows its main server. Nothing before the server said so. */
  readonly sync = (): SyncView | undefined => this.#syncing.shown;
  /** The connect that is under way or was refused. */
  readonly joining = (): Joining | undefined => this.#joining;
  /** Has a person choose a file, where the page is in a window that can tell its path. */
  get chooseFile(): Server["chooseFile"] {
    return this.#server.chooseFile;
  }

  /** Something shows it. A main server says nothing by itself, so it is asked once. */
  readonly openSync = () => {
    this.#asksSync = true;
    if (!this.#syncing.shown && !this.#isAsking) void this.#askSync();
  };

  /**
   * Asks how it is, until there is an answer. What the stream says meanwhile is newer than that.
   * Nothing when it is asked anew before, or the page goes.
   */
  async #askSync(): Promise<{ view: SyncView; opened: string | undefined } | undefined> {
    this.#asking += 1;
    const asking = this.#asking;
    this.#isAsking = true;
    for (let tries = 1; asking === this.#asking && !this.#closed; tries += 1) {
      const { turn } = this.#syncing;
      const { result, opened } = await this.#reach("get_sync", {});
      if (result && asking === this.#asking) {
        this.#isAsking = false;
        const view = result as SyncView;
        if (turn === this.#syncing.turn) this.#hears(view);
        return { view, opened };
      }
      if (!result) await this.#pause(tries);
    }
    return undefined;
  }

  /** The same, for something that has to know: also when it is asked anew. */
  async #knowSync() {
    while (!this.#closed) {
      const answer = await this.#askSync();
      if (answer) return answer;
    }
    return undefined;
  }

  /** Has the main server asked now. Gives how it is after that. */
  readonly syncNow = async (): Promise<SyncView | undefined> => {
    const { turn } = this.#syncing;
    const { result, problem } = await this.#ask("sync_now", {});
    if (problem) this.#inform(told(problem), true);
    if (!result) return undefined;
    const view = result as Syncs["sync_now"]["result"];
    this.#syncing.answered(view, turn);
    return view;
  };

  /**
   * Makes this machine a copy, with the file at a path. `replace` puts the budget of the main server
   * in the place of another one that is here, after the person was asked.
   */
  readonly connectMain = async (file: string, replace = false): Promise<void> => {
    if (this.#joining?.waiting || this.#joining?.unsure) return;
    this.#joining = { file, waiting: true, choice: replace ? this.#joining?.choice : undefined };
    const expects: Expected = { lost: false, loaded: false };
    this.#expects = expects;
    const { turn, shown } = this.#syncing;
    const { history } = this.#status;
    this.#tell();
    const { result, problem, opened } = await this.#ask("connect_main", { file, replace });
    if (problem) {
      this.#refuseJoining(file, problem);
      this.#heard(opened);
      if (mayBeDone(problem)) await this.#howItEnded(expects, history, shown?.role);
      else this.#didNotConnect(expects);
    } else {
      const { kept, kept_queue, only_here, sync } = result as Syncs["connect_main"]["result"];
      this.#syncing.answered(sync, turn);
      expects.kept_queue = kept_queue;
      expects.only_here = only_here;
      this.#didConnect(expects, kept, opened);
      this.#heard(opened);
    }
    this.#looks.again(lookKey("get_status", {}));
  };

  /** The form tells it while there is one. Else the notice does, and the next form asks anew. */
  #refuseJoining(file: string, problem: Problem) {
    const isChoice = problem.code === "needs_choice";
    const unsure = mayBeDone(problem);
    const refusal = isChoice ? { choice: problem } : { problem };
    const isTold = this.#watching > 0;
    this.#joining = isTold || unsure ? { file, waiting: false, unsure, ...refusal } : undefined;
    if (!isTold) {
      const next = "Connect again in Settings to choose which one to keep.";
      this.#inform(told(isChoice ? { ...problem, next } : problem), true);
    }
    this.#tell();
  }

  /**
   * The server failed, or its answer was lost. The budget may be decided on all the same, and nobody
   * is answered while it is not in its place. So the first answer says how it ended: this machine is a
   * copy that it was not, or its budget is another one.
   */
  async #howItEnded(expects: Expected, history: string, role: SyncView["role"] = "main") {
    const answer = await this.#knowSync();
    if (!answer) return;
    const isAnother =
      this.#status.history !== history ||
      (answer.opened !== undefined && historyOf(answer.opened) !== history);
    if (answer.view.role !== "copy" || (role === "copy" && !isAnother)) {
      const { unsure: _, ...joining } = this.#joining ?? { file: "", waiting: false };
      this.#joining = this.#watching > 0 ? joining : undefined;
      this.#didNotConnect(expects);
      this.#tell();
      return;
    }
    // Only the answer to the connect names the file, so this is the folder of it.
    const { result } = isAnother ? await this.#reach("get_status", {}) : {};
    const folder = (result as Admin["get_status"]["result"] | undefined)?.backups.folder;
    this.#didConnect(expects, folder, answer.opened);
    this.#heard(answer.opened);
  }

  #didConnect(expects: Expected, kept: string | null | undefined, opened: string | undefined) {
    this.#joining = undefined;
    expects.kept = kept;
    expects.answered = true;
    this.#sayConnected(expects);
    // The answer may be here before its budget is.
    if (expects.loaded || !opened || historyOf(opened) === this.#status.history) {
      this.#expects = undefined;
    }
  }

  /** Another budget that came meanwhile was not the one of this connect. */
  #didNotConnect(expects: Expected) {
    this.#expects = undefined;
    if (expects.loaded || expects.lost) this.#sayReplaced(expects.lost);
  }

  #sayConnected(expects: Expected) {
    const { kept, kept_queue, only_here: own = 0, lost } = expects;
    const many = own === 1 ? "1 change" : `${own} changes`;
    const is = own === 1 ? "is" : "are";
    const conflicts = own > 0 ? ` ${many} that only this computer had ${is} under Conflicts.` : "";
    const waited = kept ? "What waited for it" : "What waited for the one before";
    const before =
      (kept ? ` The one that was here is kept in ${kept}.` : "") +
      (kept_queue ? ` ${waited} is kept in ${kept_queue}.` : "");
    this.#inform(CONNECTED + conflicts + before + (lost ? ` ${NOT_IN_IT}` : ""), false);
    this.#connects = { notice: this.#writes, expects };
  }

  /** The form is closed: what was refused is over. What is under way goes on. */
  readonly forgetJoining = () => {
    if (!this.#joining || this.#joining.waiting || this.#joining.unsure) return;
    this.#joining = undefined;
    this.#tell();
  };

  /**
   * A form tells what becomes of a connect, until the function it gives back is called. What was
   * asked goes with the form, however that goes: the budget may be another one when it comes back.
   */
  readonly watchJoining = (): (() => void) => {
    this.#watching += 1;
    return () => {
      this.#watching -= 1;
      if (this.#watching === 0) this.forgetJoining();
    };
  };

  /**
   * Lets this machine go on by itself. Gives why not, for the form to tell. The notice tells it when
   * `quiet` says that there is no form any more.
   */
  readonly disconnectMain = async (
    even_if_queued: boolean,
    quiet: () => boolean = () => false,
  ): Promise<Problem | undefined> => {
    const { turn } = this.#syncing;
    const { result, problem, opened } = await this.#ask("disconnect_main", { even_if_queued });
    if (result) {
      const { did, sync } = result as Syncs["disconnect_main"]["result"];
      this.#syncing.answered(sync, turn);
      this.#inform(did, false);
    } else if (problem && !quiet()) {
      const next = "Disconnect again in Settings to see what becomes of them.";
      this.#inform(told(problem.code === "needs_choice" ? { ...problem, next } : problem), true);
    }
    this.#heard(opened);
    this.#looks.again(lookKey("get_status", {}));
    return problem;
  };

  // ---- Conflicts ----

  /** The choice that is on its way. Nothing else can be chosen meanwhile. */
  readonly settling = (): Settling | undefined => this.#settling;
  readonly wasSettledHere = (conflict: number): boolean => this.#settled.has(conflict);

  /**
   * One that was kept while the main server was away comes back under its number when somebody else
   * changed the same thing there (R25, R31). It is to be settled anew then. A list that was asked for
   * before the choice says nothing about it.
   */
  #cameBack() {
    const { data, waiting } = this.#looks.get(CONFLICTS);
    if (this.#settled.size === 0 || this.#settling || waiting || !data) return;
    for (const { conflict } of (data as ConflictList).conflicts) this.#settled.delete(conflict);
  }

  /** The stream says it when the number of conflicts changes, and what they are is asked then. */
  #hears(view: SyncView) {
    this.#syncing.heard(view);
    void this.#looks.again(CONFLICTS);
  }

  /**
   * Keeps one of the two sides, as the list had them that was `seen`. Ends once the list is there as it
   * is after that. The notice comes then and not before, so that its button and Ctrl Z work at once. On a
   * copy it can take 10 seconds to keep mine, since the main server is waited for.
   */
  readonly settle = (conflict: Chosen, keep: Keep, seen: Shown): Promise<void> =>
    this.#keep(conflict, keep, seen);

  /** `isAfterAll` when theirs was kept before, and mine is to be kept in its place. */
  async #keep({ conflict, choices }: Chosen, keep: Keep, seen: Shown, isAfterAll = false) {
    if (this.#settling) return;
    this.#settling = { conflict, keep };
    this.#tell();
    const { history } = this.#status;
    const input = { conflict, keep, based_on: seen.version };
    this.#writes += 1;
    const reply = await this.#reach("settle_conflict", input, seen.opened);
    const { problem, opened } = reply;
    const after = () => void this.#keep({ conflict, choices }, "mine", seen, true);
    const afterAll = keep === "theirs" && choices.includes("mine") ? after : undefined;
    const isUnsure = problem !== undefined && mayBeDone(problem);
    const hasLeft = isUnsure && (await this.#hasLeft(conflict, history));
    let says: readonly [string, boolean, More] | undefined;
    if (this.#status.history !== history || (opened && historyOf(opened) !== history)) {
      // It says nothing about the budget that is here by now.
      if (this.#status.history === history) this.#sayReplaced(false);
    } else if (hasLeft) {
      this.#settled.add(conflict);
      // Nothing says whether mine was kept after all, so the way to it stays. The server refuses a
      // second time.
      const isOpen = isAfterAll ? { settles: "theirs" as const, undo: after } : undefined;
      says = [MAY_BE_KEPT[keep], true, isOpen ?? { settles: keep, undo: afterAll }];
    } else if (problem) {
      this.#settled.delete(conflict);
      says = [told(problem), true, { settles: keep }];
    } else {
      const result = reply.result as Settled;
      this.#settled.add(conflict);
      this.#syncing.counted(result.conflicts);
      const undo = keep === "mine" ? this.#takesBack(result.changes) : afterAll;
      // Without a number it is in no budget yet.
      const waits = result.queued && result.changes.length === 0;
      const text = waits ? inTheQueue(result.did) : result.did;
      says = [text, false, { settles: keep, undo }];
    }
    this.#heard(opened);
    await this.#looks.again(CONFLICTS);
    this.#settling = undefined;
    this.#cameBack();
    if (says && this.#status.history === history) this.#inform(...says);
    else this.#tell();
  }

  /**
   * The answer to a choice was lost, and it may be made all the same. The first list that comes says
   * whether its conflict is still there.
   */
  async #hasLeft(conflict: number, history: string): Promise<boolean> {
    for (let tries = 1; !this.#closed && this.#status.history === history; tries += 1) {
      const { result, opened } = await this.#reach("list_conflicts", {});
      if (result) {
        const isIt = (one: Conflict) => one.conflict === conflict;
        const isOfThis = !opened || historyOf(opened) === history;
        return isOfThis && !(result as ConflictList).conflicts.some(isIt);
      }
      await this.#pause(tries);
    }
    return false;
  }

  /** Takes back what came of keeping mine, the last one first: it may need the one before it. */
  #takesBack(changes: readonly number[]): (() => void) | undefined {
    if (changes.length === 0) return undefined;
    return async () => {
      this.dismissNotice();
      for (const change of [...changes].reverse()) {
        const { problem } = await this.run("undo", { change });
        if (problem) return;
      }
    };
  }

  /** Undoes a change, or the latest one. It is refused when what it touches is not as it was seen. */
  readonly undo = (input: UndoInput = this.#next("undo"), basedOn: Seen = this.seen()): Sent =>
    this.run("undo", input, { basedOn });
  readonly redo = (): Sent => this.run("redo", this.#next("redo"), { basedOn: this.seen() });

  /**
   * The change the button names. After an own write that the stream has not brought yet, that is the
   * change of this write, which is known once it has its answer: see `#takingBack`.
   */
  #next(which: "undo" | "redo"): { readonly change?: number } {
    const { next_is_known, [which]: next } = this.#status;
    const isKnown = next_is_known && this.#queue.length === 0 && !this.#newest();
    return next && isKnown ? { change: next.change } : {};
  }

  /** The last own write, while nothing newer has come from the server. */
  #newest(): Own | undefined {
    const { opened, version, next_is_known } = this.#status;
    const last = this.#own.at(-1);
    if (last?.opened !== opened || last.version < version) return undefined;
    return last.version > version || !next_is_known ? last : undefined;
  }

  /**
   * What an Undo or a Redo says to the server. One that follows an own write names the change of that
   * write, as its answer had it. What a change of the page itself passed over was compared then, so
   * it is based on that one at least: neither the later changes that went with it nor what somebody
   * else did elsewhere just before are a reason to refuse it.
   */
  #takingBack({ name, follows, opened }: Waiting, input: Input): Input {
    const own = this.#own.filter((one) => historyOf(one.opened) === historyOf(opened));
    let { change } = input;
    if (change === undefined && follows !== undefined) {
      const last = own.at(-1);
      // An undo is done again, and everything else is undone.
      const fits = last?.number === follows && (name === "redo") === (last.name === "undo");
      change = fits ? last.change : undefined;
    }
    if (change === undefined) return input;
    const { based_on } = input as { based_on?: number };
    const at = own.findLast((one) => one.change === change)?.version ?? 0;
    return {
      ...input,
      change,
      ...(based_on !== undefined && { based_on: Math.max(based_on, at) }),
    };
  }

  /** Says that the budget is another one, after a refusal that may not be read yet. */
  #sayReplaced(lost: boolean) {
    const { text = "", refused } = this.#notice ?? {};
    const before = refused ? text.split(REPLACED)[0] : "";
    const now = `${before && `${before.trim()} `}${lost ? LOST : REPLACED}`;
    if (refused && (text === now || text.endsWith(LOST))) return;
    this.#replaced += 1;
    // Below zero, where no number of a write is.
    this.#notice = { id: -this.#replaced, text: now, refused: true, undo: undefined };
  }

  /** The budget of a connect is here. The notice of the connect tells it, now or with its answer. */
  #sayExpected(expects: Expected, lost: boolean) {
    expects.loaded = true;
    if (lost) this.#sayLost(expects);
    if (expects.answered) this.#expects = undefined;
  }

  /** Something was not saved in the budget before a connect. Its notice says that too. */
  #sayLost(expects: Expected) {
    if (expects.lost) return;
    expects.lost = true;
    if (expects.answered) this.#sayConnected(expects);
  }

  /**
   * The notice of a write. It has Undo, unless it is an undo itself: that one has Redo above. The
   * Undo waits in the queue from when it is pressed, so what is done next is sent after it. The
   * number of the change is filled in when its turn comes: see `#deliver`. One that is only in the
   * queue of a copy has no number yet, and no Undo.
   */
  #say(id: number, name: WriteName, result: WriteResult) {
    const { did, version } = result;
    const waits = onlyQueued(result);
    const basedOn = { opened: this.#status.opened, version };
    const back = () => void this.run("undo", {}, { basedOn }, id);
    const undo = name === "undo" || name === "redo" || waits ? undefined : back;
    this.#notice = { id, text: waits ? inTheQueue(did) : did, refused: false, undo };
  }

  /** Sends what waits, one at a time and in order. */
  async #send() {
    if (this.#sending) return;
    this.#sending = true;
    for (let one = this.#queue[0]; one && !this.#closed; one = this.#queue[0]) {
      const outcome = await this.#deliver(one);
      if (!outcome) break;
      this.#queue.shift();
      one.done(outcome);
      this.#settle(one, outcome);
    }
    this.#sending = false;
  }

  /** The server's answer to a write, however often it has to be asked. */
  async #deliver(one: Waiting): Promise<Outcome | undefined> {
    const sent = this.#rules.ask<Input>({ send: { key: one.key } });
    if (sent === "unknown") throw new Error("There is no such write.");
    if (sent.problem) return { problem: sent.problem };
    const before = this.#own.find(({ number }) => number === one.follows);
    if (one.follows !== undefined && !before) {
      return { problem: this.#unnumbered.has(one.follows) ? NOT_YET : NOT_SAVED };
    }
    const back = one.ofNotice ? before : undefined;
    if (back && !back.change) return { problem: NOT_SAVED };
    const basedOn = back ?? one.options.basedOn;
    let input: Input = {
      ...sent.ok,
      ...(back && { change: back.change }),
      patch: true,
      idempotency_key: one.key,
      ...(basedOn && { based_on: this.#basedOn(basedOn) }),
    };
    if (one.name === "undo" || one.name === "redo") input = this.#takingBack(one, input);
    for (let tries = 1; !this.#closed; tries += 1) {
      try {
        return (await this.#server.call(one.name, input, one.opened)) as Outcome;
      } catch {
        await this.#pause(tries);
      }
    }
    return undefined;
  }

  #settle(one: Waiting, outcome: Outcome) {
    const { result, problem, opened = "" } = outcome;
    const madeFor = historyOf(one.opened);
    /** Another budget is shown by now, and what became of the write says nothing about it. */
    const isOver = madeFor !== this.#status.history;
    if (problem) {
      const { basedOn } = one.options;
      if (problem.code === "stale" && basedOn?.writes !== undefined) this.#stale.add(basedOn);
      this.#status = this.#rules.must({ refused: { key: one.key } });
      if (this.#notice?.id === one.number) this.#notice = undefined;
      const { quiet = false } = one.options;
      if (isOver || (opened && historyOf(opened) !== madeFor)) {
        // Also of a form that tells its refusals itself: it closes with its budget.
        this.#lost = !isOver;
        const { notice, expects } = this.#connects ?? {};
        const connect = this.#expects ?? (notice === this.#notice?.id ? expects : undefined);
        if (connect) this.#sayLost(connect);
        else this.#sayReplaced(true);
      } else if (problem !== NOT_SAVED && !(typeof quiet === "function" ? quiet(problem) : quiet)) {
        this.#notice = { id: one.number, text: told(problem), refused: true, undo: undefined };
      }
    } else {
      const { version, patch, change } = result;
      const { number, name } = one;
      // One that is only in the queue has no version yet, and the one of the answer may be of somebody
      // else. The stream brings it like any other.
      if (onlyQueued(result)) this.#unnumbered.add(number);
      else {
        this.#own = [...this.#own.slice(-OWN), { number, name, opened, version, change }];
      }
      // Undoing later changes too takes a version for each. The stream has them one by one.
      const several = one.input.choice === "undo_later";
      this.#status = this.#rules.must({
        answer: { key: one.key, opened, version, patch: several ? undefined : patch },
      });
      // One that was closed, or followed by another, does not come back.
      const isLast = !one.told && one.number === this.#writes;
      if (!isOver && (this.#notice?.id === one.number || isLast)) {
        this.#say(one.number, one.name, result);
      }
    }
    this.#heard(opened);
    this.#moved();
  }

  /**
   * The version a form was opened on. The page's own writes that it showed are no surprise, as long as
   * nobody else's change is before them. A history gives a version once, whichever of its files is
   * served.
   */
  #basedOn({ opened, version, writes = Number.POSITIVE_INFINITY }: Seen): number {
    const history = historyOf(opened);
    const own = this.#own.filter(
      (one) => historyOf(one.opened) === history && one.number <= writes,
    );
    const versions = new Set(own.map((one) => one.version));
    let last = version;
    while (versions.has(last + 1)) last += 1;
    return last;
  }

  // ---- Following ----

  #follow() {
    this.#unfollow?.();
    this.#unfollow = this.#server.follow(this.#status.follow, this.#loaded, {
      connected: (is) => {
        if (is === this.#connected) return;
        this.#connected = is;
        if (is) {
          this.#wake();
          this.#looks.retry();
          // What was said while it was away is not said again on a main server.
          if (this.#asksSync || this.#syncing.shown) void this.#askSync();
        }
        this.#tell();
      },
      change: (data) => {
        this.#status = this.#rules.must(`{"event":${data}}`);
        this.#moved();
      },
      day: (today) => {
        this.#status = this.#rules.must({ day: { today } });
        // "Last synced today" is of yesterday by now.
        if (this.#syncing.shown) void this.#askSync();
        this.#moved();
      },
      sync: (view) => this.#hears(view),
      restart: () => this.#reload(),
    });
  }

  #load(loaded: Loaded): Status {
    const status = this.#rules.load(loaded);
    this.#loaded = loaded.opened;
    this.#files.add(loaded.opened);
    return status;
  }

  /**
   * An answer may be the first that is heard of another file: the budget is loaded again then. The
   * server says `<history>-before` for an answer of the file before, which is none to load.
   */
  #heard(opened: string | undefined) {
    if (!opened || opened.endsWith("-before") || this.#files.has(opened)) return;
    this.#files.add(opened);
    this.#reload();
  }

  async #reload() {
    if (this.#loading) return;
    this.#loading = true;
    this.#unfollow?.();
    for (let tries = 1; !this.#closed; tries += 1) {
      try {
        const loaded = await this.#server.snapshot();
        if (this.#closed) break;
        this.#missing = undefined;
        const { history } = this.#status;
        this.#status = this.#load(loaded);
        if (this.#status.history !== history) {
          // A write that still waits was made for the budget before, so it is not in this one.
          const lost = this.#lost || this.#queue.length > 0 || this.#unsaved.size > 0;
          if (this.#expects) this.#sayExpected(this.#expects, lost);
          else this.#sayReplaced(lost);
          this.#lost = false;
          this.#unsaved.clear();
          this.#settled.clear();
        }
        this.#follow();
        // The stream of the file before may have ended with this unsaid.
        if (this.#asksSync || this.#syncing.shown) void this.#askSync();
        break;
      } catch (error) {
        if (error instanceof NoBudget) {
          this.#missing = error.problem;
          this.#tell();
        }
        await this.#pause(tries);
      }
    }
    this.#loading = false;
    this.#moved();
  }

  /** Until the next try, or until the connection is back. */
  #pause(tries: number): Promise<void> {
    return new Promise((resolve) => {
      const done = () => {
        clearTimeout(timer);
        this.#pauses.delete(done);
        resolve();
      };
      const timer = setTimeout(done, waitBefore(tries));
      this.#pauses.add(done);
    });
  }

  #wake() {
    for (const done of [...this.#pauses]) done();
  }

  #moved() {
    if (this.#status.lost) this.#reload();
    this.#tell();
    this.#looks.moved(this.#status);
  }

  #tell() {
    for (const listener of [...this.#listeners]) listener();
  }
}
