import { useState } from "react";
import type { Conflict, Conflicts } from "../../store";

/** The conflict that is open, as the person has it in front of them. */
export interface OpenConflict {
  readonly conflict: Conflict;
  /** Its place in the list. The one that is there once it is settled is the next one. */
  readonly at: number;
  /**
   * `changed` when it is not what it was when it was opened, and `gone` when it was settled elsewhere.
   * Neither is what the person has read, so the focus leaves the buttons.
   */
  readonly is: "open" | "changed" | "gone";
  /** Another number each time it is not what it was. What shows it is drawn anew with it. */
  readonly turn: number;
}

/** What a person reads of it. A day later the same moment has other words, and nothing has changed. */
const readOf = ({ message, next, mine, theirs, theirs_leaves, choices, ...rest }: Conflict) =>
  JSON.stringify([
    message,
    next,
    mine.did,
    mine.leaves,
    theirs.map(({ did, when }) => [did, when.at]),
    theirs_leaves,
    choices,
    rest.cannot_keep,
    rest.with.map(({ conflict, did, then }) => [conflict, did, then]),
  ]);

/** What is open once the list, the address or a choice is another one. */
function after(
  held: OpenConflict | undefined,
  open: number | undefined,
  { list, settling, wasSettledHere }: Conflicts,
): OpenConflict | undefined {
  const last = held?.conflict.conflict === open ? held : undefined;
  if (open === undefined || !list) return last;
  // Until it is known what came of the choice it stays as it was chosen about.
  if (last && settling?.conflict === open) return last;
  const at = list.findIndex((one) => one.conflict === open);
  const conflict = list[at];
  if (!conflict) {
    if (!last || last.is === "gone" || wasSettledHere(open)) return last;
    return { ...last, is: "gone", turn: last.turn + 1 };
  }
  if (!last) return { conflict, at, is: "open", turn: 0 };
  if (last.conflict === conflict && last.at === at) return last;
  if (last.is !== "gone" && readOf(last.conflict) === readOf(conflict)) {
    return { ...last, conflict, at };
  }
  return { conflict, at, is: "changed", turn: last.turn + 1 };
}

/**
 * Keeps what is open while it is settled, also once it has left the list. Nothing when there is no such
 * conflict.
 */
export function useOpenConflict(
  open: number | undefined,
  conflicts: Conflicts,
): OpenConflict | undefined {
  const [held, setHeld] = useState<OpenConflict>();
  const now = after(held, open, conflicts);
  if (now !== held) setHeld(now);
  return now;
}

/** The one that is in the place of one that is gone. */
export const nextTo = ({ at }: OpenConflict, list: readonly Conflict[]): Conflict | undefined =>
  list[Math.min(at, list.length - 1)];
