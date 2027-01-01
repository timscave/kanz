import { useMemo } from "react";
import { Actions, Lead } from "../../parts/Band";
import { Select } from "../../parts/Select";
import { useRead } from "../../store";

const WHAT = "Payments come out of";

interface PaidFromProps {
  readonly value: number | undefined;
  readonly onChange: (category: number) => void;
  /** The one it has now. It is there even when it is hidden. */
  readonly now?: number;
  /** Its label is over it, as those of the other fields of a modal. */
  readonly labelled?: boolean;
}

/** The category that the payments of a loan come out of. */
export function PaidFrom({ value, onChange, now, labelled }: PaidFromProps) {
  const groups = useRead("get_month", {}).data?.groups;
  const categories = useMemo(
    () =>
      groups
        ?.flatMap((group) => group.categories)
        .filter((one) => !one.hidden || one.id === now)
        .map(({ id, name, colour }) => ({ id, name, colour })) ?? [],
    [groups, now],
  );
  const field = {
    options: categories,
    value: value ?? null,
    placeholder: "No category yet",
    onChange: (id: string | number) => onChange(Number(id)),
  };
  if (labelled) return <Select label={WHAT} {...field} />;
  return (
    <Actions>
      <Lead>{WHAT}</Lead>
      <Select look="line" label="Category" {...field} />
    </Actions>
  );
}
