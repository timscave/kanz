/** A label of the strip: where its part is, and how wide the label is in full and as a name alone. */
export interface Label {
  readonly left: number;
  readonly right: number;
  readonly full: number;
  readonly short: number;
  /** The larger ones are placed first. */
  readonly weight: number;
  /** The label of the last part: it ends where its part ends, and is placed before all others. */
  readonly last?: boolean;
}

export interface Place {
  readonly left: number;
  readonly short: boolean;
}

const GAP = 12;

/**
 * Where each label goes under a strip of `width`: at the start of its part in full, or moved, or as
 * a name alone. One with no room is `undefined` and is not drawn.
 */
export function placeLabels(labels: readonly Label[], width: number): (Place | undefined)[] {
  const taken: { left: number; right: number }[] = [];
  const free = (left: number, right: number) =>
    left >= -0.5 &&
    right <= width + 0.5 &&
    taken.every((other) => right + GAP <= other.left || left >= other.right + GAP);
  const weight = (label: Label) => (label.last ? Number.POSITIVE_INFINITY : label.weight);

  const places: (Place | undefined)[] = labels.map(() => undefined);
  const order = labels
    .map((label, index) => ({ label, index }))
    .sort((a, b) => (weight(a.label) < weight(b.label) ? 1 : -1));
  for (const { label, index } of order) {
    for (const short of label.last ? [false] : [false, true]) {
      const size = short ? label.short : label.full;
      const end = label.right - size;
      const tries = label.last ? [end, end - GAP, label.left] : [label.left, end, end - GAP];
      const left = tries.find((at) => free(at, at + size));
      if (left === undefined) continue;
      places[index] = { left, short };
      taken.push({ left, right: left + size });
      break;
    }
  }
  return places;
}
