import { useState } from "react";

/** A choice about the look of Budget that this computer remembers. */
export function useKept<T>(name: string, first: T): readonly [T, (value: T) => void] {
  const key = `kanz.budget.${name}`;
  const [value, setValue] = useState<T>(() => {
    try {
      return JSON.parse(localStorage.getItem(key) ?? "null") ?? first;
    } catch {
      return first;
    }
  });
  const keep = (next: T) => {
    setValue(next);
    try {
      localStorage.setItem(key, JSON.stringify(next));
    } catch {
      // Without a place to keep it, it lasts as long as the screen.
    }
  };
  return [value, keep];
}
