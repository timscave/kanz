import { useEffect, useState } from "react";
import { Band, BandTitle, Hint } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { classes } from "../../parts/classes";
import { Icon } from "../../parts/Icon";
import {
  type ChangeDetail,
  type ChangeView,
  type Choice,
  type Seen,
  useRead,
  useWrite,
} from "../../store";

const CHOICES: Readonly<Record<Choice, string>> = {
  undo_later: "Undo those too",
  balance: "Keep those, take back the money",
};
/** True in every state, also when the main server has the change and its answer was lost. */
export const NOT_CONFIRMED = "The main server has not confirmed it yet.";
/** Some changes have the whole budget after them. */
const NAMED = 20;

interface ChangeBandProps {
  readonly id: number;
  /** Told the number that the change has by now. */
  readonly onFound: (id: number, now: number) => void;
  readonly onOpen: (id: number) => void;
  readonly onTakeBack: (one: ChangeView, seen: Seen | undefined) => void;
  readonly onClose: () => void;
}

/** A change: what it did, what it changed, and what taking it back would do. */
export function ChangeBand({ id, onFound, onOpen, onTakeBack, onClose }: ChangeBandProps) {
  const { data, problem, seen } = useRead("get_change", { change: id });
  const now = data?.change.id;
  useEffect(() => {
    if (now !== undefined) onFound(id, now);
  }, [id, now, onFound]);
  return (
    <Band
      label={data?.change.did ?? "Change"}
      columns="clamp(200px, 27.9cqi, 290px) minmax(0, 1fr) clamp(200px, 24.05cqi, 250px)"
      onClose={onClose}
    >
      {data ? (
        <>
          <About detail={data} onOpen={onOpen} />
          <Changed detail={data} />
          <TakeBack detail={data} seen={seen} onTakeBack={onTakeBack} />
        </>
      ) : (
        <div className="change-none">
          <Hint>
            {problem?.code === "not_found"
              ? "This change is not in History."
              : (problem?.message ?? "Looking it up.")}
          </Hint>
        </div>
      )}
    </Band>
  );
}

function About({
  detail,
  onOpen,
}: {
  readonly detail: ChangeDetail;
  readonly onOpen: (id: number) => void;
}) {
  const { title, words, change, depends } = detail;
  const more = depends.length - NAMED;
  return (
    <div>
      <BandTitle title={title} />
      <Hint>{words}</Hint>
      <Queued is={change.queued ?? false} />
      {change.reason && <Hint>{change.reason}</Hint>}
      {depends.length > 0 && (
        <div className="change-later">
          <h3 className="lines-title">Later changes that need it</h3>
          <ul className="change-list">
            {depends.slice(0, NAMED).map((later) => (
              <li key={later.change}>
                <button type="button" onClick={() => onOpen(later.change)}>
                  {later.did}
                </button>
              </li>
            ))}
            {more > 0 && <li>And {more} more</li>}
          </ul>
        </div>
      )}
    </div>
  );
}

/** Once the main server has the change, the words go and their room stays: nothing moves. */
function Queued({ is }: { readonly is: boolean }) {
  const [was, setWas] = useState(is);
  if (is && !was) setWas(true);
  if (!was) return null;
  return (
    <div className={classes(!is && "change-confirmed")}>
      <Hint>Queued. It is saved on this computer. {NOT_CONFIRMED}</Hint>
    </div>
  );
}

interface Figure {
  readonly name: string;
  readonly of: string;
  readonly before: string | null | undefined;
  readonly after: string | null | undefined;
  readonly bad?: boolean;
}

/**
 * The balances it moved. Without any, the fields it set. A transaction that was edited has both: what
 * was typed over is told by nothing else.
 */
function figuresOf({ effect, details, change }: ChangeDetail): Figure[] {
  const moved = [
    ...(effect?.categories ?? []).map((one) => ({ ...one, of: "available", bad: true })),
    ...(effect?.accounts ?? []).map((one) => ({ ...one, of: "balance", bad: false })),
  ].map(({ name, of, before, after, bad }) => ({
    name,
    of,
    before: before.text,
    after: after.text,
    bad: bad && after.milli < 0,
  }));
  const ready = effect?.ready_to_assign;
  if (ready && ready.before.milli !== ready.after.milli) {
    const [before, after] = [ready.before.text, ready.after.text];
    moved.push({ name: "Ready to assign", of: "", before, after, bad: ready.after.milli < 0 });
  }
  const isEdit = change.area === "transactions";
  const set =
    moved.length === 0
      ? details
      : details.filter(({ before, after }) => isEdit && before != null && after != null);
  return [
    ...moved,
    ...set.map(({ what, field, before, after }) => ({ name: what, of: field, before, after })),
  ];
}

function Changed({ detail }: { readonly detail: ChangeDetail }) {
  const figures = figuresOf(detail);
  return (
    <div>
      <h3 className="lines-title">What it changed</h3>
      {figures.length > 0 && (
        <ul className="change-figures" aria-label="What it changed">
          {figures.map(({ name, of, before, after, bad }, index) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: two lines can say the same
            <li key={index}>
              <strong>{name}</strong>
              <span className="change-of">{of}</span>
              <b>{before}</b>
              {before != null && (
                <>
                  <Icon name="arrow" size={13} />
                  <span className="unseen"> to </span>
                </>
              )}
              <b className={classes("after", bad && "bad")}>{after ?? "nothing"}</b>
            </li>
          ))}
        </ul>
      )}
      {detail.stayed && <Hint>{detail.stayed}</Hint>}
    </div>
  );
}

function TakeBack({
  detail,
  seen,
  onTakeBack,
}: {
  readonly detail: ChangeDetail;
  readonly seen: Seen | undefined;
  readonly onTakeBack: (one: ChangeView, seen: Seen | undefined) => void;
}) {
  const run = useWrite();
  const { change, taking_back, choices, depends } = detail;
  const canDo = (change.can_undo || change.can_redo) && depends.length === 0;
  return (
    <div>
      {canDo && (
        <div>
          <Button onClick={() => onTakeBack(change, seen)}>
            {change.undone ? "Redo this change" : "Undo this change"}
          </Button>
        </div>
      )}
      {choices.length === 0 && <Hint>{taking_back}</Hint>}
      {choices.map(({ choice, would }) => (
        <div key={choice} className="change-choice">
          <Button onClick={() => run("undo", { change: change.id, choice }, { basedOn: seen })}>
            {CHOICES[choice]}
          </Button>
          <Hint>{would}</Hint>
        </div>
      ))}
    </div>
  );
}
