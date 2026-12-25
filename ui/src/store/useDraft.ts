import { useState } from "react";
import { useStore } from "./context";
import type { Store } from "./Store";

/** What was typed in the forms that were closed, for as long as the page is open. */
const kept = new WeakMap<Store, Map<string, object>>();

export interface Draft<Fields extends object> {
  /** The fields a person touched, and nothing of the others. */
  readonly typed: Partial<Fields>;
  readonly type: (fields: Partial<Fields>) => void;
  readonly clear: () => void;
  /** Puts back what was cleared, for a write that was refused after its form had closed. */
  readonly restore: () => void;
}

/**
 * What is typed in a form, kept when it closes until it is saved or cleared. The `form` says which
 * form it is, and of what: give the component the same `key`. It stays with the budget it was typed
 * for: in another one, a number may stand for another record.
 */
export function useDraft<Fields extends object>(form: string): Draft<Fields> {
  const store = useStore();
  const [name] = useState(() => `${store.status().history} ${form}`);
  const [all] = useState(() => {
    const found = kept.get(store) ?? new Map<string, object>();
    kept.set(store, found);
    return found;
  });
  const [typed, setTyped] = useState<Partial<Fields>>(() => all.get(name) ?? {});
  return {
    typed,
    type: (fields) => {
      const next = { ...typed, ...fields };
      all.set(name, next);
      setTyped(next);
    },
    clear: () => {
      all.delete(name);
      setTyped({});
    },
    restore: () => {
      if (all.has(name)) return;
      all.set(name, typed);
      setTyped(typed);
    },
  };
}
