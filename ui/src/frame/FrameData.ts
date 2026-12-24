import { createContext, type ReactNode, useContext } from "react";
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
}

/** What the frame shows and what its buttons do. The store gives it, and the screens may read it. */
export interface FrameData {
  readonly accounts: readonly FrameAccount[];
  /** How many things there are to do on Home. */
  readonly toDo: number;
  /** What Undo would take back, in the words of History. Without it there is nothing to undo. */
  readonly undo?: string;
  readonly redo?: string;
  readonly notice?: FrameNotice;
  /** What is open over the page, such as Search. */
  readonly over?: ReactNode;
  /** A `Band` that opens on any screen, such as Add transaction. It hides the screen's own. */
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
  onUndo: nothing,
  onRedo: nothing,
  onDismissNotice: nothing,
  onSearch: nothing,
  onAddTransaction: nothing,
  onAddAccount: nothing,
};

export const FrameContext = createContext<FrameData>(EMPTY_FRAME);
export const useFrame = (): FrameData => useContext(FrameContext);
