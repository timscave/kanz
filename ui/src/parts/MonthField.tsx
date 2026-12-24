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

/** A month to come, in a row of a form. It is found by typing "jun 2027". */
export function MonthField({ label, months, value, onChange, autoFocus }: MonthFieldProps) {
  const options = useMemo(
    () => months.map(({ month, text }) => ({ id: month, name: text })),
    [months],
  );
  return (
    <Select
      look="line"
      minWidth={130}
      label={label}
      options={options}
      value={value ?? null}
      placeholder="a month"
      onChange={(month) => onChange(String(month))}
      autoFocus={autoFocus}
    />
  );
}
