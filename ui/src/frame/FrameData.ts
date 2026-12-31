import { createContext, type ReactNode, useContext } from "react";
import type { NoticeButton } from "../parts/Notice";
import type { Amount } from "../parts/types";

export interface FrameAccount {
  readonly id: number;
  readonly name: string;
  readonly balance: Amount;
}

export interface FrameNotice {
  /** The number of the change, so that each notice has its own time. */
  readonly id: number;
  /** What was done, or why it was not. */
  readonly did: string;
  readonly refused?: boolean;
  /** Takes it back. Without it the notice has no Undo. */
  readonly onUndo?: () => void;
  /** Its words when it is no Undo. It stays then until it is closed or something else is done. */
  readonly button?: NoticeButton;
  /** What the button does is under way. */
  readonly waits?: boolean;
}

/** How the budget here follows a main server. */
export interface FrameSync {
  readonly state: "connected" | "syncing" | "offline" | "needs_attention";
  /** The state in the words of the server. */
  readonly text: string;
  /** Whether they say that the budget file here is damaged or gone. */
  readonly isLost?: boolean;
}

/** What the frame shows and what its buttons do. The store gives it, and the screens may read it. */
export interface FrameData {
  readonly accounts: readonly FrameAccount[];
  /** How many things there are to do on Home, the conflicts among them. */
  readonly toDo: number;
  /** Nothing on a main server, and while nobody knows. */
  readonly sync?: FrameSync;
  /** How many conflicts there are to settle. */
  readonly conflicts: number;
  /** What Undo would take back, in the words of History. Without it there is nothing to undo. */
  readonly undo?: string;
  readonly redo?: string;
  readonly notice?: FrameNotice;
  /** What is open over the page, such as Search or a new transaction. */
  readonly over?: ReactNode;
  /** A `Band` that opens on any screen, such as Add account. It hides the screen's own. */
  readonly band?: ReactNode;
  readonly onUndo: () => void;
  readonly onRedo: () => void;
  readonly onDismissNotice: () => void;
  readonly onSearch: () => void;
  readonly onAddTransaction: () => void;
  readonly onAddAccount: () => void;
}

const nothing = () => {};

/** A frame around no budget. */
export const EMPTY_FRAME: FrameData = {
  accounts: [],
  toDo: 0,
  conflicts: 0,
  onUndo: nothing,
  onRedo: nothing,
  onDismissNotice: nothing,
  onSearch: nothing,
  onAddTransaction: nothing,
  onAddAccount: nothing,
};

export const FrameContext = createContext<FrameData>(EMPTY_FRAME);
export const useFrame = (): FrameData => useContext(FrameContext);
