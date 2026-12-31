import { useCallback } from "react";
import { Link, useNavigate } from "react-router";
import { historyAt } from "../../frame/addresses";
import { WordButton } from "../../parts/Button";
import { classes } from "../../parts/classes";
import { GroupHeading } from "../../parts/GroupHeading";
import { Row } from "../../parts/Row";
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
            <li key={id}>
              <Row
                columns="minmax(0, 1fr) auto auto"
                gap={10}
                to={historyAt(id)}
                label={undone ? `${did}, undone` : did}
                holds
              >
                <span className={classes("home-change", undone && "undone")}>
                  {did}
                  {undone && <i>Undone</i>}
                </span>
                <span className="home-when">
                  {day} {time}
                </span>
                {(can_undo || can_redo) && (
                  <WordButton aria-label={`${word}: ${did}`} onClick={() => takeBack(one, seen)}>
                    {word}
                  </WordButton>
                )}
              </Row>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
