import type { DateFormat, NumberFormat, Weekday } from "../api/generated";

// Each format is named by an example of it, so its name is what a list shows.
const options = <Id extends string>(ids: readonly Id[]) => ids.map((id) => ({ id, name: id }));

export const NUMBERS = options<NumberFormat>(["1 234.56", "1 234,56", "1,234.56", "1.234,56"]);
export const DATES = options<DateFormat>(["15 Dec 2026", "15/12/2026", "12/15/2026", "2026-12-15"]);
export const WEEKDAYS: readonly { readonly id: Weekday; readonly name: string }[] = [
  { id: "monday", name: "Monday" },
  { id: "tuesday", name: "Tuesday" },
  { id: "wednesday", name: "Wednesday" },
  { id: "thursday", name: "Thursday" },
  { id: "friday", name: "Friday" },
  { id: "saturday", name: "Saturday" },
  { id: "sunday", name: "Sunday" },
];

/** At the start of a line: "today at 08:50" is "Today at 08:50" there. */
export const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);
