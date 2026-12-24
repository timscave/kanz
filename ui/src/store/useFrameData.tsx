import { type ComponentType, useMemo, useState } from "react";
import type { FrameData } from "../frame/FrameData";
import { AddAccount } from "../frame/over/AddAccount";
import { AddTransaction } from "../frame/over/AddTransaction";
import { Search } from "../frame/over/Search";
import type { OverProps } from "../frame/over/types";
import { useFromStore, useStore } from "./context";
import { useRead } from "./hooks";

type Opens = Readonly<Record<string, ComponentType<OverProps>>>;
const OVER = { search: Search, account: AddAccount } satisfies Opens;
/** In the band of the screen that is shown. */
const IN_BAND = { transaction: AddTransaction } satisfies Opens;

/** What the frame shows and does, from the store. */
export function useFrameData(): FrameData {
  const store = useStore();
  const overview = useRead("get_overview", {}).data;
  const status = useFromStore((from) => from.status());
  const notice = useFromStore((from) => from.notice());
  const [over, setOver] = useState<keyof typeof OVER | keyof typeof IN_BAND>();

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
    const close = () => setOver(undefined);
    const Over = over && (OVER as Opens)[over];
    const InBand = over && (IN_BAND as Opens)[over];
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
      over: Over && <Over onClose={close} />,
      band: InBand && <InBand onClose={close} />,
    };
  }, [handlers, open, toDo, undo, redo, notice, over]);
}
