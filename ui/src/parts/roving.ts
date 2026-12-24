/** The buttons of the rows in a list, from the top. */
export const rowsIn = (list: Element): HTMLElement[] => [
  ...list.querySelectorAll<HTMLElement>("[data-row]"),
];

/** Leaves one row in the tab order, so that Tab goes past the list and not through it. */
export function keepOneTabStop(rows: readonly HTMLElement[], stop: HTMLElement | undefined) {
  for (const row of rows) row.tabIndex = row === stop ? 0 : -1;
}

const MOVES: Readonly<Record<string, (at: number, count: number) => number>> = {
  ArrowDown: (at, count) => Math.min(at + 1, count - 1),
  ArrowUp: (at) => Math.max(at - 1, 0),
  Home: () => 0,
  End: (_, count) => count - 1,
};

/** Where a key moves in a list of `count`, from `at`. Nothing when the key does not move. */
export function moveBy(key: string, at: number, count: number): number | undefined {
  const move = MOVES[key];
  return move && count > 0 ? move(at, count) : undefined;
}

/** A key pressed with Ctrl, Alt or the system key is a shortcut and never moves in a list. */
export const isPlain = (event: {
  readonly ctrlKey: boolean;
  readonly altKey: boolean;
  readonly metaKey: boolean;
}): boolean => !event.ctrlKey && !event.altKey && !event.metaKey;
