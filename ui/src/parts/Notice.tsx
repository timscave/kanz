import { useEffect, useLayoutEffect, useState } from "react";
import { classes } from "./classes";
import { Icon } from "./Icon";
import { useMeant } from "./useMeant";
import { Words } from "./Words";
import "./Notice.css";

/** The words of a button that is no Undo, and those while what it does is under way. */
export interface NoticeButton {
  readonly name: string;
  readonly waits: string;
}

interface NoticeProps {
  /** What was done, the `did` text of the result. Or why it was not, and what to do next. */
  readonly did: string;
  readonly refused?: boolean;
  readonly onUndo?: () => void;
  /**
   * What the button says in the place of Undo. No list has what it takes back, so the notice stays
   * until it is closed.
   */
  readonly button?: NoticeButton;
  readonly waits?: boolean;
  /** Called by the cross, and after a few seconds. */
  readonly onDismiss: () => void;
  /** How long it stays, in milliseconds. */
  readonly stays?: number;
}

/**
 * What a change did, with Undo. Give it the change's number as its `key`, so each starts its own
 * time. It stays while the pointer or the focus is on it.
 *
 * It can come down where a button was just pressed, so a second click there is not for it.
 */
export function Notice(props: NoticeProps) {
  const { did, refused = false, onUndo, button, waits = false, onDismiss } = props;
  const { stays = refused ? 12_000 : 6000 } = props;
  const isKept = button !== undefined;
  const [held, setHeld] = useState(false);
  useEffect(() => {
    if (held || isKept) return;
    const timer = setTimeout(onDismiss, stays);
    return () => clearTimeout(timer);
  }, [held, isKept, onDismiss, stays]);
  const { begins, guard } = useMeant();
  useLayoutEffect(begins, [begins]);
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: it is a `status` or an `alert`
    <div
      className={classes("notice", refused && "refused")}
      role={refused ? "alert" : "status"}
      onPointerEnter={() => setHeld(true)}
      onPointerLeave={() => setHeld(false)}
      onFocus={() => setHeld(true)}
      onBlur={() => setHeld(false)}
      {...guard}
    >
      {!refused && <Icon name="check" size={16} stroke={2.2} />}
      <span>
        <Words text={did} />
      </span>
      {onUndo && (
        <button
          type="button"
          className="notice-undo"
          aria-disabled={waits || undefined}
          onClick={() => !waits && onUndo()}
        >
          {waits ? button?.waits : (button?.name ?? "Undo")}
        </button>
      )}
      <button type="button" aria-label="Dismiss" onClick={onDismiss}>
        <Icon name="plus" turned size={15} />
      </button>
    </div>
  );
}
