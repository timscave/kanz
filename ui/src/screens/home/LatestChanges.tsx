import { useCallback } from "react";
import { Link, useNavigate } from "react-router";
import { historyAt } from "../../frame/addresses";
import { WordButton } from "../../parts/Button";
import { GroupHeading } from "../../parts/GroupHeading";
import { useLines } from "../../store";
import { useTakeBack } from "../history/useTakeBack";

const SHOWN = 3;

/** The last things that were done, by anyone, each with Undo. */
export function LatestChanges() {
  const { lines, seen } = useLines("list_changes", {});
  const navigate = useNavigate();
  const onChoice = useCallback((id: number) => navigate(historyAt(id)), [navigate]);
  const takeBack = useTakeBack(onChoice);
  if (lines.length === 0) return null;
  return (
    <section aria-label="Latest changes" className="home-changes">
      <GroupHeading name="Latest changes" action={<Link to={historyAt()}>All changes</Link>} />
      <ul>
        {lines.slice(0, SHOWN).map((one) => {
          const { id, did, day, time, undone, can_undo, can_redo } = one;
          const word = undone ? "Redo" : "Undo";
          return (
            <li key={id} className="home-line">
              <Link to={historyAt(id)} className={undone ? "undone" : undefined}>
                {did}
              </Link>
              {undone && <i>Undone</i>}
              <span>
                {day} {time}
              </span>
              {(can_undo || can_redo) && (
                <WordButton aria-label={`${word}: ${did}`} onClick={() => takeBack(one, seen)}>
                  {word}
                </WordButton>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
