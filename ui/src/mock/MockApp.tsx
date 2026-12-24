import { type ComponentProps, useMemo, useState } from "react";
import { App } from "../App";
import type { FrameData, FrameNotice } from "../frame/FrameData";
import { accounts } from "./sample";

const LATEST = "Added \u2212120.00 at Marché central in Groceries";

/** The frame around the sample budget. Undo and Redo take turns, and nothing is written anywhere. */
export function useMockFrame(): FrameData {
  const [undone, setUndone] = useState(false);
  const [notice, setNotice] = useState<FrameNotice>();
  return useMemo(() => {
    const say = (did: string) => setNotice((last) => ({ id: (last?.id ?? 0) + 1, did }));
    const step = (to: boolean, did: string) => () => {
      setUndone(to);
      say(did);
    };
    return {
      accounts,
      toDo: 9,
      undo: undone ? undefined : LATEST,
      redo: undone ? LATEST : undefined,
      notice,
      onUndo: step(true, `Undid: ${LATEST}`),
      onRedo: step(false, `Redid: ${LATEST}`),
      onDismissNotice: () => setNotice(undefined),
      onSearch: () => say("Search is not built yet"),
      onAddTransaction: () => say("The form of a transaction is not built yet"),
      onAddAccount: () => say("The form of an account is not built yet"),
    };
  }, [undone, notice]);
}

export function MockApp({ router }: Pick<ComponentProps<typeof App>, "router">) {
  return <App router={router} frame={useMockFrame()} />;
}
