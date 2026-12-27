/** What the update button and Settings share: the state, what they ask, and how it is all said. */
import { useEffect, useRef, useState } from "react";
import type { UpdateRelease, UpdateState, UpdatesShell } from "./shell";

/** How long the answer to a refused restart, or a failure that has just come, stays. */
export const NOTE_MS = 5000;

/** What the button shows: a state with a release, or the check that follows a failed download. */
export type Seen =
  | Extract<UpdateState, { version: string }>
  | ({ readonly kind: "checking" } & UpdateRelease);

/** What is seen after `before` when the window says `next`. Null shows nothing. */
export function seenAfter(before: Seen | null, next: UpdateState): Seen | null {
  if ("version" in next) return next;
  // Retry checks first. The button stays meanwhile, so that it keeps the pointer and the focus.
  if (next.kind === "checking" && (before?.kind === "error" || before?.kind === "checking")) {
    const { version, notes, publishedAt, size, page } = before;
    return { kind: "checking", version, notes, publishedAt, size, page };
  }
  return null;
}

/** A whole number from 0 to 100. */
export function shownPercent(percent: number): number {
  return Number.isNaN(percent) ? 0 : Math.floor(Math.min(100, Math.max(0, percent)));
}

const MB = 1_000_000;
const decimalsFor = (bytes: number) => (bytes >= 10 * MB ? 0 : 1);
const inMb = (bytes: number, decimals: number) => (Math.max(0, bytes) / MB).toFixed(decimals);

/** `91 MB`, or `9.1 MB` under 10. */
export const megabytes = (bytes: number): string => `${inMb(bytes, decimalsFor(bytes))} MB`;

/** `37 of 91 MB`, or the percentage while the whole is not known. */
export function progressOf(state: Extract<UpdateState, { kind: "downloading" }>): string {
  if (state.total <= 0) return `${shownPercent(state.percent)}%`;
  const decimals = decimalsFor(state.total);
  const factor = 10 ** decimals;
  const done = Math.max(0, Math.min(state.transferred, state.total));
  // Rounded down, so that it never says the whole before it is there.
  const so = (Math.floor((done / MB) * factor) / factor).toFixed(decimals);
  return `${so} of ${inMb(state.total, decimals)} MB`;
}

/** `19 December`, with the year when it is not this one. */
export function releasedOn(iso: string | null, now = new Date()): string | null {
  const date = new Date(iso ?? Number.NaN);
  if (Number.isNaN(date.getTime())) return null;
  const year = date.getFullYear() === now.getFullYear() ? undefined : "numeric";
  return date.toLocaleDateString("en-GB", { day: "numeric", month: "long", year });
}

/** The name of the button: the state, and what a press does. */
export function buttonName(state: Seen): string {
  const name = `Kanz ${state.version}`;
  switch (state.kind) {
    case "available":
      return `Download ${name}`;
    case "downloading":
      return `Downloading ${name}: ${shownPercent(state.percent)}%`;
    case "ready":
      return `Restart to update to ${name}`;
    case "installing":
      return `Installing ${name}…`;
    case "checking":
      return `Looking for ${name} again…`;
    case "error":
      return `${name} did not ${state.stage}: ${state.message}. Retry`;
  }
}

/** The title of what opens over it. The version is on the line under it. */
export function noteTitle(state: Seen): string {
  switch (state.kind) {
    case "available":
      return "Update available. Click to download.";
    case "downloading":
      return "Downloading the update";
    case "ready":
      return "Update downloaded. Click to restart.";
    case "installing":
      return "Installing the update…";
    case "checking":
      return "Looking for the update again…";
    case "error":
      return `The update did not ${state.stage}. Click to retry.`;
  }
}

/** What the button shows: what the window says now, then each change. */
export function useSeen(shell: UpdatesShell): Seen | null {
  const [seen, setSeen] = useState<Seen | null>(null);
  useEffect(() => shell.onState((next) => setSeen((before) => seenAfter(before, next))), [shell]);
  return seen;
}

/**
 * What the buttons ask, one at a time: a double click does not restart twice. `note` is why a restart
 * was refused, for a while.
 */
export function useUpdateActions(shell: UpdatesShell) {
  const pending = useRef(false);
  const [note, setNote] = useState<string | null>(null);
  useEffect(() => {
    if (note === null) return;
    const timer = setTimeout(() => setNote(null), NOTE_MS);
    return () => clearTimeout(timer);
  }, [note]);

  async function once(request: () => Promise<void>) {
    if (pending.current) return;
    pending.current = true;
    setNote(null);
    try {
      await request();
    } finally {
      pending.current = false;
    }
  }

  return {
    note,
    download: () => once(() => shell.download()).catch(() => {}),
    // When it is refused, what went wrong stays there, to be tried again.
    retry: () => once(() => shell.retry()).catch(() => {}),
    restart: () =>
      once(async () => {
        const result = await shell.restart();
        if (!result.ok) setNote(result.message);
      }).catch(() => setNote("Could not restart to update")),
  };
}

export type UpdateActions = ReturnType<typeof useUpdateActions>;

/** What a press does in a state. Undefined while there is nothing to press. */
export function actionOf(state: Seen, actions: UpdateActions): (() => Promise<void>) | undefined {
  if (state.kind === "available") return actions.download;
  if (state.kind === "ready") return actions.restart;
  if (state.kind === "error") return actions.retry;
  return undefined;
}
