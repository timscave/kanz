import {
  type FocusEvent,
  type KeyboardEvent,
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { isPlain, keepOneTabStop, moveBy, rowsIn } from "./roving";
import "./VirtualList.css";

export const ROW = 31;
/** 15 px of type at 1.25, with 15 px above and 6 below. */
export const HEADING = 39.75;
/** Lines drawn past each edge, so that a quick scroll has something to show. */
const SPARE = 8;
/** What is taken to be in view until the browser has said. */
const FIRST_HEIGHT = 800;

interface VirtualListProps<Item> {
  readonly label: string;
  readonly items: readonly Item[];
  readonly keyOf: (item: Item) => string | number;
  /** Draws an item, as one `Row`, with what `under` makes room for. */
  readonly row: (item: Item, index: number) => ReactNode;
  /** Whether a heading stands before this item. Asked of every item, so it must be quick. */
  readonly startsGroup?: (item: Item, previous: Item | undefined) => boolean;
  /** Draws that heading, `HEADING` high. */
  readonly heading?: (item: Item, index: number) => ReactNode;
  /** How high what the item shows under its row is, in pixels. Asked of every item. */
  readonly under?: (item: Item) => number;
  /** The item to have in view, such as the one open in the drawer. */
  readonly selected?: string | number;
  /**
   * A key went to another line. Give it while something is open beside the list, to open that line there
   * too.
   */
  readonly onWalk?: (item: Item) => void;
  /** Called when the last lines come into view, for a list that has more. */
  readonly onEnd?: () => void;
}

/** Where each item starts, and at the end how high the list is. A heading belongs to its item. */
function measure<Item>(
  items: readonly Item[],
  startsGroup: ((item: Item, previous: Item | undefined) => boolean) | undefined,
  under: ((item: Item) => number) | undefined,
): Float64Array {
  const tops = new Float64Array(items.length + 1);
  let top = 0;
  items.forEach((item, index) => {
    tops[index] = top;
    top += ROW + (startsGroup?.(item, items[index - 1]) ? HEADING : 0) + (under?.(item) ?? 0);
  });
  tops[items.length] = top;
  return tops;
}

/** The last item that starts at or above `top`. */
export function itemAt(tops: Float64Array, top: number): number {
  let low = 0;
  let high = Math.max(0, tops.length - 2);
  while (low < high) {
    const middle = Math.ceil((low + high) / 2);
    if ((tops[middle] ?? 0) <= top) low = middle;
    else high = middle - 1;
  }
  return low;
}

const scrollerOf = (element: Element): Element => {
  for (let at = element.parentElement; at; at = at.parentElement) {
    if (/auto|scroll/.test(getComputedStyle(at).overflowY)) return at;
  }
  return document.documentElement;
};

/**
 * A long list in a page that scrolls: only the lines in view are drawn. Up, Down, Page Up, Page Down,
 * Home and End walk it, and Enter opens a line.
 */
export function VirtualList<Item>(props: VirtualListProps<Item>) {
  const { label, items, keyOf, row, startsGroup, heading, under, selected } = props;
  const { onWalk, onEnd } = props;
  const list = useRef<HTMLUListElement>(null);
  const [view, setView] = useState({ top: 0, height: FIRST_HEIGHT });
  /** The line in the tab order. It is always drawn, so scrolling away never loses the focus. */
  const [stop, setStop] = useState(0);
  const [moved, setMoved] = useState(0);
  const hasFocus = useRef(false);

  const tops = useMemo(() => measure(items, startsGroup, under), [items, startsGroup, under]);
  const height = tops[items.length] ?? 0;

  useLayoutEffect(() => {
    if (!list.current) return;
    const element = list.current;
    const scroller = scrollerOf(element);
    const page = scroller === document.documentElement;
    const look = () => {
      const start = page ? 0 : scroller.getBoundingClientRect().top;
      const top = Math.max(0, start - element.getBoundingClientRect().top);
      const tall = (page ? window.innerHeight : scroller.clientHeight) || FIRST_HEIGHT;
      setView((before) => {
        // Within half the spare lines there is nothing new to draw.
        const near = Math.abs(before.top - top) < (SPARE / 2) * ROW;
        return near && before.height === tall ? before : { top, height: tall };
      });
    };
    look();
    const target = page ? window : scroller;
    target.addEventListener("scroll", look, { passive: true });
    const watch = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(look);
    watch?.observe(scroller);
    return () => {
      target.removeEventListener("scroll", look);
      watch?.disconnect();
    };
  }, []);

  const first = Math.max(0, itemAt(tops, view.top) - SPARE);
  const end = Math.min(items.length, itemAt(tops, view.top + view.height) + 1 + SPARE);
  const isEnd = end === items.length && end > 0;
  // biome-ignore lint/correctness/useExhaustiveDependencies: once for each length the list has
  useEffect(() => {
    if (isEnd) onEnd?.();
  }, [isEnd, items.length]);
  const at = Math.min(stop, Math.max(0, items.length - 1));
  /** The line of the tab order when it is out of view. */
  const apart = items.length > 0 && (at < first || at >= end) ? at : undefined;

  // Kept while the same lines are in view, so that a key that only moves the focus draws nothing.
  const lines = useMemo(() => {
    const drawn = Array.from({ length: Math.max(0, end - first) }, (_, index) => first + index);
    if (apart !== undefined) drawn.push(apart);
    drawn.sort((a, b) => a - b);
    return drawn.map((index) => {
      const item = items[index];
      if (item === undefined) return null;
      return (
        <li
          key={keyOf(item)}
          data-index={index}
          aria-setsize={items.length}
          aria-posinset={index + 1}
          style={{ top: tops[index] ?? 0 }}
        >
          {startsGroup?.(item, items[index - 1]) && heading?.(item, index)}
          {row(item, index)}
        </li>
      );
    });
  }, [first, end, apart, items, tops, keyOf, startsGroup, heading, row]);

  const rowOf = (index: number) => {
    const line = list.current?.querySelector(`[data-index="${index}"]`);
    return line ? rowsIn(line)[0] : undefined;
  };

  useLayoutEffect(() => {
    if (list.current) keepOneTabStop(rowsIn(list.current), rowOf(at));
  });

  // A line with the focus may come again under another key, or be gone. The one in its place has it then.
  // biome-ignore lint/correctness/useExhaustiveDependencies: only when other lines are drawn
  useLayoutEffect(() => {
    if (hasFocus.current && document.activeElement === document.body) {
      rowOf(at)?.focus({ preventScroll: true });
    }
  }, [lines]);

  // After a key moved, the line it moved to is drawn and takes the focus.
  // biome-ignore lint/correctness/useExhaustiveDependencies: only a key moves the focus
  useLayoutEffect(() => {
    if (moved === 0) return;
    const button = rowOf(at);
    button?.focus({ preventScroll: true });
    button?.closest("li")?.scrollIntoView?.({ block: "nearest" });
  }, [moved]);

  // The selected line comes into view when another is selected, not when the list changes.
  // biome-ignore lint/correctness/useExhaustiveDependencies: as above
  useLayoutEffect(() => {
    if (selected === undefined) return;
    const index = items.findIndex((item) => keyOf(item) === selected);
    if (index < 0) return;
    setStop(index);
    const line = list.current;
    if (!line || rowOf(index)) return;
    const scroller = scrollerOf(line);
    const start = line.getBoundingClientRect().top - scroller.getBoundingClientRect().top;
    scroller.scrollTop += start + (tops[index] ?? 0) - scroller.clientHeight / 2;
  }, [selected]);

  const indexOf = (target: EventTarget): number | undefined => {
    if (!(target instanceof HTMLElement) || target.dataset.row === undefined) return undefined;
    return Number(target.closest("li")?.dataset.index);
  };

  const onKeyDown = (event: KeyboardEvent) => {
    const from = indexOf(event.target);
    if (from === undefined || !isPlain(event)) return;
    const page = Math.max(1, Math.floor(view.height / ROW) - 2);
    const to =
      event.key === "PageDown"
        ? Math.min(from + page, items.length - 1)
        : event.key === "PageUp"
          ? Math.max(from - page, 0)
          : moveBy(event.key, from, items.length);
    if (to === undefined) return;
    event.preventDefault();
    setStop(to);
    setMoved((count) => count + 1);
    const item = items[to];
    if (to !== from && item !== undefined) onWalk?.(item);
  };

  const onFocus = (event: FocusEvent) => {
    const index = indexOf(event.target);
    hasFocus.current = index !== undefined;
    if (index !== undefined) setStop(index);
  };

  return (
    <ul
      ref={list}
      aria-label={label}
      className="virtual-list"
      style={{ height }}
      onKeyDown={onKeyDown}
      onFocus={onFocus}
      onBlur={() => {
        hasFocus.current = false;
      }}
    >
      {lines}
    </ul>
  );
}
