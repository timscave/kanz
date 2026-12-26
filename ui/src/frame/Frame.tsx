import type { ReactNode } from "react";
import { Outlet, useLocation, useNavigate } from "react-router";
import { Notice } from "../parts/Notice";
import { conflictsAt, SCREENS } from "./addresses";
import { useFrame } from "./FrameData";
import { type KeyAnswers, useKeys } from "./keys";
import { Sidebar } from "./Sidebar";
import "./Frame.css";

/** Into the list of the page from anywhere outside it: the row it was left at, or the first. */
const enterList = () => {
  const row = document.querySelector<HTMLElement>('main [data-row][tabindex="0"]');
  row?.focus();
  return row !== null;
};

interface FrameProps {
  /** The address to light in the sidebar, when it is not the page's own. */
  readonly path?: string;
  readonly children?: ReactNode;
}

/** The sidebar, the page and the notice, around every screen. */
export function Frame({ path, children }: FrameProps) {
  const frame = useFrame();
  const { undo, redo, notice, onUndo, onRedo, onDismissNotice } = frame;
  const { pathname } = useLocation();
  const navigate = useNavigate();

  const places: KeyAnswers = Object.fromEntries(
    SCREENS.map(({ key, at }) => [key, () => navigate(at)]),
  );
  useKeys({
    ...places,
    goConflicts: () => navigate(conflictsAt()),
    search: frame.onSearch,
    addTransaction: frame.onAddTransaction,
    undo: undo === undefined ? undefined : onUndo,
    redo: redo === undefined ? undefined : onRedo,
    up: enterList,
    down: enterList,
  });

  return (
    <div className="frame">
      <Sidebar path={path ?? pathname} />
      <main>{children ?? <Outlet />}</main>
      {notice && (
        <Notice
          key={notice.id}
          did={notice.did}
          refused={notice.refused}
          onUndo={notice.onUndo}
          button={notice.button}
          waits={notice.waits}
          onDismiss={onDismissNotice}
        />
      )}
      {frame.over}
    </div>
  );
}
