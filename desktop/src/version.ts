/** Versions as `scripts/release.sh` writes them: 0.10.0, or 0.10.0-rc.1 before it. */
const VERSION = /^(\d+)\.(\d+)\.(\d+)(?:-([\dA-Za-z.-]+))?(?:\+.*)?$/;

/** Numbers as numbers, and a number before a word. */
function compareParts(a: string, b: string): number {
  const [x, y] = [a, b].map((part) => (/^\d+$/.test(part) ? Number(part) : part));
  if (typeof x === "number" && typeof y === "number") return x - y;
  if (typeof x === "number") return -1;
  if (typeof y === "number") return 1;
  return a < b ? -1 : a > b ? 1 : 0;
}

/**
 * Under 0 when `a` is older than `b`, over 0 when it is newer. 0 too when one of them cannot be read,
 * because nothing is known to be older then.
 */
export function compareVersions(a: string, b: string): number {
  const [left, right] = [VERSION.exec(a), VERSION.exec(b)];
  if (!left || !right) return 0;
  for (const at of [1, 2, 3]) {
    const difference = Number(left[at]) - Number(right[at]);
    if (difference !== 0) return difference;
  }
  // What comes before a release is older than it.
  if (!left[4] || !right[4]) return Number(!left[4]) - Number(!right[4]);
  const [before, after] = [left[4].split("."), right[4].split(".")];
  for (const [at, part] of before.entries()) {
    const other = after[at];
    if (other === undefined) return 1;
    const difference = compareParts(part, other);
    if (difference !== 0) return difference;
  }
  return before.length - after.length;
}
