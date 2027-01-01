import { useEffect, useState } from "react";
import { Button } from "../../parts/Button";
import { classes } from "../../parts/classes";
import { Actions, Hint } from "../../parts/Details";
import { Drawer } from "../../parts/Drawer";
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

interface ChangeDrawerProps {
  readonly id: number;
  /** Its line in the list, when it is there. */
  readonly line: ChangeView | undefined;
  /** The arrows of the list brought it here. */
  readonly beside: boolean;
  /** Told the number that the change has by now. */
  readonly onFound: (id: number, now: number) => void;
  readonly onOpen: (id: number) => void;
  readonly onTakeBack: (one: ChangeView, seen: Seen | undefined) => void;
  readonly onClose: () => void;
}

/** A change: what it did, what it changed, and what taking it back would do. */
export function ChangeDrawer(props: ChangeDrawerProps) {
  const { id, line, beside, onFound, onOpen, onTakeBack, onClose } = props;
  const { data, problem, seen } = useRead("get_change", { change: id });
  const now = data?.change.id;
  useEffect(() => {
    if (now !== undefined) onFound(id, now);
  }, [id, now, onFound]);
  // Its line knows whether it can be undone. So the button is there at once, and stays while the arrows
  // walk the list.
  const change = data?.change ?? line;
  const canDo = (change?.can_undo || change?.can_redo) && !data?.depends.length;
  return (
    <Drawer
      title={data?.title ?? "Change"}
      label={data?.change.did}
      words={data?.words}
      beside={beside}
      onClose={onClose}
      foot={
        change &&
        canDo && (
          <Button onClick={() => onTakeBack(change, seen)}>
            {change.undone ? "Redo this change" : "Undo this change"}
          </Button>
        )
      }
    >
      {data ? (
        <About detail={data} seen={seen} onOpen={onOpen} />
      ) : (
        <Hint>
          {problem?.code === "not_found"
            ? "This change is not in History."
            : (problem?.message ?? "Looking it up.")}
        </Hint>
      )}
    </Drawer>
  );
}

interface AboutProps {
  readonly detail: ChangeDetail;
  readonly seen: Seen | undefined;
  readonly onOpen: (id: number) => void;
}

function About({ detail, seen, onOpen }: AboutProps) {
  const { change, depends, choices, taking_back } = detail;
  return (
    <>
      <Queued is={change.queued ?? false} />
      {change.reason && <Hint>{change.reason}</Hint>}
      <Changed detail={detail} />
      {depends.length > 0 && <Later depends={depends} onOpen={onOpen} />}
      {/* Only why there is no button. */}
      {choices.length === 0 && !change.can_undo && !change.can_redo && <Hint>{taking_back}</Hint>}
      {choices.length > 0 && <Choices detail={detail} seen={seen} />}
    </>
  );
}

interface LaterProps {
  readonly depends: ChangeDetail["depends"];
  readonly onOpen: (id: number) => void;
}

function Later({ depends, onOpen }: LaterProps) {
  const more = depends.length - NAMED;
  return (
    <section>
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
    </section>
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
    <section>
      <h3 className="lines-title">What it changed</h3>
      {figures.length > 0 && (
        <ul className="change-figures" aria-label="What it changed">
          {figures.map(({ name, of, before, after, bad }, index) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: two lines can say the same
            <li key={index}>
              <span className="change-what">
                {name} <span>{of}</span>
              </span>
              <span className="change-amounts">
                {before != null && (
                  <>
                    <b>{before}</b>
                    <Icon name="arrow" size={13} />
                    <span className="unseen"> to </span>
                  </>
                )}
                <b className={classes(bad && "bad")}>{after ?? "nothing"}</b>
              </span>
            </li>
          ))}
        </ul>
      )}
      {detail.stayed && <Hint>{detail.stayed}</Hint>}
    </section>
  );
}

/** What can be done when later changes need it, each with what it would do. */
function Choices({
  detail,
  seen,
}: {
  readonly detail: ChangeDetail;
  readonly seen: Seen | undefined;
}) {
  const run = useWrite();
  return detail.choices.map(({ choice, would }) => (
    <section key={choice}>
      <Actions>
        <Button
          onClick={() => run("undo", { change: detail.change.id, choice }, { basedOn: seen })}
        >
          {CHOICES[choice]}
        </Button>
      </Actions>
      <Hint>{would}</Hint>
    </section>
  ));
}
