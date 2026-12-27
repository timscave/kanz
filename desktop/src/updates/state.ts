/**
 * The updater's state machine, with no I/O: `apply(machine, event)` is the design's transition
 * table (docs/architecture/updates.md, "The state machine"). An event that a state has no row for
 * leaves it as it is. What follows a transition (a check, a download) is `updater.ts`'s to do.
 */
import type { UpdateRelease, UpdateState } from "./types.ts";

export interface Machine {
  readonly state: UpdateState;
  /** The time of the last answered check, which `idle` shows; kept while it is not `idle`. */
  readonly checkedAt: string | null;
  /** While `checking` after a failed download: its release, which a failed check comes back to. */
  readonly failed?: UpdateRelease;
}

export type Event =
  /** The Settings toggle. */
  | { readonly type: "toggled"; readonly enabled: boolean }
  /** The timer, or Check now. */
  | { readonly type: "check" }
  /** GitHub answered: `found` is the update, or null for none. */
  | { readonly type: "checked"; readonly at: string; readonly found: UpdateRelease | null }
  /** The check did not get an answer: no network, a timeout, the rate limit, a 5xx… */
  | { readonly type: "check-failed"; readonly message: string }
  /** Download, from the UI; or the shell's own, for a download it already has or a Retry. */
  | { readonly type: "download" }
  | {
      readonly type: "progress";
      readonly percent: number;
      readonly transferred: number;
      readonly total: number;
    }
  /** The file is whole and its sha512 matched. */
  | { readonly type: "downloaded" }
  /** The download failed, or its sha512 did not match. */
  | { readonly type: "download-failed"; readonly message: string }
  | { readonly type: "restart" }
  /** The user dismissed the password dialog. */
  | { readonly type: "install-cancelled" }
  | {
      readonly type: "install-failed";
      readonly message: string;
      /** The release page, when the .deb can be installed by hand. */
      readonly releasePage?: string;
    }
  | { readonly type: "retry" };

/** How the updater starts: for good `unsupported`, else as the toggle says. */
export function initial(unsupported: string | null, enabled: boolean): Machine {
  const state: UpdateState =
    unsupported !== null
      ? { kind: "unsupported", reason: unsupported }
      : enabled
        ? { kind: "idle", checkedAt: null }
        : { kind: "disabled" };
  return { state, checkedAt: null };
}

const idle = (checkedAt: string | null): Machine => ({
  state: { kind: "idle", checkedAt },
  checkedAt,
});

/** What a state keeps of its release, and nothing of the state it was in. */
export function release(of: UpdateRelease): UpdateRelease {
  const { version, notes, publishedAt, size, page } = of;
  return { version, notes, publishedAt, size, page };
}

export function apply(machine: Machine, event: Event): Machine {
  const { state, checkedAt } = machine;
  const to = (next: UpdateState): Machine => ({ state: next, checkedAt });
  if (state.kind === "unsupported") return machine;

  if (event.type === "toggled") {
    if (!event.enabled) return state.kind === "disabled" ? machine : to({ kind: "disabled" });
    return state.kind === "disabled" ? idle(checkedAt) : machine;
  }

  switch (state.kind) {
    case "idle":
      return event.type === "check" ? to({ kind: "checking" }) : machine;
    case "checking":
      if (event.type === "check-failed") {
        // The update that did not download is still there to retry: it must not vanish.
        return machine.failed === undefined
          ? idle(checkedAt)
          : to({ kind: "error", ...machine.failed, stage: "download", message: event.message });
      }
      if (event.type === "checked") {
        return event.found === null
          ? idle(event.at)
          : { state: { kind: "available", ...release(event.found) }, checkedAt: event.at };
      }
      return machine;
    case "available":
      return event.type === "download"
        ? to({
            kind: "downloading",
            ...release(state),
            percent: 0,
            transferred: 0,
            total: state.size ?? 0,
          })
        : machine;
    case "downloading":
      if (event.type === "progress") {
        const percent = Math.min(100, Math.max(0, event.percent));
        const total = Math.max(0, event.total);
        const transferred = Math.min(Math.max(0, event.transferred), total || Infinity);
        return to({ ...state, percent, transferred, total });
      }
      if (event.type === "downloaded") return to({ kind: "ready", ...release(state) });
      if (event.type === "download-failed") {
        return to({
          kind: "error",
          ...release(state),
          stage: "download",
          message: event.message,
        });
      }
      return machine;
    case "ready":
      return event.type === "restart" ? to({ kind: "installing", ...release(state) }) : machine;
    case "installing":
      if (event.type === "install-cancelled") return to({ kind: "ready", ...release(state) });
      if (event.type === "install-failed") {
        return to({
          kind: "error",
          ...release(state),
          stage: "install",
          message: event.message,
          ...(event.releasePage === undefined ? {} : { releasePage: event.releasePage }),
        });
      }
      return machine;
    case "error":
      if (state.stage === "download" && (event.type === "retry" || event.type === "check")) {
        return { ...to({ kind: "checking" }), failed: release(state) };
      }
      if (state.stage === "install" && event.type === "retry") {
        return to({ kind: "ready", ...release(state) });
      }
      return machine;
    default:
      // `disabled`: nothing but the toggle moves it.
      return machine;
  }
}
