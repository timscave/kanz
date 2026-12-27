import { type MouseEvent, type PointerEvent, useCallback, useMemo, useRef } from "react";

/** How long something has to be there before a click can be meant for it. */
const MOMENT = 500;

/**
 * For what comes in the place of something that was just pressed. The second click of a double click, or
 * an impatient one, was meant for what was there before. So a click counts only when the pointer went
 * down once this had been there for a moment. Nothing shows it: who reads first does not notice. The
 * keyboard needs no such wait, as the focus comes to a button neither by itself nor by such a click.
 *
 * Call `begins` when it comes, and give `guard` to the button or to what is around it.
 */
export function useMeant() {
  const since = useRef(Number.NEGATIVE_INFINITY);
  const isEarly = useRef(false);
  const begins = useCallback(() => {
    since.current = performance.now();
  }, []);
  const guard = useMemo(
    () => ({
      onPointerDownCapture: (event: PointerEvent) => {
        // When it was pressed: a busy page can come to it much later.
        isEarly.current = event.timeStamp - since.current < MOMENT;
      },
      // The focus stays where it is too, or the next Enter would press the button.
      onMouseDownCapture: (event: MouseEvent) => {
        if (isEarly.current) event.preventDefault();
      },
      onClickCapture: (event: MouseEvent) => {
        const isOfKeys = event.detail === 0;
        if (isOfKeys || !isEarly.current) return;
        event.preventDefault();
        event.stopPropagation();
      },
    }),
    [],
  );
  return { begins, guard };
}
