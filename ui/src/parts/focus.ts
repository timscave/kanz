import { type KeyboardEvent, type RefObject, useLayoutEffect, useRef, useState } from "react";

/** The row of the page that is open, or else the one Tab stops at. A popover on a row has it as `anchor`. */
export const openRow = (): HTMLElement | null =>
  document.querySelector<HTMLElement>('main > .page [data-row][aria-current="true"]') ??
  document.querySelector<HTMLElement>('main > .page [data-row][tabindex="0"]');

const OVER_ALL = "dialog, [role=dialog]";

/**
 * Brings the focus into what has opened and back out when it closes. A field with `autoFocus` has it by
 * then, else `box` takes it. It goes back to where it was, or to the open row when that is gone. While it is
 * `beside` what a person goes on doing, the focus stays there.
 */
export function useFocusInside(box: RefObject<HTMLElement | null>, beside = false) {
  const [before] = useState(() => document.activeElement);
  const focus = useRef({
    /** Where it goes back to. */
    opener: before,
    /** It is on its way there. */
    isLeaving: false,
    /** What had it then. React's strict mode closes everything once and opens it again. */
    held: undefined as HTMLElement | undefined,
  });

  useLayoutEffect(() => {
    const open = box.current;
    const { held } = focus.current;
    focus.current.held = undefined;
    if (held) return held.focus({ preventScroll: true });
    const active = document.activeElement;
    if (!open || beside || open.contains(active)) return;
    // A drawer that is drawn anew under a popover or a modal takes nothing from it.
    if (active?.closest(OVER_ALL) && !open.closest(OVER_ALL)) return;
    focus.current.opener = active;
    open.focus({ preventScroll: true });
  }, [box, beside]);

  useLayoutEffect(() => {
    const open = box.current;
    const now = focus.current;
    return () => {
      const focused = document.activeElement;
      const isInside = focused instanceof HTMLElement && open?.contains(focused);
      // It went elsewhere meanwhile, and stays there.
      if (focused !== document.body && !isInside) return;
      if (isInside) now.held = focused;
      const { opener } = now;
      const isThere =
        opener instanceof HTMLElement && opener.isConnected && opener !== document.body;
      now.isLeaving = true;
      (isThere ? opener : openRow())?.focus();
      now.isLeaving = false;
    };
  }, [box]);

  return focus;
}

const STOPS = "a[href], button, input, select, textarea, [tabindex]";

/** What Tab stops at inside of `box`, in its order. */
const stopsIn = (box: Element): HTMLElement[] =>
  [...box.querySelectorAll<HTMLElement>(STOPS)].filter(
    (one) =>
      one.tabIndex >= 0 &&
      // One of a set has the stop: the chosen one.
      !one.matches(":disabled, [type=radio]:not(:checked)") &&
      (one.checkVisibility?.() ?? true),
  );

/**
 * For a Tab that would leave `box`: the stop at its other end. Nothing for any other key. A date has stops
 * of its own inside, which only the browser knows.
 */
export function tabbedOut(event: KeyboardEvent, box: Element | null): HTMLElement | undefined {
  if (event.key !== "Tab" || event.defaultPrevented || !box) return undefined;
  const { target } = event;
  if (target instanceof Element && target.matches("[type=date]")) return undefined;
  const stops = stopsIn(box);
  const [first, last] = [stops[0], stops.at(-1)];
  if (event.shiftKey) return target === first || target === box ? last : undefined;
  return target === last ? first : undefined;
}
