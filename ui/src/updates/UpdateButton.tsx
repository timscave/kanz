import { useEffect, useRef, useState } from "react";
import { Icon, type IconName } from "../parts/Icon";
import { type UpdatesShell, useUpdatesShell } from "./shell";
import { UpdateNotes, useNotes } from "./UpdateNotes";
import {
  actionOf,
  buttonName,
  NOTE_MS,
  type Seen,
  shownPercent,
  useSeen,
  useUpdateActions,
} from "./updates";
import "./UpdateButton.css";

/** The ring that fills along the edge of the button during a download. */
function Ring({ percent }: { readonly percent: number }) {
  return (
    <svg className="update-ring" viewBox="0 0 32 32" aria-hidden="true">
      <circle cx="16" cy="16" r="14.5" />
      <circle
        className="update-ring-done"
        cx="16"
        cy="16"
        r="14.5"
        pathLength="100"
        strokeDasharray="100"
        strokeDashoffset={100 - percent}
        transform="rotate(-90 16 16)"
      />
    </svg>
  );
}

const ICON: Readonly<Record<Seen["kind"], IconName>> = {
  available: "update",
  downloading: "download",
  ready: "restart",
  installing: "wait",
  checking: "wait",
  error: "warning",
};

/** Whether a failure has just come. One that was there when the button was drawn is not new. */
function useFresh(failed: boolean): boolean {
  const before = useRef(failed);
  const [fresh, setFresh] = useState(false);
  useEffect(() => {
    const came = failed && !before.current;
    before.current = failed;
    if (!came) return;
    setFresh(true);
    const timer = setTimeout(() => setFresh(false), NOTE_MS);
    return () => {
      clearTimeout(timer);
      setFresh(false);
    };
  }, [failed]);
  return fresh;
}

interface ControlProps {
  readonly shell: UpdatesShell;
  readonly state: Seen;
}

function Control({ shell, state }: ControlProps) {
  const actions = useUpdateActions(shell);
  const button = useRef<HTMLButtonElement>(null);
  const note = state.kind === "ready" ? actions.note : null;
  const isFresh = useFresh(state.kind === "error");
  const said = state.kind === "error" ? state.message : note;
  const notes = useNotes(isFresh ? said : note, button);
  const act = actionOf(state, actions);
  return (
    <div className={`update ${state.kind}`} {...notes.holder}>
      {/* The same element in every state, so that a click on it never takes the focus away. */}
      <button
        ref={button}
        type="button"
        className="update-button"
        aria-label={buttonName(state)}
        // It stays in reach of the keyboard, and what opens over it too.
        aria-disabled={act === undefined || undefined}
        onClick={() => {
          if (state.kind === "ready") notes.dismiss();
          void act?.();
        }}
      >
        <Icon name={ICON[state.kind]} size={16} />
        {state.kind === "downloading" && <Ring percent={shownPercent(state.percent)} />}
        {state.kind === "ready" && (
          <span className="update-badge">
            <Icon name="check" size={8} stroke={4} />
          </span>
        )}
      </button>
      {notes.open && (
        <UpdateNotes
          state={state}
          note={note}
          brief={notes.brief}
          anchor={button}
          popover={notes.popover}
        />
      )}
      {/* Always here, so that what is put in it is read out. */}
      <span className="unseen" role="status">
        {said}
      </span>
    </div>
  );
}

function Update({ shell }: { readonly shell: UpdatesShell }) {
  const state = useSeen(shell);
  return state && <Control shell={shell} state={state} />;
}

/**
 * The round button beside Settings: it downloads an update, fills a ring while it does, then restarts
 * into it. There is none without an update, nor outside of the desktop window.
 */
export function UpdateButton() {
  const shell = useUpdatesShell();
  return shell && <Update shell={shell} />;
}
