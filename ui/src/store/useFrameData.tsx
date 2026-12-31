import { type ComponentType, useMemo, useState } from "react";
import type { FrameData } from "../frame/FrameData";
import { AddAccount } from "../frame/over/AddAccount";
import { AddTransaction } from "../frame/over/AddTransaction";
import { Search } from "../frame/over/Search";
import type { OverProps } from "../frame/over/types";
import { useFromStore, useStore } from "./context";
import { useRead } from "./hooks";
import type { Store, StoreNotice } from "./Store";

type Opens = Readonly<Record<string, ComponentType<OverProps>>>;
const OVER = { search: Search, transaction: AddTransaction } satisfies Opens;
/** In the band of the screen that is shown. */
const IN_BAND = { account: AddAccount } satisfies Opens;

/** The button of a notice in place of Undo, when it is about keeping theirs. */
const AFTER_ALL = { name: "Keep mine after all", waits: "Keeping mine" };

/** What Undo at the top takes back, and how. After a choice between two sides that is the choice. */
function undoOf(store: Store, notice: StoreNotice | undefined, next: string | undefined) {
  if (store.settling()) return {};
  if (notice?.settles) return notice.undo ? { undo: notice.text, onUndo: notice.undo } : {};
  return { undo: next };
}

/** What the frame shows and does, from the store. */
export function useFrameData(): FrameData {
  const store = useStore();
  const overview = useRead("get_overview", {}).data;
  const status = useFromStore((from) => from.status());
  const notice = useFromStore((from) => from.notice());
  const settling = useFromStore((from) => from.settling());
  const view = useFromStore((from) => from.sync());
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
  const redo = status.redo?.did;
  // A main server has a state only once another machine is one, in its place or beside it.
  const state = view?.state ?? (view?.reason ? "needs_attention" : undefined);
  const text = view?.text;
  const conflicts = view?.conflicts ?? 0;
  const toDo = (overview?.to_do.count ?? 0) + conflicts;
  const undid = status.undo?.did;
  // Offline asks for nothing. It has more to say only when the budget file here is lost.
  const isLost = view?.state === "offline" && Boolean(view.next);
  const sync = useMemo(
    () => (state && text ? { state, text, isLost } : undefined),
    [state, text, isLost],
  );

  return useMemo(() => {
    const close = () => setOver(undefined);
    const Over = over && (OVER as Opens)[over];
    const InBand = over && (IN_BAND as Opens)[over];
    return {
      ...handlers,
      accounts: open,
      toDo,
      sync,
      conflicts,
      ...undoOf(store, notice, undid),
      redo: settling ? undefined : redo,
      notice: notice && {
        id: notice.id,
        did: notice.text,
        refused: notice.refused,
        onUndo: notice.undo,
        ...(notice.settles === "theirs" && notice.undo && { button: AFTER_ALL, waits: !!settling }),
      },
      over: Over && <Over onClose={close} />,
      band: InBand && <InBand onClose={close} />,
    };
  }, [store, handlers, open, toDo, sync, conflicts, undid, redo, settling, notice, over]);
}
