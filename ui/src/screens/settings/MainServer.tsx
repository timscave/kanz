import { useEffect, useRef, useState } from "react";
import { useLocation } from "react-router";
import { Button } from "../../parts/Button";
import { GroupHeading } from "../../parts/GroupHeading";
import { Words } from "../../parts/Words";
import { type Status, type SyncReason, type SyncView, useMainServer } from "../../store";
import { Setting } from "./Section";
import "./MainServer.css";

/** The form that is open in the band. */
export type Open = "connect" | "disconnect";

/** A new file is what helps with these. With the others it is trying again. */
const NEW_FILE: ReadonlySet<SyncReason> = new Set(["other_budget", "replaced", "revoked"]);

export const changesIn = (count: number) => `${count} ${count === 1 ? "change" : "changes"}`;

const sentences = (...all: readonly (string | false | null | undefined)[]) =>
  all.filter(Boolean).join(" ");

/** Whether the budget is on this computer. Nothing is said of it before that is known. */
type IsHere = boolean | undefined;

/** What this computer has, in the first of the two lines. Without its budget it has nothing yet. */
function has({ role, reason }: SyncView, isHere: IsHere): string | undefined {
  if (role === "copy") return isHere ? "Has a copy of the budget." : undefined;
  return reason === "replaced" ? "Has the budget as it was." : "Has the budget.";
}

/** What is under the state: what to do, or that there is nothing to do. */
function under(view: SyncView, isHere: IsHere) {
  const { state, reason, next, queued } = view;
  if (reason) return sentences(queued > 0 && `${changesIn(queued)} queued.`, next);
  return state === "offline" ? whileAway(view, isHere) : undefined;
}

function whileAway({ state, synced, next }: SyncView, isHere: IsHere) {
  return sentences(
    "The main server does not answer.",
    isHere === true && "Go on as usual: what you change is kept here until it is back.",
    isHere === false && "No change can be made here until the budget is here.",
    // What became of a budget file here that is lost. In every other state it is about something else.
    state === "offline" && next,
    synced && `Last synced ${synced.when.text}.`,
  );
}

interface MainServerProps {
  readonly sync: SyncView | undefined;
  readonly status: Status | undefined;
  /** Whether one of the forms is open. */
  readonly open: boolean;
  readonly onOpen: (open: Open) => void;
}

/** Where the budget lives: what this computer has, and the main server it follows. */
export function MainServer({ sync, status, open, onOpen }: MainServerProps) {
  const { syncNow } = useMainServer();
  const [syncing, setSyncing] = useState(false);
  const [told, setTold] = useState("");
  const place = useRef<HTMLElement>(null);
  const { hash, key } = useLocation();
  // Each press of the status in the sidebar comes here, also when Settings is open already.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `key` is another one each time
  useEffect(() => {
    if (hash === "#main-server") place.current?.focus();
  }, [hash, key]);

  // The button that opened a form is gone once this computer is connected, and the focus with it.
  const wasOpen = useRef(open);
  useEffect(() => {
    if (wasOpen.current && !open && document.activeElement === document.body) {
      place.current?.focus();
    }
    wasOpen.current = open;
  }, [open]);

  const isHere = status && status.file_version !== 0;
  const more = sync && under(sync, isHere);
  // It has the room for these lines in every state, so that nothing moves when they come.
  const room = sync?.role === "copy" ? whileAway(sync, isHere ?? true) : undefined;
  const isSynced = sync?.state === "connected" && sync.synced;

  const now = async () => {
    if (syncing) return;
    setSyncing(true);
    setTold("");
    const view = await syncNow();
    setSyncing(false);
    // The sidebar tells another state. This tells that it is the same one.
    if (view && view.state === sync?.state && view.reason === sync?.reason) setTold(view.text);
  };
  const isCopy = sync?.role === "copy";
  const asksForFile = !isCopy || (sync.reason && NEW_FILE.has(sync.reason));

  return (
    <section ref={place} tabIndex={-1} aria-label="Where the budget lives" className="main-server">
      <GroupHeading name="Where the budget lives" />
      <ul>
        <Setting
          name="This computer"
          words={
            sync && status && sentences(has(sync, isHere), `Running, version ${status.version}`)
          }
        />
        <Setting
          name="Main server"
          tone={sync?.reason ? "need" : undefined}
          words={sync && (isSynced ? `${sync.text}. Last synced ${isSynced.when.text}` : sync.text)}
          more={
            (more || room) && (
              <>
                {room && <span data-room={room} />}
                {more && (
                  <span>
                    <Words text={more} />
                  </span>
                )}
              </>
            )
          }
        >
          {/* One button that changes: the focus stays on it when this computer is connected. */}
          {sync && (
            <Button
              aria-disabled={!asksForFile && syncing}
              onClick={asksForFile ? () => onOpen("connect") : now}
            >
              {asksForFile
                ? isCopy
                  ? "Connect again"
                  : "Connect to a main server"
                : syncing
                  ? "Syncing"
                  : "Sync now"}
            </Button>
          )}
          {isCopy && <Button onClick={() => onOpen("disconnect")}>Disconnect</Button>}
        </Setting>
      </ul>
      <span className="unseen" aria-live="polite">
        {told === sync?.text && told}
      </span>
    </section>
  );
}
