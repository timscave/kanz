import {
  type FocusEvent,
  type KeyboardEvent,
  type ReactNode,
  useLayoutEffect,
  useRef,
} from "react";
import { isPlain, keepOneTabStop, moveBy, rowsIn } from "./roving";

interface ListProps {
  /** Its name for a screen reader. */
  readonly label: string;
  readonly className?: string;
  /**
   * An arrow went to another row, whose `id` this is. Give it while something is open beside the list, to
   * open that row there too.
   */
  readonly onWalk?: (id: string) => void;
  /** Rows, with headings or columns between them as wanted. */
  readonly children: ReactNode;
}

/**
 * Rows that are walked with Up, Down, Home and End, in the order of the document. Enter opens one.
 * For a list too long to draw whole, `VirtualList`.
 */
export function List({ label, className, onWalk, children }: ListProps) {
  const list = useRef<HTMLElement>(null);
  const last = useRef<HTMLElement>(null);

  // After every drawing: the rows may have changed. The stop is the row last used, else the selected
  // one, else the first.
  useLayoutEffect(() => {
    if (!list.current) return;
    const rows = rowsIn(list.current);
    const stop =
      rows.find((row) => row === last.current) ??
      rows.find((row) => row.getAttribute("aria-current") === "true") ??
      rows[0];
    keepOneTabStop(rows, stop);
  });

  const onFocus = (event: FocusEvent) => {
    const row = event.target as HTMLElement;
    if (!list.current || row.dataset.row === undefined) return;
    last.current = row;
    keepOneTabStop(rowsIn(list.current), row);
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (!list.current || !isPlain(event)) return;
    const rows = rowsIn(list.current);
    const at = rows.indexOf(event.target as HTMLElement);
    if (at < 0) return;
    const to = moveBy(event.key, at, rows.length);
    if (to === undefined) return;
    event.preventDefault();
    const row = rows[to];
    row?.focus();
    if (to !== at && row?.dataset.row) onWalk?.(row.dataset.row);
  };

  return (
    <section
      ref={list}
      aria-label={label}
      className={className}
      onFocus={onFocus}
      onKeyDown={onKeyDown}
    >
      {children}
    </section>
  );
}
