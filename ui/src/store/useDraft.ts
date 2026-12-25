import { useState } from "react";
import { useStore } from "./context";
import type { Store } from "./Store";

interface Kept {
  readonly typed: object;
  /** It is not unsaved any more. */
  readonly done: () => void;
}

/** What was typed in the forms that were closed, for as long as the page is open. */
const kept = new WeakMap<Store, Map<string, Kept>>();

interface DraftOptions {
  /** It only remembers what was chosen last, so nothing is lost when it goes. */
  readonly isMemory?: boolean;
}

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
export function useDraft<Fields extends object>(
  form: string,
  { isMemory = false }: DraftOptions = {},
): Draft<Fields> {
  const store = useStore();
  const [name] = useState(() => `${store.status().history} ${form}`);
  const [all] = useState(() => {
    const found = kept.get(store) ?? new Map<string, Kept>();
    kept.set(store, found);
    return found;
  });
  const [typed, setTyped] = useState<Partial<Fields>>(() => all.get(name)?.typed ?? {});
  const keep = (next: Partial<Fields>) => {
    const done = all.get(name)?.done ?? (isMemory ? () => {} : store.unsaved());
    all.set(name, { typed: next, done });
    setTyped(next);
  };
  return {
    typed,
    type: (fields) => keep({ ...typed, ...fields }),
    clear: () => {
      all.get(name)?.done();
      all.delete(name);
      setTyped({});
    },
    restore: () => {
      if (!all.has(name)) keep(typed);
    },
  };
}
