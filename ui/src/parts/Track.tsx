import type { ReactNode } from "react";
import { Chip } from "./Chip";
import { type Amount, hue } from "./types";
import "./Track.css";

const WIDTH = 150;
/** 150 px is 4 500.00, and the longest a bar gets. */
const SCALE = 4_500_000;

const share = (part: number, whole: number): number =>
  whole > 0 ? Math.min(100, Math.max(0, (part / whole) * 100)) : 0;

/** A bar is as long as an amount, and does not write it. */
type Length = Pick<Amount, "milli">;

interface TrackProps {
  /** What the category had. The length of the bar. */
  readonly had: Length;
  /** What was spent, above zero. The dark part, and red past the end of the bar. */
  readonly spent: Length;
  /** The amount 150 px stand for, for a budget in larger or smaller figures. */
  readonly scale?: number;
  readonly colour?: string;
  /** A few words after the bar. */
  readonly children?: ReactNode;
}

/** A bar to scale: every one on a screen can be compared with the others. */
export function Track({ had, spent, scale = SCALE, colour, children }: TrackProps) {
  const pixels = (milli: number) => {
    const px = milli > 0 ? Math.min(WIDTH, Math.max(3, Math.round((milli / scale) * WIDTH))) : 0;
    return `calc(${px}px * var(--track-zoom))`;
  };
  const over = spent.milli - had.milli;
  return (
    <div className="track" style={hue(colour)}>
      <div
        className="track-bar"
        style={{ width: pixels(had.milli), marginRight: over > 0 ? pixels(over) : undefined }}
      >
        <i style={{ width: `${over > 0 ? 100 : share(spent.milli, had.milli)}%` }} />
        {over > 0 && <u style={{ width: pixels(over) }} />}
      </div>
      {children}
    </div>
  );
}

interface GoalTrackProps {
  readonly saved: Amount;
  /** The whole amount wanted: the outline. */
  readonly wanted: Amount;
  readonly colour?: string;
  readonly children?: ReactNode;
}

/** The outline is the whole goal and the fill the share saved. Its length says nothing. */
export function GoalTrack({ saved, wanted, colour, children }: GoalTrackProps) {
  return (
    <div className="track" style={hue(colour)}>
      <div className="track-bar goal">
        <i style={{ width: `${Math.round(share(saved.milli, wanted.milli))}%` }} />
      </div>
      {children}
    </div>
  );
}

/**
 * The words after a bar: "643.00 more needed", or "of 1 440.00" for a goal. Without room for all of
 * them they break where a common space is, and the first line shows.
 */
export function TrackWords({
  need,
  children,
}: {
  readonly need?: boolean;
  readonly children: ReactNode;
}) {
  return (
    <span className={need ? "track-words need" : "track-words"}>
      {need ? <Chip tone="need">{children}</Chip> : children}
    </span>
  );
}
