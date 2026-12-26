import { useEffect, useState } from "react";
import { classes } from "./classes";
import { Icon } from "./Icon";
import { Words } from "./Words";
import "./Notice.css";

interface NoticeProps {
  /** What was done, the `did` text of the result. Or why it was not, and what to do next. */
  readonly did: string;
  readonly refused?: boolean;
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
export function Notice(props: NoticeProps) {
  const { did, refused = false, onUndo, onDismiss, stays = refused ? 12_000 : 6000 } = props;
  const [held, setHeld] = useState(false);
  useEffect(() => {
    if (held) return;
    const timer = setTimeout(onDismiss, stays);
    return () => clearTimeout(timer);
  }, [held, onDismiss, stays]);
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: it is a `status` or an `alert`
    <div
      className={classes("notice", refused && "refused")}
      role={refused ? "alert" : "status"}
      onPointerEnter={() => setHeld(true)}
      onPointerLeave={() => setHeld(false)}
      onFocus={() => setHeld(true)}
      onBlur={() => setHeld(false)}
    >
      {!refused && <Icon name="check" size={16} stroke={2.2} />}
      <span>
        <Words text={did} />
      </span>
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
