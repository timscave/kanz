import { useMemo } from "react";
import { Select } from "./Select";

/** This month and thirty years after it: how many a `MonthField` lets choose from. */
export const MONTHS_AHEAD = 361;

interface MonthFieldProps {
  readonly label: string;
  /** From `useMonths(MONTHS_AHEAD)`. */
  readonly months: readonly { readonly month: string; readonly text: string }[];
  readonly value: string | undefined;
  readonly onChange: (month: string) => void;
  readonly autoFocus?: boolean;
}

/** A month to come, with its label over it. It is found by typing "jun 2027". */
export function MonthField({ label, months, value, onChange, autoFocus }: MonthFieldProps) {
  const options = useMemo(
    () => months.map(({ month, text }) => ({ id: month, name: text })),
    [months],
  );
  return (
    <Select
      label={label}
      options={options}
      value={value ?? null}
      placeholder="A month"
      onChange={(month) => onChange(String(month))}
      autoFocus={autoFocus}
    />
  );
}
