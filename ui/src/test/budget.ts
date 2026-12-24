/** The loose bound: enough to catch what grew by far, on a machine that also does other work. */
const LOOSE = 6;

/**
 * Holds a time budget. It passes when one of three tries is within it, and prints what it measured.
 * `KANZ_REQUIRE_TIME_BUDGETS=1`, which CI sets, asks for the strict bound.
 */
export async function withinBudget(what: string, budget: number, measure: () => Promise<number>) {
  const bound = process.env.KANZ_REQUIRE_TIME_BUDGETS === "1" ? budget : budget * LOOSE;
  const tries: number[] = [];
  while (tries.length < 3) {
    const took = await measure();
    tries.push(took);
    if (took <= bound) break;
  }
  const best = Math.min(...tries);
  console.info(`${what}: ${best.toFixed(2)} ms, budget ${budget} ms`);
  if (best > bound) throw new Error(`${what} took ${best.toFixed(2)} ms, more than ${bound} ms`);
}

export const median = (times: readonly number[]): number =>
  [...times].sort((a, b) => a - b)[Math.floor(times.length / 2)] ?? Number.NaN;
