/** What the page and the window say to each other about updates. `ui/src/updates/types.ts` has the same. */

/** The release an update is to, as the popover shows it. */
export interface UpdateRelease {
  readonly version: string;
  /** What is new in it, Markdown. */
  readonly notes: string;
  /** When GitHub published it, ISO 8601, or null. */
  readonly publishedAt: string | null;
  /** The size of the file this install downloads, in bytes, or null. */
  readonly size: number | null;
  /** The release's page on GitHub. */
  readonly page: string;
}

export type UpdateState =
  | { readonly kind: "unsupported"; readonly reason: string }
  | { readonly kind: "disabled" }
  | { readonly kind: "idle"; readonly checkedAt: string | null }
  | { readonly kind: "checking" }
  /** Found, and waiting for Download. */
  | ({ readonly kind: "available" } & UpdateRelease)
  | ({
      readonly kind: "downloading";
      readonly percent: number;
      /** Bytes so far, and of the whole file (0 until electron-updater says). */
      readonly transferred: number;
      readonly total: number;
    } & UpdateRelease)
  | ({ readonly kind: "ready" } & UpdateRelease)
  | ({ readonly kind: "installing" } & UpdateRelease)
  | ({
      readonly kind: "error";
      readonly stage: "download" | "install";
      readonly message: string;
      /** The release page, when the .deb can be installed by hand. */
      readonly releasePage?: string;
    } & UpdateRelease);

export interface UpdateSettings {
  readonly enabled: boolean;
  /** `KANZ_UPDATES=off`: the switch is shown off and cannot be changed. */
  readonly forcedOff: boolean;
}

export type CheckResult =
  | { readonly ok: true; readonly state: UpdateState }
  | { readonly ok: false; readonly message: string };

export type RestartResult =
  | { readonly ok: true }
  | {
      readonly ok: false;
      readonly reason: "cancelled" | "failed";
      readonly message: string;
    };

/** What answers the page: the updater (`updater.ts`). */
export interface UpdatesPort {
  state(): UpdateState;
  /** Calls `listener` with each new state. Gives the function that stops it. */
  onState(listener: (state: UpdateState) => void): () => void;
  check(): Promise<CheckResult>;
  /** Downloads the update that `available` offers. Anything else is left as it is. */
  download(): void;
  retry(): void;
  restart(): Promise<RestartResult>;
  settings(): UpdateSettings;
  setEnabled(enabled: boolean): UpdateSettings;
}
