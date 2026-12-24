import { type RefObject, useLayoutEffect, useState } from "react";

/** How wide an element is drawn, for what is placed by its width. `first` until it is known. */
export function useWidth(element: RefObject<Element | null>, first: number): number {
  const [width, setWidth] = useState(first);
  useLayoutEffect(() => {
    if (!element.current) return;
    const watched = element.current;
    const measure = () => setWidth(watched.getBoundingClientRect().width || first);
    measure();
    const watch = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(measure);
    watch?.observe(watched);
    return () => watch?.disconnect();
  }, [element, first]);
  return width;
}
