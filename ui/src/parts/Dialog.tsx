import { type ReactNode, useLayoutEffect, useRef } from "react";
import "./Dialog.css";

interface DialogProps {
  readonly label: string;
  /** Called by Esc and by a click beside it. */
  readonly onClose: () => void;
  readonly children: ReactNode;
}

/**
 * Over the page, which cannot be used until it closes. The focus goes to its first field and back to
 * where it was, and Tab stays inside: the browser's own dialog does all of it.
 */
export function Dialog({ label, onClose, children }: DialogProps) {
  const dialog = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const open = dialog.current;
    open?.showModal();
    return () => open?.close();
  }, []);
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: Esc does the same, through `cancel`
    <dialog
      ref={dialog}
      className="dialog"
      aria-label={label}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      // The browser closes it by itself on a second Esc.
      onClose={() => !dialog.current?.open && onClose()}
      onClick={(event) => event.target === dialog.current && onClose()}
    >
      <div className="dialog-inside">{children}</div>
    </dialog>
  );
}
