import type { TargetView } from "../../store";

/** How a target gets to its end, while it is not on its way there. Nothing when all is well. */
export const outlookOf = ({ state, outlook }: TargetView): string | undefined =>
  state === "behind" || state === "paused" ? (outlook ?? undefined) : undefined;
