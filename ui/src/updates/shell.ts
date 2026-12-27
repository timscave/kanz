/**
 * The updates of the app, as the desktop window has them (`desktop/src/updates/types.ts`). A page that
 * is not in that window has none, and shows nothing of them.
 */
import { createContext, useContext } from "react";

/** The release an update is to. */
export interface UpdateRelease {
  readonly version: string;
  /** What is new in it, Markdown. */
  readonly notes: string;
  readonly publishedAt: string | null;
  /** The size of what is downloaded, in bytes. */
  readonly size: number | null;
  /** The release's page on GitHub. */
  readonly page: string;
}

export type UpdateState =
  | { readonly kind: "unsupported"; readonly reason: string }
  | { readonly kind: "disabled" }
  | { readonly kind: "idle"; readonly checkedAt: string | null }
  | { readonly kind: "checking" }
  | ({ readonly kind: "available" } & UpdateRelease)
  | ({
      readonly kind: "downloading";
      readonly percent: number;
      readonly transferred: number;
      /** 0 until it is known. */
      readonly total: number;
    } & UpdateRelease)
  | ({ readonly kind: "ready" } & UpdateRelease)
  | ({ readonly kind: "installing" } & UpdateRelease)
  | ({
      readonly kind: "error";
      readonly stage: "download" | "install";
      readonly message: string;
      /** Where to get it by hand, when that helps. */
      readonly releasePage?: string;
    } & UpdateRelease);

export interface UpdateSettings {
  readonly enabled: boolean;
  /** The environment holds them off, so the switch cannot change. */
  readonly forcedOff: boolean;
}

export type CheckResult =
  | { readonly ok: true; readonly state: UpdateState }
  | { readonly ok: false; readonly message: string };

export type RestartResult =
  | { readonly ok: true }
  | { readonly ok: false; readonly message: string };

export interface UpdatesShell {
  read(): Promise<{ readonly version: string; readonly settings: UpdateSettings }>;
  /** Calls `listener` with the state there is, then with each new one. Gives what stops it. */
  onState(listener: (state: UpdateState) => void): () => void;
  check(): Promise<CheckResult>;
  download(): Promise<void>;
  retry(): Promise<void>;
  restart(): Promise<RestartResult>;
  setEnabled(enabled: boolean): Promise<UpdateSettings>;
}

const AT = "/shell/updates";

async function ask<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(AT + path, init);
  if (!response.ok) throw new Error(`The window answered ${response.status}`);
  return (await response.json()) as T;
}
const post = <T>(path: string, body?: unknown) =>
  ask<T>(path, { method: "POST", body: body === undefined ? undefined : JSON.stringify(body) });

const shell: UpdatesShell = {
  read: () => ask(""),
  onState(listener) {
    const source = new EventSource(`${AT}/events`);
    source.onmessage = ({ data }) => listener(JSON.parse(data as string) as UpdateState);
    return () => source.close();
  },
  check: () => post("/check"),
  download: () => post("/download"),
  retry: () => post("/retry"),
  restart: () => post("/restart"),
  setEnabled: (enabled) => post("/settings", { enabled }),
};

export const UpdatesContext = createContext<UpdatesShell | null>(
  globalThis.location?.protocol === "kanz:" ? shell : null,
);
export const useUpdatesShell = () => useContext(UpdatesContext);
