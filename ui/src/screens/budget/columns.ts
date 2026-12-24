import type { GroupView } from "../../store";

const HEADING = 40;
const ROW = 31;
const FOLDED = 39;

/** The groups in two columns, in their order, cut where the two are nearest to the same height. */
export function inColumns(
  groups: readonly GroupView[],
  isFolded: (group: GroupView) => boolean,
): readonly [readonly GroupView[], readonly GroupView[]] {
  const heights = groups.map((group) =>
    isFolded(group) ? FOLDED : HEADING + ROW * group.categories.length,
  );
  const half = heights.reduce((sum, height) => sum + height, 0) / 2;
  let cut = 0;
  let first = 0;
  for (const height of heights) {
    if (Math.abs(first + height - half) > Math.abs(first - half)) break;
    first += height;
    cut += 1;
  }
  return [groups.slice(0, cut), groups.slice(cut)];
}
