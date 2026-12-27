import { type Problem, ROUTES, type SyncView } from "../api/generated";

export type Operation = keyof typeof ROUTES;
export type Input = Readonly<Record<string, unknown>>;

/** What a server answers. A connection that is lost is no answer, but an error. */
export type Reply = {
  /** The opening of a file that it is of. */
  readonly opened?: string | undefined;
} & (
  | { readonly result: unknown; readonly problem?: undefined }
  | { readonly problem: Problem; readonly result?: undefined }
);

/** A budget as it came, not read yet. */
export interface Loaded {
  /**
   * Which opening of a budget file it is of, as `<history>-<random>`. The server may change to another
   * file. A number stands for the same record for as long as the first part is the same.
   */
  readonly opened: string;
  readonly start: Uint8Array;
}

/** The history that an opening is of: the first part of it. */
export const historyOf = (opened: string): string => opened.split("-", 1)[0] ?? "";

/** What comes while the event stream is followed. */
export interface Follower {
  /** The stream is there, or is lost and being looked for. */
  readonly connected: (is: boolean) => void;
  /** The data of a change, as it came. */
  readonly change: (data: string) => void;
  readonly day: (today: string) => void;
  /** How this machine follows its main server, as `get_sync` says it. */
  readonly sync: (view: SyncView) => void;
  /** The version is too old, or of another file: load the snapshot again. The stream has ended. */
  readonly restart: () => void;
}

/** The server is there and has no budget to show. The problem says why, and what to do. */
export class NoBudget extends Error {
  constructor(readonly problem: Problem) {
    super(problem.message);
  }
}

/** What the store asks of the server that holds the budget. */
export interface Server {
  /** Fails with `NoBudget` when the server says that it has none. */
  readonly snapshot: () => Promise<Loaded>;
  /** Follows the changes after a version of a file, until the function it gives back is called. */
  readonly follow: (after: number, opened: string, follower: Follower) => () => void;
  /** `opened` is the file that the numbers of a write are of. */
  readonly call: (name: Operation, input: Input, opened?: string) => Promise<Reply>;
  /**
   * Has a person choose a file, and gives its path. Only a window that can tell a path has it: a
   * browser never does.
   */
  readonly chooseFile?: (() => Promise<string | undefined>) | undefined;
}

const isProblem = (body: unknown): body is Problem =>
  typeof body === "object" && body !== null && "code" in body && "message" in body;

/** The path of an operation with its fields in it, and the fields that are left. */
export function route(name: Operation, input: Input): { path: string; rest: Input } {
  const rest: Record<string, unknown> = { ...input };
  const path = ROUTES[name].path.replace(/\{(\w+)\}/g, (_, field: string) => {
    const value = rest[field];
    delete rest[field];
    return encodeURIComponent(String(value));
  });
  return { path, rest };
}

/** An operation of a month is at the address of the month: this one when none was given. */
export function withMonth(name: Operation, input: Input, today: string): Input {
  if (!ROUTES[name].path.includes("{month}") || input.month) return input;
  return { ...input, month: today.slice(0, "2026-12".length) };
}

function query(fields: Input): string {
  const given = Object.entries(fields).filter(([, value]) => value !== undefined && value !== null);
  const text = new URLSearchParams(given.map(([name, value]) => [name, String(value)])).toString();
  return text && `?${text}`;
}

const FIRST_WAIT = 250;
const LONGEST_WAIT = 4000;
/** How long to wait before the next try, longer each time. */
export const waitBefore = (tries: number): number =>
  Math.min(FIRST_WAIT * 2 ** Math.max(0, tries - 1), LONGEST_WAIT);

const OPENED = "kanz-opened";

/** Asks the desktop window, which answers at an address of its own (`desktop/src/protocol.ts`). */
async function chooseFile(): Promise<string | undefined> {
  const response = await fetch("/shell/choose-file", { method: "POST" });
  if (!response.ok) return undefined;
  const { file } = (await response.json()) as { readonly file: string | null };
  return file ?? undefined;
}

/** `kanz serve`, at the address the page came from. Whoever hosts the page adds the token (D4). */
export const httpServer: Server = {
  chooseFile: globalThis.location?.protocol === "kanz:" ? chooseFile : undefined,

  async snapshot() {
    const response = await fetch("/v1/snapshot");
    if (!response.ok) {
      const body: unknown = await response.json().catch(() => undefined);
      if (isProblem(body) && body.code === "no_budget") throw new NoBudget(body);
      throw new Error(`The budget cannot be loaded: ${response.status}`);
    }
    const opened = response.headers.get(OPENED) ?? "";
    return { opened, start: new Uint8Array(await response.arrayBuffer()) };
  },

  async call(name, input, madeFor) {
    const { method } = ROUTES[name];
    const { path, rest } = route(name, input);
    const response = await (method === "GET"
      ? fetch(path + query(rest))
      : fetch(path, {
          method,
          headers: { "content-type": "application/json", ...(madeFor && { [OPENED]: madeFor }) },
          body: JSON.stringify(rest),
        }));
    // What is no answer of Kanz (a proxy with no server behind it) counts as a lost connection.
    const body: unknown = await response.json();
    const opened = response.headers.get(OPENED) ?? undefined;
    if (response.ok) return { result: body, opened };
    if (isProblem(body)) return { problem: body, opened };
    throw new Error(`${name} got no answer: ${response.status}`);
  },

  follow(after, opened, follower) {
    let version = after;
    const file = opened && `&opened=${opened}`;
    let tries = 0;
    let source: EventSource;
    let timer: ReturnType<typeof setTimeout> | undefined;

    const open = () => {
      source = new EventSource(`/v1/events?after=${version}${file}`);
      source.onopen = () => {
        tries = 0;
        follower.connected(true);
      };
      source.addEventListener("change", (event) => {
        version = Number(event.lastEventId);
        follower.change(event.data);
      });
      source.addEventListener("day", (event) => follower.day(JSON.parse(event.data).today));
      source.addEventListener("sync", (event) => follower.sync(JSON.parse(event.data)));
      source.addEventListener("restart", () => {
        source.close();
        follower.restart();
      });
      source.onerror = () => {
        follower.connected(false);
        // It tries again by itself, but not after an answer that is no stream.
        if (source.readyState !== EventSource.CLOSED) return;
        tries += 1;
        timer = setTimeout(open, waitBefore(tries));
      };
    };
    open();
    return () => {
      clearTimeout(timer);
      source.close();
    };
  },
};
