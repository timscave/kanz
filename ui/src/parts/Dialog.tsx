import { type CSSProperties, type ReactNode, useLayoutEffect, useRef, useState } from "react";
import { LevelContext, useLevel } from "../frame/keys";
import { classes } from "./classes";
import { tabbedOut, useFocusInside } from "./focus";
import "./Dialog.css";

interface DialogProps {
  readonly label: string;
  /** Called by Esc and by a click beside it. */
  readonly onClose: () => void;
  readonly className?: string;
  /** In pixels. It is never wider than the window. */
  readonly width?: number;
  /** A click beside it does nothing, as something may be typed in it. */
  readonly stays?: boolean;
  readonly children: ReactNode;
}

/**
 * Over the page, which cannot be used until it closes: the browser's own dialog sees to that. The focus goes
 * to its field with `autoFocus`, else to the dialog, and back to where it was. Tab stays inside.
 */
export function Dialog(props: DialogProps) {
  const { label, onClose, className, width, stays = false, children } = props;
  const dialog = useRef<HTMLDialogElement>(null);
  const level = useLevel("dialog");
  // A field takes no focus in a dialog that is not open, so what is inside comes once it is.
  const [shown, setShown] = useState(false);
  useLayoutEffect(() => {
    const open = dialog.current;
    open?.showModal();
    setShown(true);
    return () => open?.close();
  }, []);
  useFocusInside(dialog, !shown);

  return (
    <dialog
      ref={dialog}
      className={classes("dialog", className)}
      style={width === undefined ? undefined : ({ "--dialog": `${width}px` } as CSSProperties)}
      tabIndex={-1}
      aria-label={label}
      onCancel={(event) => {
        // A field that picks a file has an event of the same name.
        if (event.target !== dialog.current) return;
        event.preventDefault();
        onClose();
      }}
      // The browser closes it by itself on a second Esc.
      onClose={() => !dialog.current?.open && onClose()}
      onClick={(event) => !stays && event.target === dialog.current && onClose()}
      onKeyDown={(event) => {
        const next = tabbedOut(event, dialog.current);
        if (!next) return;
        event.preventDefault();
        next.focus();
      }}
    >
      <LevelContext value={level}>
        <div className="dialog-inside">{shown && children}</div>
      </LevelContext>
    </dialog>
  );
}
