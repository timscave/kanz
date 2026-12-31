import { type ReactNode, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { LevelContext, useKeys, useLevel } from "../frame/keys";
import { tabbedOut, useFocusInside } from "./focus";
import { PanelBody, PanelFoot, PanelInside, type PanelProps } from "./Panel";
import "./Popover.css";

/** Between it and what it belongs to. */
const GAP = 4;
/** Between it and the edges of the window. */
const EDGE = 8;

type Box = Pick<DOMRect, "left" | "top" | "bottom">;
interface Size {
  readonly width: number;
  readonly height: number;
}

/**
 * Where it is: under `anchor`, or above it when there is room there alone. With no room at either, or when the
 * anchor was scrolled away, it is as near as it can be. It is in the window wherever the anchor is.
 */
export function placeBy(anchor: Box, { width, height }: Size, window: Size) {
  const within = (at: number, size: number, all: number) =>
    Math.max(EDGE, Math.min(at, all - size - EDGE));
  const under = anchor.bottom + GAP;
  const above = anchor.top - GAP - height;
  const fitsUnder = under + height <= window.height - EDGE;
  return {
    left: within(anchor.left, width, window.width),
    top: within(fitsUnder || above < EDGE ? under : above, height, window.height),
  };
}

const TAKES_FOCUS = "a[href], button, input, label, select, textarea, [tabindex]";

interface PopoverProps extends PanelProps {
  /**
   * The row or the button it belongs to, looked for each time it is placed, as a row can be drawn anew.
   * `openRow` of `focus.ts` is the open row of the list.
   */
  readonly anchor: () => Element | null | undefined;
  /** Its buttons: Cancel, then the one that commits. */
  readonly foot: ReactNode;
}

/**
 * On a row or a button, for one amount. Enter commits it. Esc, a press outside and a focus that goes
 * elsewhere close it. Draw it from anywhere: it goes to the end of the page, or of the dialog that its anchor
 * is in.
 */
export function Popover(props: PopoverProps) {
  const { anchor, title, label = title, onClose, onSubmit, foot, children } = props;
  const box = useRef<HTMLDivElement>(null);
  const [host] = useState(() => anchor()?.closest("dialog") ?? document.body);
  const level = useLevel("popover");
  useKeys({ close: onClose }, level);
  const focus = useFocusInside(box);
  const latest = useRef({ anchor, onClose });

  const place = useCallback(() => {
    const open = box.current;
    const by = latest.current.anchor()?.getBoundingClientRect();
    if (!open || !by) return;
    const size = { width: open.offsetWidth, height: open.offsetHeight };
    const { left, top } = placeBy(by, size, { width: innerWidth, height: innerHeight });
    open.style.left = `${left}px`;
    open.style.top = `${top}px`;
  }, []);

  // After every drawing: the row may have gone elsewhere with it.
  useLayoutEffect(() => {
    latest.current = { anchor, onClose };
    place();
  });
  useLayoutEffect(() => {
    const watch = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(place);
    if (box.current) watch?.observe(box.current);
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      watch?.disconnect();
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
    };
  }, [place]);

  useEffect(() => {
    const onPress = ({ target }: PointerEvent) => {
      if (!(target instanceof Element) || box.current?.contains(target)) return;
      const isOpener = focus.current.opener?.contains(target);
      const rest = new AbortController();
      const during = { capture: true, signal: rest.signal };
      // On nothing, the press leaves the focus where it has just gone back to.
      document.addEventListener(
        "mousedown",
        (event) => !target.closest(TAKES_FOCUS) && event.preventDefault(),
        during,
      );
      // On the button that opened it, the click would open it again.
      document.addEventListener("click", (event) => isOpener && event.stopPropagation(), during);
      for (const end of ["click", "pointerdown"]) {
        document.addEventListener(end, () => rest.abort(), during);
      }
      latest.current.onClose();
    };
    document.addEventListener("pointerdown", onPress, true);
    return () => document.removeEventListener("pointerdown", onPress, true);
  }, [focus]);

  return createPortal(
    <LevelContext value={level}>
      <div
        ref={box}
        className="popover"
        role="dialog"
        tabIndex={-1}
        aria-label={label}
        onBlur={({ relatedTarget }) => {
          // Without it the window itself lost the focus, and gets it back.
          if (!relatedTarget || focus.current.isLeaving) return;
          if (!box.current?.contains(relatedTarget)) onClose();
        }}
        onKeyDown={(event) => {
          if (!tabbedOut(event, box.current)) return;
          // Tab goes on from what it belongs to, and Shift Tab back to it. That closes it. A modal around it
          // would take the Tab to its own start.
          event.stopPropagation();
          if (event.shiftKey) event.preventDefault();
          const { opener } = focus.current;
          if (opener instanceof HTMLElement) opener.focus();
        }}
      >
        <PanelInside className="popover-inside" onSubmit={onSubmit}>
          <h2 className="panel-title">{title}</h2>
          <PanelBody>{children}</PanelBody>
          <PanelFoot>{foot}</PanelFoot>
        </PanelInside>
      </div>
    </LevelContext>,
    host,
  );
}
