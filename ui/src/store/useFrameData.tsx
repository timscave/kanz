import { type ComponentType, useMemo, useState } from "react";
import type { FrameData } from "../frame/FrameData";
import { AddAccount } from "../frame/over/AddAccount";
import { AddTransaction } from "../frame/over/AddTransaction";
import { Search } from "../frame/over/Search";
import type { OverProps } from "../frame/over/types";
import { useFromStore, useStore } from "./context";
import { useRead } from "./hooks";

const OVER = { search: Search, transaction: AddTransaction, account: AddAccount } satisfies Record<
  string,
  ComponentType<OverProps>
>;

/** What the frame shows and does, from the store. */
export function useFrameData(): FrameData {
  const store = useStore();
  const overview = useRead("get_overview", {}).data;
  const status = useFromStore((from) => from.status());
  const notice = useFromStore((from) => from.notice());
  const [over, setOver] = useState<keyof typeof OVER>();

  const handlers = useMemo(
    () => ({
      onUndo: () => void store.undo(),
      onRedo: () => void store.redo(),
      onDismissNotice: store.dismissNotice,
      onSearch: () => setOver("search"),
      onAddTransaction: () => setOver("transaction"),
      onAddAccount: () => setOver("account"),
    }),
    [store],
  );
  const accounts = overview?.accounts;
  const open = useMemo(() => accounts?.filter((one) => !one.closed) ?? [], [accounts]);
  const toDo = overview?.to_do.count ?? 0;
  const undo = status.undo?.did;
  const redo = status.redo?.did;

  return useMemo(() => {
    const Over = over && OVER[over];
    return {
      ...handlers,
      accounts: open,
      toDo,
      undo,
      redo,
      notice: notice && {
        id: notice.id,
        did: notice.text,
        refused: notice.refused,
        onUndo: notice.undo,
      },
      over: Over && <Over onClose={() => setOver(undefined)} />,
    };
  }, [handlers, open, toDo, undo, redo, notice, over]);
}
