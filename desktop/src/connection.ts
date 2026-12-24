/**
 * The life of the app's connection to its server:
 *
 *   connecting ──> connected ──(the server is lost)──> connecting, after a pause
 *       │                                                  │
 *       └──────────────> failed <──(lost too often)────────┘     failed ──(retry)──> connecting
 *
 * and `close` ends it from anywhere, stopping the server if the app started it.
 */
import { setTimeout as sleep } from "node:timers/promises";
import type { Server, ServerInfo } from "./server.ts";

export type State =
  | { readonly kind: "idle" }
  | { readonly kind: "connecting" }
  | { readonly kind: "connected"; readonly server: Server }
  | { readonly kind: "failed"; readonly message: string }
  | { readonly kind: "closed" };

export interface Dependencies {
  connect(): Promise<Server>;
  healthy(info: ServerInfo): Promise<boolean>;
  changed(state: State): void;
  pause?(ms: number): Promise<unknown>;
  now?(): number;
}

/** The pause before each attempt to bring a lost server back. After the last one, the app says so. */
export const PAUSES = [250, 1000];
/** A server that ran for this long before it was lost gets all its attempts again. */
export const STEADY_MS = 60_000;
/** How many checks in a row must go unanswered before a server counts as lost. */
export const MISSES = 3;

export class Connection {
  #state: State = { kind: "idle" };
  #pending: Promise<void> = Promise.resolve();
  #waiting: ((server: ServerInfo | null) => void)[] = [];
  #attempts = 0;
  #since = 0;
  #misses = 0;
  #checking = false;
  readonly #deps: Dependencies;
  readonly #pause: (ms: number) => Promise<unknown>;
  readonly #now: () => number;

  constructor(deps: Dependencies) {
    this.#deps = deps;
    this.#pause = deps.pause ?? sleep;
    this.#now = deps.now ?? Date.now;
  }

  get state(): State {
    return this.#state;
  }

  /** Where to send requests. While the server starts, the answer waits for it. */
  server(): Promise<ServerInfo | null> {
    const state = this.#state;
    if (state.kind === "connected") return Promise.resolve(state.server.info);
    if (state.kind === "failed" || state.kind === "closed") return Promise.resolve(null);
    return new Promise((resolve) => this.#waiting.push(resolve));
  }

  start(): void {
    if (this.#state.kind === "idle") this.#connect();
  }

  retry(): void {
    if (this.#state.kind !== "failed") return;
    this.#attempts = 0;
    this.#connect();
  }

  /** One health check: how a server that this app did not start is noticed missing. */
  async check(): Promise<void> {
    const state = this.#state;
    if (state.kind !== "connected" || this.#checking) return;
    this.#checking = true;
    const answered = await this.#deps.healthy(state.server.info);
    this.#checking = false;
    if (this.#state !== state) return;
    this.#misses = answered ? 0 : this.#misses + 1;
    const gone = !answered && state.server.gone();
    if (gone || this.#misses >= MISSES) this.#lost(state.server, "It stopped answering.");
  }

  async close(): Promise<void> {
    const state = this.#state;
    if (state.kind !== "closed") this.#set({ kind: "closed" });
    if (state.kind === "connected") this.#pending = state.server.stop();
    await this.#pending;
  }

  /** Asked again after every wait: `close` may have been called during it. */
  #closed(): boolean {
    return this.#state.kind === "closed";
  }

  #set(state: State): void {
    this.#state = state;
    if (state.kind !== "connecting") {
      const info = state.kind === "connected" ? state.server.info : null;
      for (const resolve of this.#waiting.splice(0)) resolve(info);
    }
    this.#deps.changed(state);
  }

  #lost(server: Server, said: string): void {
    if (this.#state.kind !== "connected" || this.#state.server !== server) return;
    if (this.#now() - this.#since >= STEADY_MS) this.#attempts = 0;
    // A server of ours that hangs still holds the data directory, so it is stopped first.
    this.#again(`The server stopped and did not stay up.\n${said}`, () => server.stop());
  }

  #again(message: string, first = async () => {}): void {
    const pause = PAUSES[this.#attempts];
    if (pause === undefined) {
      this.#pending = first();
      this.#set({ kind: "failed", message });
      return;
    }
    this.#attempts += 1;
    this.#connect(async () => {
      await first();
      await this.#pause(pause);
    });
  }

  #connect(first?: () => Promise<void>): void {
    this.#set({ kind: "connecting" });
    const recovering = first !== undefined;
    this.#pending = (async () => {
      try {
        await first?.();
        if (this.#closed()) return;
        const server = await this.#deps.connect();
        // The app was closed while the server was starting.
        if (this.#closed()) return await server.stop();
        this.#misses = 0;
        this.#since = this.#now();
        this.#set({ kind: "connected", server });
        server.onExit((said) => this.#lost(server, said));
      } catch (error) {
        if (this.#closed()) return;
        const message = error instanceof Error ? error.message : String(error);
        if (recovering) this.#again(message);
        else this.#set({ kind: "failed", message });
      }
    })();
  }
}
