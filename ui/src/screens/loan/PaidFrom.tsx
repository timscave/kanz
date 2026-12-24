import { useMemo } from "react";
import { Actions, Lead } from "../../parts/Band";
import { Select } from "../../parts/Select";
import { useRead } from "../../store";

interface PaidFromProps {
  readonly value: number | undefined;
  readonly onChange: (category: number) => void;
  /** The one it has now. It is there even when it is hidden. */
  readonly now?: number;
}

/** The category that the payments of a loan come out of. */
export function PaidFrom({ value, onChange, now }: PaidFromProps) {
  const groups = useRead("get_month", {}).data?.groups;
  const categories = useMemo(
    () =>
      groups
        ?.flatMap((group) => group.categories)
        .filter((one) => !one.hidden || one.id === now)
        .map(({ id, name, colour }) => ({ id, name, colour })) ?? [],
    [groups, now],
  );
  return (
    <Actions>
      <Lead>Payments come out of</Lead>
      <Select
        look="line"
        label="Category"
        options={categories}
        value={value ?? null}
        placeholder="No category yet"
        onChange={(id) => onChange(Number(id))}
      />
    </Actions>
  );
}
