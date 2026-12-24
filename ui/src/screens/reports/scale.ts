/** The highest column, in pixels. */
const HIGHEST = 200;

export const highest = (amounts: readonly number[]): number => Math.max(0, ...amounts);

/** How high an amount is drawn. Money that came back is no height at all. */
export const pixels = (milli: number, most: number): number =>
  most > 0 && milli > 0 ? (milli / most) * HIGHEST : 0;
