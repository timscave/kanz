import { useEffect, useRef, useState } from "react";
import { Link } from "react-router";
import { Icon } from "../parts/Icon";
import { conflictsAt, isAt, mainServerAt } from "./addresses";
import type { FrameData, FrameSync } from "./FrameData";
import "./SyncStatus.css";

type Following = Pick<FrameData, "sync" | "conflicts">;
interface SyncStatusProps extends Following {
  /** The address of what the page shows. */
  readonly path?: string;
  /** The sidebar may be open over the page, and closes. */
  readonly onGo?: () => void;
}

const conflictsIn = (count: number) => `${count} ${count === 1 ? "conflict" : "conflicts"}`;

/** The lines above Settings: the conflicts, and how the budget here follows its main server. */
export function SyncStatus({ sync, conflicts, path = "", onGo }: SyncStatusProps) {
  return (
    <>
      {conflicts > 0 && (
        <Link
          to={conflictsAt()}
          className="place"
          data-count={conflicts}
          aria-current={isAt(path, conflictsAt()) ? "page" : undefined}
          onClick={onGo}
        >
          <Icon name="split" />
          <span className="place-name">{conflictsIn(conflicts)}</span>
        </Link>
      )}
      {sync && (
        <Link to={mainServerAt()} className={`sync-status ${sync.state}`} onClick={onGo}>
          <i />
          <span className="place-name">
            {sync.state === "needs_attention" && <b>Needs attention</b>} {sync.text}
          </span>
        </Link>
      )}
      <span className="unseen" aria-live="polite">
        {useTold({ sync, conflicts })}
      </span>
    </>
  );
}

const wordsOf = ({ state, text }: FrameSync) =>
  state === "needs_attention" ? `Needs attention. ${text}` : text;

/**
 * What a screen reader is told: offline, a budget file that is lost, needs attention, a conflict, and up
 * to date after one of these. It is not told of syncing, nor of each change that is queued.
 */
function useTold({ sync, conflicts }: Following): string {
  const [told, setTold] = useState("");
  const before = useRef<{ was?: string; conflicts: number }>({ conflicts: 0 });
  useEffect(() => {
    const { was, conflicts: had } = before.current;
    before.current.conflicts = conflicts;
    const news: string[] = [];
    if (conflicts > had) news.push(conflictsIn(conflicts));
    if (sync && sync.state !== "syncing") {
      const isOver = sync.state === "connected";
      // Another reason is news. Another count of what is queued is not.
      const isLost = sync.isLost ? ", and the budget file is lost" : "";
      const now = sync.state === "needs_attention" ? wordsOf(sync) : `${sync.state}${isLost}`;
      if (now !== was && (!isOver || was !== undefined)) news.push(wordsOf(sync));
      before.current.was = isOver ? undefined : now;
    }
    if (conflicts > had && before.current.was === undefined) before.current.was = "conflict";
    if (news.length > 0) setTold(news.join(". "));
  }, [sync, conflicts]);
  return told;
}
