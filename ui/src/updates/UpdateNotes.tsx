/**
 * What opens over the update button: what the update is doing, what a click does, the version, and what
 * is new in it. It is a popover of the browser, so neither the sidebar nor the page can cut it off. It
 * is still in the button's own element, so it comes next with Tab, and the pointer on it is on both.
 */
import {
  type FocusEvent,
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { ReleaseNotes } from "./ReleaseNotes";
import { megabytes, noteTitle, progressOf, releasedOn, type Seen } from "./updates";

/** How long the pointer rests on the button before it opens. Passing over it opens nothing. */
export const OPEN_MS = 300;
/** How long the pointer may be off both before it closes: there is a gap between them. */
export const LEAVE_MS = 150;

/** What is kept free at the edges of the window, and between the two. */
const EDGE = 8;
/** The button starts before this in the strip of icons, and after it in the whole sidebar. */
const STRIP = 60;

interface Spot {
  readonly left?: number;
  readonly bottom?: number;
  /** The height there is for it. */
  readonly room: number;
}

/** Over the button, or beside it when the sidebar is a strip. */
function spotFor(anchor: DOMRect, width: number): Spot {
  const { innerWidth, innerHeight } = window;
  if (anchor.left < STRIP) {
    const bottom = Math.max(EDGE, innerHeight - anchor.bottom);
    return { left: anchor.right + EDGE, bottom, room: innerHeight - bottom - EDGE };
  }
  const centred = anchor.left + anchor.width / 2 - width / 2;
  return {
    left: Math.max(EDGE, Math.min(centred, innerWidth - width - EDGE)),
    bottom: innerHeight - anchor.top + EDGE,
    room: anchor.top - 2 * EDGE,
  };
}

/**
 * Whether it shows, and what decides that. It shows while the pointer or the keyboard's focus is on
 * either, and while there is something to say (`saying`). The focus that a click leaves does not count:
 * it would hold it open once the pointer has gone.
 */
export function useNotes(saying: string | null, button: RefObject<HTMLElement | null>) {
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const [dismissed, setDismissed] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const popover = useRef<HTMLElement>(null);

  const hover = useCallback((on: boolean, after: number) => {
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setHovered(on), after);
  }, []);
  useEffect(() => () => clearTimeout(timer.current), []);

  // When another window opens, such as the one for the password, nothing tells that the pointer left.
  useEffect(() => {
    const away = () => {
      clearTimeout(timer.current);
      setHovered(false);
      setFocused(false);
    };
    window.addEventListener("blur", away);
    return () => window.removeEventListener("blur", away);
  }, []);

  // Coming back after it was dismissed shows it again, and so does something new to say.
  useEffect(() => {
    if (!hovered && !focused) setDismissed(false);
  }, [hovered, focused]);
  useEffect(() => {
    if (saying !== null) setDismissed(false);
  }, [saying]);

  const open = !dismissed && (hovered || focused || saying !== null);
  const dismiss = useCallback(() => {
    clearTimeout(timer.current);
    setDismissed(true);
  }, []);

  useEffect(() => {
    if (!open) return;
    const close = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      if (popover.current?.contains(document.activeElement)) button.current?.focus();
      dismiss();
    };
    document.addEventListener("keydown", close);
    return () => document.removeEventListener("keydown", close);
  }, [open, dismiss, button]);

  const holder = {
    onMouseEnter: () => hover(true, OPEN_MS),
    onMouseLeave: () => hover(false, LEAVE_MS),
    onFocus: (event: FocusEvent<HTMLElement>) => {
      if (event.target.matches(":focus-visible")) setFocused(true);
    },
    onBlur: ({ relatedTarget, currentTarget }: FocusEvent<HTMLElement>) => {
      if (!(relatedTarget instanceof Node && currentTarget.contains(relatedTarget)))
        setFocused(false);
    },
  };
  // Nobody asked for it: it is short then, as the notes would cover the page.
  const brief = !hovered && !focused;
  return { open, brief, holder, popover, dismiss };
}

interface UpdateNotesProps {
  readonly state: Seen;
  /** Why a restart was refused. */
  readonly note: string | null;
  /** Without what is new. */
  readonly brief: boolean;
  readonly anchor: RefObject<HTMLElement | null>;
  readonly popover: RefObject<HTMLElement | null>;
}

export function UpdateNotes({ state, note, brief, anchor, popover }: UpdateNotesProps) {
  const [spot, setSpot] = useState<Spot>({ room: 0 });
  useLayoutEffect(() => {
    const own = popover.current;
    // Not in the markup: with the attribute and no `showPopover`, as in the tests, it stays hidden.
    if (own?.showPopover) {
      own.popover = "manual";
      own.showPopover();
    }
    const place = () => {
      if (anchor.current && own)
        setSpot(spotFor(anchor.current.getBoundingClientRect(), own.offsetWidth));
    };
    place();
    window.addEventListener("resize", place);
    return () => window.removeEventListener("resize", place);
  }, [anchor, popover]);

  const { room, ...at } = spot;
  const facts =
    state.kind === "downloading"
      ? [progressOf(state)]
      : [releasedOn(state.publishedAt), state.size !== null && megabytes(state.size)];
  const byHand = state.kind === "error" ? state.releasePage : undefined;
  const wrong = state.kind === "error" ? state.message : note;
  return (
    <section
      ref={popover}
      className="update-notes"
      aria-label={`What is new in ${state.version}`}
      style={{ ...at, maxHeight: `min(420px, ${room}px)` }}
    >
      <p className="update-title">{noteTitle(state)}</p>
      <p className="update-facts">{[state.version, ...facts].filter(Boolean).join(" · ")}</p>
      {wrong !== null && <p className="update-wrong">{wrong}</p>}
      {!brief && (
        <div className="update-news">
          <ReleaseNotes notes={state.notes} />
        </div>
      )}
      <a className="update-page" href={byHand ?? state.page} target="_blank" rel="noreferrer">
        {byHand === undefined ? "See the release on GitHub" : "Install it by hand from GitHub"}
      </a>
    </section>
  );
}
