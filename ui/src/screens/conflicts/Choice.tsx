import { type ComponentProps, useEffect, useId, useLayoutEffect, useState } from "react";
import { Button } from "../../parts/Button";
import { Actions, Hint } from "../../parts/Details";
import { Drawer } from "../../parts/Drawer";
import { capital } from "../../parts/formats";
import { useMeant } from "../../parts/useMeant";
import type { Conflict, Keep, Moment, Settling } from "../../store";
import type { OpenConflict } from "./useOpenConflict";
import "./Choice.css";

const GONE = "This conflict was settled elsewhere.";
const CHANGED = "This conflict has changed. Look at it again.";
const AS_IT_IS = "The budget as it is, without this change.";
const WAITS = "Waiting for the main server. This can take a few seconds.";
const KEEPS: Readonly<Record<Keep, { readonly name: string; readonly waits: string }>> = {
  mine: { name: "Keep mine", waits: "Keeping mine" },
  theirs: { name: "Keep theirs", waits: "Keeping theirs" },
};

const whatIsLeft = ({ mine }: Conflict) => `There is nothing left to choose for “${mine.did}”.`;

/** What a screen reader hears when the focus comes to it: the title, and what to do. */
export function wordsOf({ conflict, is }: OpenConflict): string {
  if (is === "gone") return `${GONE} ${whatIsLeft(conflict)}`;
  const { message, next } = conflict;
  return `${is === "changed" ? `${CHANGED} ` : ""}${message} ${next}`;
}

/** How long a choice takes before its wait is told. Most are over by then. */
const SOON = 700;

function useLasts(is: boolean): boolean {
  const [lasts, setLasts] = useState(false);
  useEffect(() => {
    if (!is) return;
    const timer = setTimeout(() => setLasts(true), SOON);
    return () => {
      clearTimeout(timer);
      setLasts(false);
    };
  }, [is]);
  return is && lasts;
}

interface AboutProps {
  readonly open: OpenConflict;
  readonly settling: Settling | undefined;
}

/** What happened. */
const titleOf = ({ conflict, is }: OpenConflict) => (is === "gone" ? GONE : conflict.message);

/** That it is not what it was when it was read. */
function Changed({ is }: OpenConflict) {
  return is === "changed" && <p className="conflict-changed">{CHANGED}</p>;
}

/** What can be done, or that the choice waits for the main server. */
function WhatToDo({ open: { conflict, is }, settling }: AboutProps) {
  const isKeptHere = settling?.keep === "mine" && settling.conflict === conflict.conflict;
  const waits = useLasts(isKeptHere);
  return (
    <p role="status">{waits ? WAITS : is === "gone" ? whatIsLeft(conflict) : conflict.next}</p>
  );
}

/** What happened and what can be done, over the two sides on Home. */
export function AboutConflict({ open, settling }: AboutProps) {
  return (
    <div className="conflict-about">
      <Changed {...open} />
      <h2>{titleOf(open)}</h2>
      <WhatToDo open={open} settling={settling} />
    </div>
  );
}

/**
 * A button about a conflict. After a choice the next conflict has its buttons where the ones before were,
 * so a second click there is not for this one. Drawn anew with each conflict.
 */
export function ConflictButton(props: ComponentProps<typeof Button>) {
  const { begins, guard } = useMeant();
  useLayoutEffect(begins, [begins]);
  return <Button {...props} {...guard} />;
}

interface ConflictDrawerProps extends AboutProps {
  readonly beside: boolean;
  readonly onKeep: (keep: Keep) => void;
  /** Opens the conflict that is in the place of one that is gone. Nothing when there is none. */
  readonly onNext: (() => void) | undefined;
  readonly onClose: () => void;
}

/** The open conflict. Its buttons are in the foot, in view and in the same place for each of them. */
export function ConflictDrawer(props: ConflictDrawerProps) {
  const { open, settling, beside, onKeep, onNext, onClose } = props;
  const { conflict, is } = open;
  const id = useId();
  const keep = (which: Keep) => (
    <KeepButton keep={which} side={id + which} {...{ conflict, settling, onKeep }} />
  );
  return (
    <Drawer
      title={titleOf(open)}
      label={wordsOf(open)}
      beside={beside}
      onClose={onClose}
      foot={
        is === "gone" ? (
          onNext && <ConflictButton onClick={onNext}>Next conflict</ConflictButton>
        ) : (
          <div className="conflict-keeps">
            {conflict.choices.includes("mine") ? keep("mine") : <Hint>{conflict.cannot_keep}</Hint>}
            {keep("theirs")}
          </div>
        )
      }
    >
      <div className="conflict-about">
        <Changed {...open} />
        <WhatToDo open={open} settling={settling} />
      </div>
      {is !== "gone" && (
        <>
          <Mine id={`${id}mine`} conflict={conflict} />
          <Theirs id={`${id}theirs`} conflict={conflict} />
          <Later conflict={conflict} />
        </>
      )}
    </Drawer>
  );
}

interface SidesProps {
  readonly conflict: Conflict;
  readonly settling: Settling | undefined;
  readonly onKeep: (keep: Keep) => void;
}

interface KeepButtonProps extends SidesProps {
  readonly keep: Keep;
  /** The element that describes it. */
  readonly side: string;
}

/** Both of them look the same, since neither side is the better one. */
function KeepButton({ keep, side, conflict, settling, onKeep }: KeepButtonProps) {
  const waits = settling?.keep === keep && settling.conflict === conflict.conflict;
  return (
    <ConflictButton
      aria-disabled={settling !== undefined}
      aria-describedby={side}
      onClick={() => settling === undefined && onKeep(keep)}
    >
      {waits ? KEEPS[keep].waits : KEEPS[keep].name}
    </ConflictButton>
  );
}

/** The two sides on Home, each with what it leaves and the button that keeps it. */
export function Sides(props: SidesProps) {
  const { conflict } = props;
  const id = useId();
  return (
    <>
      <div className="conflict-side">
        <Mine id={`${id}mine`} conflict={conflict} />
        <Actions>
          {conflict.choices.includes("mine") ? (
            <KeepButton keep="mine" side={`${id}mine`} {...props} />
          ) : (
            <Hint>{conflict.cannot_keep}</Hint>
          )}
        </Actions>
      </div>
      <div className="conflict-side">
        <Theirs id={`${id}theirs`} conflict={conflict} />
        <Actions>
          <KeepButton keep="theirs" side={`${id}theirs`} {...props} />
        </Actions>
      </div>
      <Later conflict={conflict} />
    </>
  );
}

interface PartProps {
  readonly conflict: Conflict;
}
/** With an `id` for the button that keeps it. */
type SideProps = PartProps & { readonly id: string };

function Mine({ id, conflict: { mine } }: SideProps) {
  return (
    <section id={id} className="conflict-part">
      <h3 className="lines-title">
        Mine{" "}
        <span>{mine.here ? "made on this computer, not in the budget" : "not in the budget"}</span>
      </h3>
      <Done did={mine.did} when={mine.when} />
      {mine.leaves && <p className="conflict-leaves">{mine.leaves}</p>}
    </section>
  );
}

function Theirs({ id, conflict: { theirs, theirs_leaves } }: SideProps) {
  return (
    <section id={id} className="conflict-part">
      <h3 className="lines-title">
        Theirs <span>in the budget now</span>
      </h3>
      {theirs.length === 0 && <p className="conflict-nothing">{AS_IT_IS}</p>}
      {theirs.map(({ did, when, here }, at) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: one that waits has no number, and none has a state
        <Done key={at} did={did} when={when} here={here} />
      ))}
      {theirs_leaves && <p className="conflict-leaves">{theirs_leaves}</p>}
    </section>
  );
}

function Later({ conflict: { with: later } }: PartProps) {
  if (later.length === 0) return null;
  return (
    <section className="conflict-part conflict-later">
      <h3 className="lines-title">Later changes that need it</h3>
      <ul>
        {later.map(({ conflict: id, did, when, then }) => (
          <li key={id}>
            <Done did={did} when={when} />
            <Hint>{then}</Hint>
          </li>
        ))}
      </ul>
    </section>
  );
}

interface DoneProps {
  readonly did: string;
  readonly when: Moment;
  /** It is on the other side, and was made on this computer all the same. */
  readonly here?: boolean;
}

function Done({ did, when, here = false }: DoneProps) {
  return (
    <p className="conflict-did">
      {did}{" "}
      <span>
        {capital(when.text)}
        {here && ", on this computer"}
      </span>
    </p>
  );
}
