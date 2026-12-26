import { useCallback, useEffect, useRef, useState } from "react";
import type {
  Amount,
  Conflict,
  ConflictList,
  Keep,
  Problem,
  Reads,
  SettingsView,
  Status,
  SyncView,
  WriteResult,
  Writes,
} from "../api/generated";
import { useFromStore, useStore } from "./context";
import type { Look, Shown } from "./Looks";
import type { RulesAnswer } from "./rules";
import {
  type CalendarMonth,
  type DayNames,
  type FileRead,
  isFileRead,
  type LookOptions,
  type MemoryRead,
  type MonthNames,
  type Outcome,
  type Seen,
  type Settling,
  type Store,
  type WriteName,
} from "./Store";
import type { Input, Operation, Server } from "./server";

/** An answer the page has at once: the data, or why there is none. */
export type Known<T> =
  | { readonly data: T; readonly problem?: undefined; readonly waiting: false }
  | { readonly data?: undefined; readonly problem: Problem; readonly waiting: false };

/** An answer from the file. While the next one is on its way it holds the last. */
export interface Asked<T> {
  readonly data: T | undefined;
  readonly problem: Problem | undefined;
  readonly waiting: boolean;
  /** What it was asked at, for the `basedOn` of a write on what it shows. */
  readonly seen?: Shown;
}

export type Answered<Name extends keyof Reads> = Name extends MemoryRead
  ? Known<Reads[Name]["result"]>
  : Asked<Reads[Name]["result"]>;

function known<T>(answer: RulesAnswer<T>): Known<T> {
  if (answer === "unknown") throw new Error("The rules do not know this read.");
  return answer.problem
    ? { problem: answer.problem, waiting: false }
    : { data: answer.ok, waiting: false };
}

const NOTHING: Look = { data: undefined, problem: undefined, waiting: false };

/** What the server answers to a question while the component is on the screen. */
function useLook(
  name: Operation,
  input: Input | undefined,
  { keeps, ...options }: LookOptions & { readonly keeps: boolean },
): Look {
  const store = useStore();
  const key = input && JSON.stringify(input);
  const look = useFromStore((from) => (input ? from.look(name, input) : NOTHING));
  // biome-ignore lint/correctness/useExhaustiveDependencies: `key` is the input
  useEffect(() => (input ? store.openLook(name, input, options) : undefined), [store, name, key]);

  const last = useRef<Look>(NOTHING);
  useEffect(() => {
    if (look.data !== undefined) last.current = look;
  }, [look]);
  const isFirst = look.data === undefined && look.problem === undefined && look.waiting;
  return keeps && isFirst && last.current.data !== undefined
    ? { ...last.current, waiting: true }
    : look;
}

/**
 * The answer of a read, drawn again when it changes. Most come from the budget in memory, at once.
 * `find_transactions`, `list_changes`, `get_change` and `explain` come from the server: `data` is
 * nothing at first, and `waiting` says that another answer is on its way.
 */
export function useRead<Name extends keyof Reads>(
  name: Name,
  input: Reads[Name]["input"],
): Answered<Name> {
  const file = isFileRead(name);
  const answer = useFromStore((store) =>
    file ? undefined : store.read(name as MemoryRead, input as Reads[MemoryRead]["input"]),
  );
  // A list keeps its lines while the next one is found. One change is never shown for another.
  const look = useLook(name, file ? (input as Input) : undefined, { keeps: name !== "get_change" });
  return (answer ? known(answer) : look) as Answered<Name>;
}

const LISTS = { find_transactions: "transactions", list_changes: "changes" } as const;
type ListName = keyof typeof LISTS;
type LineOf<Name extends ListName> = Name extends "find_transactions"
  ? Reads["find_transactions"]["result"]["transactions"][number]
  : Reads["list_changes"]["result"]["changes"][number];

export interface Lines<Name extends ListName> extends Asked<Reads[Name]["result"]> {
  /** The lines so far, newest first. */
  readonly lines: readonly LineOf<Name>[];
  /** Asks for more, when there are. For the `onEnd` of a `VirtualList`. */
  readonly more: () => void;
}

/** The most the server answers with at once. */
const PAGE = 500;
const FIRST = 100;
const TIMES = 5;

/**
 * The first lines of a list, as one answer however many pages it takes. Pages of two files are no
 * answer: it is asked again.
 */
const inPages =
  (count: number, call: Server["call"]): Server["call"] =>
  async (name, input) => {
    const list = LISTS[name as ListName];
    const page = (offset: number) =>
      call(name, { ...input, limit: Math.min(PAGE, count - offset), offset });
    const first = await page(0);
    if (first.problem) return first;
    const whole = first.result as Record<string, unknown>;
    if (!whole.next) return first;
    const { all, count: found = all } = whole as { all: number; count?: number };
    const offsets = [];
    for (let at = PAGE; at < Math.min(count, found); at += PAGE) offsets.push(at);
    const rest = await Promise.all(offsets.map(page));
    const lines = new Map<number, unknown>();
    const { opened } = first;
    for (const { result, problem, opened: of } of [first, ...rest]) {
      if (of !== opened) throw new Error("The budget file changed in between.");
      if (problem) return { problem, opened };
      // A line that moved to the next page meanwhile is there once.
      for (const line of (result as Record<string, { id: number }[]>)[list] ?? []) {
        lines.set(line.id, line);
      }
    }
    const { next } = (rest.at(-1)?.result ?? whole) as { next?: number };
    return { result: { ...whole, [list]: [...lines.values()], next }, opened };
  };

/**
 * A list of any length: the first hundred lines, and more as `more` asks for them.
 *
 *     const { data, lines, more } = useLines("find_transactions", { show });
 */
export function useLines<Name extends ListName>(
  name: Name,
  input: Omit<Reads[Name]["input"], "limit" | "offset">,
): Lines<Name> {
  const store = useStore();
  const key = JSON.stringify(input);
  const [asked, setAsked] = useState({ key, count: FIRST });
  const count = asked.key === key ? asked.count : FIRST;
  const look = useLook(
    name,
    { ...input, count },
    {
      keeps: true,
      ask: (_, { count: _count, ...rest }) => inPages(count, store.call)(name, rest),
    },
  ) as Asked<Reads[Name]["result"]>;
  const lines = (look.data as Record<string, unknown> | undefined)?.[LISTS[name]];
  return {
    ...look,
    lines: (lines as readonly LineOf<Name>[] | undefined) ?? NO_LINES,
    more: () => {
      if (look.data?.next && !look.waiting) setAsked({ key, count: count * TIMES });
    },
  };
}
const NO_LINES: readonly never[] = [];

export interface Preview {
  /** What it would do: its sentence and its effect. */
  readonly result: WriteResult | undefined;
  /** Why it would be refused. */
  readonly problem: Problem | undefined;
  readonly waiting: boolean;
}
const NO_PREVIEW: Preview = { result: undefined, problem: undefined, waiting: false };

const dryRun =
  (call: Server["call"]): Server["call"] =>
  (name, input) =>
    call(name, { ...input, dry_run: true });

/**
 * What a write would do, for a form that shows it before it is sent. Nothing is changed. Without an
 * input there is nothing to tell yet.
 *
 *     const { result } = usePreview("assign", ready ? { category, amount } : undefined);
 */
export function usePreview<Name extends WriteName>(
  name: Name,
  input: Writes[Name] | undefined,
): Preview {
  const store = useStore();
  const answer = useFromStore((from) => (input ? from.preview(name, input) : undefined));
  const asks = answer === "unknown" ? (input as Input) : undefined;
  const look = useLook(name, asks, { keeps: true, ask: dryRun(store.call) });
  if (answer === undefined) return NO_PREVIEW;
  if (answer === "unknown") {
    return { ...look, result: look.data as WriteResult | undefined };
  }
  return { result: answer.ok, problem: answer.problem, waiting: false };
}

/**
 * Runs a write. It shows at once when the page can tell what it does, and the notice says it.
 *
 *     const run = useWrite();
 *     const sent = run("assign", { category: 14, add: "120+35.50" });
 *     if (sent.predicted || (await sent).result) close();
 *
 * An answer that comes when another budget is shown is never told: the form that waits for it is
 * closed, and a number in it may stand for another record (R52).
 */
export function useWrite(): Store["run"] {
  const store = useStore();
  return useCallback(
    (name, input, options) => {
      const { history } = store.status();
      const sent = store.run(name, input, options);
      const told = new Promise<Outcome>((done) => {
        sent.then((outcome) => {
          if (store.status().history === history) done(outcome);
        });
      });
      return Object.assign(told, { predicted: sent.predicted });
    },
    [store],
  );
}

/**
 * Says that something is typed in a form and not saved yet. When another budget takes the place of
 * this one, the form closes and the notice says that it is gone. A `useDraft` says it itself.
 */
export function useUnsaved(is: boolean) {
  const store = useStore();
  useEffect(() => (is ? store.unsaved() : undefined), [store, is]);
}

/** The file, the connected apps, the limits and the backups. Asked each time it is shown. */
export const useStatus = (): Asked<Status> =>
  useLook("get_status", {}, { keeps: true, fresh: true }) as Asked<Status>;

/** Does what is about the file and the connected apps. `useStatus` shows what became of it. */
export const useAdmin = (): Store["admin"] => useStore().admin;

/** How this machine follows its main server. Nothing until the server said so. */
export function useSync(): SyncView | undefined {
  const store = useStore();
  useEffect(() => store.openSync(), [store]);
  return useFromStore((from) => from.sync());
}

/**
 * What a form for connecting and disconnecting needs. `joining` is the connect that is under way or
 * was refused, and `chooseFile` is only there in a window that can tell the path of a file.
 */
export function useMainServer() {
  const store = useStore();
  const { syncNow, connectMain, disconnectMain, forgetJoining, watchJoining, chooseFile } = store;
  const joining = useFromStore((from) => from.joining());
  return { joining, syncNow, connectMain, disconnectMain, forgetJoining, watchJoining, chooseFile };
}

export interface Conflicts {
  /** The newest change first. Nothing until the server has answered. */
  readonly list: readonly Conflict[] | undefined;
  readonly problem: Problem | undefined;
  /** The choice that is on its way. No other one is taken meanwhile. */
  readonly settling: Settling | undefined;
  /** Keeps one of the two sides, as the list shows them. */
  readonly settle: (conflict: Conflict, keep: Keep) => void;
  /** Whether it is gone because of a choice in this page. */
  readonly wasSettledHere: (conflict: number) => boolean;
}

/** What was set aside, for a person to choose about. */
export function useConflicts(): Conflicts {
  const store = useStore();
  const { data, problem, seen } = useLook("list_conflicts", {}, { keeps: false });
  const settling = useFromStore((from) => from.settling());
  const all = data as ConflictList | undefined;
  const version = all?.version;
  const opened = seen?.opened;
  const settle = useCallback(
    (conflict: Conflict, keep: Keep) => {
      // Once it is settled its buttons are there until the next one has taken its place.
      if (version === undefined || opened === undefined) return;
      if (!store.wasSettledHere(conflict.conflict)) {
        void store.settle(conflict, keep, { version, opened });
      }
    },
    [store, version, opened],
  );
  const { wasSettledHere } = store;
  return { list: all?.conflicts, problem, settling, settle, wasSettledHere };
}

/** What had been seen when the form was opened, for the `basedOn` of its write. */
export function useOpened(): Seen {
  const store = useStore();
  return useState(() => store.seen())[0];
}

/** The same, for a form that is always on the screen: call it when the typing starts. */
export const useSeen = (): (() => Seen) => {
  const store = useStore();
  return useCallback(() => store.seen(), [store]);
};

export type Typed =
  | { readonly amount: Amount; readonly problem?: undefined }
  | { readonly amount?: undefined; readonly problem: Problem };

/** Reads an amount or a sum as it is typed, in the format of Settings. */
export function useAmount(text: string): Typed {
  const answer = known(useFromStore((store) => store.amount(text)));
  return answer.problem ? { problem: answer.problem } : { amount: answer.data };
}

/** The currency, the formats and the first day of the week. */
export const useSettings = (): SettingsView => must(useRead("get_settings", {}));

/** Today, as the server's clock has it: `2026-12-15`. */
export const useToday = (): string => useFromStore((store) => store.status().today);

/** A day in words, for a `DateField`. Nothing for a text that is no date. */
export const useDay = (date: string): DayNames | undefined =>
  known(useFromStore((store) => store.day(date))).data;

/** A month in words, with the ones before and after it. This month when none is given. */
export const useMonth = (month?: string): MonthNames | undefined =>
  known(useFromStore((store) => store.month(month))).data;

/** Months in a row, in words: this one and the ones after it, or from another. */
export const useMonths = (count: number, from?: string): readonly CalendarMonth[] =>
  must(known(useFromStore((store) => store.months(count, from))));

/** Whether the server is there, and how many writes wait for it. */
export function useConnection(): { readonly connected: boolean; readonly waiting: number } {
  return {
    connected: useFromStore((store) => store.connected()),
    waiting: useFromStore((store) => store.waiting()),
  };
}

export type { FileRead };

function must<T>(answer: Known<T>): T {
  if (answer.problem) throw new Error(answer.problem.message);
  return answer.data;
}
