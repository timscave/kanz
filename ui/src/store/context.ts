import { createContext, useContext, useSyncExternalStore } from "react";
import type { Store } from "./Store";

export const StoreContext = createContext<Store | undefined>(undefined);

export function useStore(): Store {
  const store = useContext(StoreContext);
  if (!store) throw new Error("There is no store around this component.");
  return store;
}

/** Draws again when what `get` answers is another value. */
export function useFromStore<T>(get: (store: Store) => T): T {
  const store = useStore();
  return useSyncExternalStore(store.subscribe, () => get(store));
}
