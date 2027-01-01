import {
  type CSSProperties,
  type ReactNode,
  type RefObject,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { classes } from "./classes";
import { Square } from "./Square";
import "./Options.css";

export interface Option {
  readonly id: string | number;
  readonly name: string;
  /** A few words on the right: "usually Eating out", or what is available. */
  readonly words?: string;
  /** The colour of its group. */
  readonly colour?: string;
}

/** Drawn at most: past it, typing is the way to the others. */
export const DRAWN = 100;
/** Nine lines, with the edge around them. */
const HEIGHT = 298;
const MARGIN = 1.25;

/** Below the field, or above it when there is more room there, whatever it is inside of. */
function placeUnder(field: DOMRect): CSSProperties {
  const below = window.innerHeight - field.bottom;
  const above = below < HEIGHT && field.top > below;
  const side = above
    ? { bottom: window.innerHeight - field.top + MARGIN }
    : { top: field.bottom + MARGIN };
  const room = (above ? field.top : below) - 12;
  const left = Math.max(8, Math.min(field.left, window.innerWidth - 338));
  return { ...side, left, minWidth: field.width, maxHeight: Math.min(HEIGHT, room) };
}

interface OptionsProps {
  readonly id: string;
  readonly label: string;
  /** What it opens under. */
  readonly field: RefObject<HTMLElement | null>;
  /** The line the arrows are at, which stays in view. */
  readonly lit: number;
  readonly children: ReactNode;
}

/** The lines under a field that is being typed in. */
export function Options({ id, label, field, lit, children }: OptionsProps) {
  const list = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState<CSSProperties>();

  useLayoutEffect(() => {
    const follow = () => {
      if (field.current) setPlace(placeUnder(field.current.getBoundingClientRect()));
    };
    follow();
    window.addEventListener("resize", follow);
    window.addEventListener("scroll", follow, true);
    return () => {
      window.removeEventListener("resize", follow);
      window.removeEventListener("scroll", follow, true);
    };
  }, [field]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: `lit` and `place` decide what is in view
  useLayoutEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView?.({ block: "nearest" });
  }, [lit, place]);

  return (
    <div
      ref={list}
      id={id}
      role="listbox"
      aria-label={label}
      className="options"
      style={place}
      // The focus stays in the field, so that a click on a line is not a way out of it.
      onPointerDown={(event) => event.preventDefault()}
      onMouseDown={(event) => event.preventDefault()}
    >
      {children}
    </div>
  );
}

interface OptionLineProps {
  readonly id: string;
  readonly option: Option;
  readonly lit: boolean;
  /** The line that adds a new name. */
  readonly fresh?: boolean;
  readonly onTake: () => void;
}

export function OptionLine({ id, option, lit, fresh, onTake }: OptionLineProps) {
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: the keys are the field's, which keeps the focus
    // biome-ignore lint/a11y/useFocusableInteractive: as above
    <div
      id={id}
      role="option"
      aria-selected={lit}
      className={classes("option", fresh && "fresh")}
      onClick={onTake}
    >
      {option.colour && <Square colour={option.colour} />}
      {option.name}
      {option.words !== undefined && <span>{option.words}</span>}
    </div>
  );
}
