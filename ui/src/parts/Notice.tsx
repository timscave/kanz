import { useEffect, useState } from "react";
import { Icon } from "./Icon";
import "./Notice.css";

interface NoticeProps {
  /** What was done, the `did` text of the result. */
  readonly did: string;
  readonly onUndo?: () => void;
  /** Called by the cross, and after a few seconds. */
  readonly onDismiss: () => void;
  /** How long it stays, in milliseconds. */
  readonly stays?: number;
}

/**
 * What a change did, with Undo. Give it the change's number as its `key`, so each starts its own
 * time. It stays while the pointer or the focus is on it.
 */
export function Notice({ did, onUndo, onDismiss, stays = 6000 }: NoticeProps) {
  const [held, setHeld] = useState(false);
  useEffect(() => {
    if (held) return;
    const timer = setTimeout(onDismiss, stays);
    return () => clearTimeout(timer);
  }, [held, onDismiss, stays]);
  return (
    <div
      className="notice"
      role="status"
      onPointerEnter={() => setHeld(true)}
      onPointerLeave={() => setHeld(false)}
      onFocus={() => setHeld(true)}
      onBlur={() => setHeld(false)}
    >
      <Icon name="check" size={16} stroke={2.2} />
      <span>{did}</span>
      {onUndo && (
        <button type="button" className="notice-undo" onClick={onUndo}>
          Undo
        </button>
      )}
      <button type="button" aria-label="Dismiss" onClick={onDismiss}>
        <Icon name="plus" turned size={15} />
      </button>
    </div>
  );
}
