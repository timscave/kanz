import {
  type ComponentProps,
  type ReactNode,
  useEffect,
  useId,
  useLayoutEffect,
  useState,
} from "react";
import { Actions, Hint } from "../../parts/Band";
import { Button } from "../../parts/Button";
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

/** What happened and what can be done, over the two sides. */
export function AboutConflict({ open, settling }: AboutProps) {
  const { conflict, is } = open;
  const isKeptHere = settling?.keep === "mine" && settling.conflict === conflict.conflict;
  const waits = useLasts(isKeptHere);
  const isGone = is === "gone";
  return (
    <div className="conflict-about">
      {is === "changed" && <p className="conflict-changed">{CHANGED}</p>}
      <h2>{isGone ? GONE : conflict.message}</h2>
      <p role="status">{waits ? WAITS : isGone ? whatIsLeft(conflict) : conflict.next}</p>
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

interface SidesProps {
  readonly conflict: Conflict;
  readonly settling: Settling | undefined;
  readonly onKeep: (keep: Keep) => void;
}

/**
 * The two sides, what each one leaves and the button that keeps it. Both buttons look the same, since
 * neither is the better one.
 */
export function Sides({ conflict, settling, onKeep }: SidesProps) {
  const { mine, theirs, theirs_leaves, choices, cannot_keep, with: later } = conflict;
  const button = (keep: Keep, describedBy: string) => {
    const waits = settling?.keep === keep && settling.conflict === conflict.conflict;
    return (
      <ConflictButton
        aria-disabled={settling !== undefined}
        aria-describedby={describedBy}
        onClick={() => settling === undefined && onKeep(keep)}
      >
        {waits ? KEEPS[keep].waits : KEEPS[keep].name}
      </ConflictButton>
    );
  };
  return (
    <>
      <Side
        name="Mine"
        words={mine.here ? "made on this computer, not in the budget" : "not in the budget"}
        leaves={mine.leaves}
        choice={(id) =>
          choices.includes("mine") ? button("mine", id) : <Hint>{cannot_keep}</Hint>
        }
      >
        <Done did={mine.did} when={mine.when} />
      </Side>
      <Side
        name="Theirs"
        words="in the budget now"
        leaves={theirs_leaves}
        choice={(id) => button("theirs", id)}
      >
        {theirs.length === 0 && <p className="conflict-nothing">{AS_IT_IS}</p>}
        {theirs.map(({ did, when, here }, at) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: one that waits has no number, and none has a state
          <Done key={at} did={did} when={when} here={here} />
        ))}
      </Side>
      {later.length > 0 && (
        <div className="conflict-later">
          <h3 className="lines-title">Later changes that need it</h3>
          <ul>
            {later.map(({ conflict: id, did, when, then }) => (
              <li key={id}>
                <Done did={did} when={when} />
                <Hint>{then}</Hint>
              </li>
            ))}
          </ul>
        </div>
      )}
    </>
  );
}

interface SideProps {
  readonly name: string;
  /** Where it was made, and whether the budget has it. */
  readonly words: string;
  readonly leaves: string | null | undefined;
  /** Its button, or why there is none. Given the element that describes it. */
  readonly choice: (describedBy: string) => ReactNode;
  readonly children: ReactNode;
}

function Side({ name, words, leaves, choice, children }: SideProps) {
  const id = useId();
  return (
    <div className="conflict-side">
      <div id={id}>
        <h3 className="lines-title">
          {name} <span>{words}</span>
        </h3>
        {children}
        {leaves && <p className="conflict-leaves">{leaves}</p>}
      </div>
      <Actions>{choice(id)}</Actions>
    </div>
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
