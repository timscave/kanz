import { useMemo } from "react";
import { Strip } from "../../parts/Strip";
import type { MonthView } from "../../store";

/** The month as one bar: its largest groups, the others together, and Ready to assign. */
export function MonthStrip({ month }: { readonly month: MonthView }) {
  const { strip, ready_to_assign } = month;
  const parts = useMemo(
    () =>
      strip.map((part) => ({
        name: part.group?.name ?? `${part.groups} smaller group${part.groups === 1 ? "" : "s"}`,
        colour: part.colour ?? undefined,
        had: part.assigned,
        spent: part.spent,
      })),
    [strip],
  );
  return <Strip parts={parts} readyToAssign={ready_to_assign.amount} />;
}
