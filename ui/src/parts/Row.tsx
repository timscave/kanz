import { type ReactNode, useId, useLayoutEffect, useRef } from "react";
import { Link } from "react-router";
import { Chip } from "./Chip";
import { classes } from "./classes";
import { hue } from "./types";
import "./Row.css";

interface RowProps {
  /** What `onWalk` of its `List` is told. */
  readonly id?: string | number;
  /** The widths of the columns, as `grid-template-columns` takes them. */
  readonly columns?: string;
  /** Between the columns, in pixels. */
  readonly gap?: number;
  /** The colour of the group it belongs to, for its track or its square. */
  readonly colour?: string;
  readonly selected?: boolean;
  /** It is on the same day as the row above, so there is no line between them. */
  readonly same?: boolean;
  /** Opens it. A row without it is a line of text. */
  readonly onOpen?: () => void;
  /** Where it goes, for a row that leaves the list. It is a link then. */
  readonly to?: string;
  /** It has a field or a button of its own, which a screen reader must reach too. */
  readonly holds?: boolean;
  /** Whether what is under it is shown, for a row that has something there. */
  readonly expanded?: boolean;
  /** Its name for a screen reader, when the texts in it do not say it. */
  readonly label?: string;
  readonly children: ReactNode;
}

/**
 * A line of a list. The button that opens it lies under its whole width, so that a row can hold a
 * field or another button and stay valid.
 */
export function Row(props: RowProps) {
  const { columns, gap, colour, selected, same, onOpen, to, holds, label } = props;
  const { id: named, expanded, children } = props;
  const id = useId();
  const row = useRef<HTMLDivElement>(null);
  const opens = onOpen !== undefined || to !== undefined;
  const button = {
    className: "row-button",
    "data-row": named ?? "",
    "aria-label": label,
    "aria-labelledby": label === undefined ? id : undefined,
    "aria-current": selected ? ("true" as const) : undefined,
    "aria-expanded": expanded,
  };
  useLayoutEffect(() => {
    if (selected) row.current?.scrollIntoView?.({ block: "nearest" });
  }, [selected]);
  return (
    <div
      ref={row}
      className={classes("row", selected && "selected", same && "same", opens && "opens")}
      style={hue(colour)}
    >
      {to !== undefined ? (
        <Link {...button} to={to} />
      ) : (
        onOpen && <button {...button} type="button" onClick={onOpen} />
      )}
      <div
        id={id}
        className="row-cells"
        // The button's name is these cells, so a screen reader does not read them again.
        aria-hidden={(opens && !holds) || undefined}
        style={{ gridTemplateColumns: columns, gap: gap ?? (columns && "var(--list-gap)") }}
      >
        {children}
      </div>
    </div>
  );
}

/** The name at the start of a row. */
export function RowName({ children }: { readonly children: ReactNode }) {
  return <span className="row-name">{children}</span>;
}

/** A few words in smaller type. `need` is more needed or needs a category. */
export function RowWords({
  tone,
  children,
}: {
  readonly tone?: "need";
  readonly children?: ReactNode;
}) {
  return <span className={classes("row-words", tone)}>{children}</span>;
}

/** The figure at the end of a row. */
export function RowFigure({
  tone,
  children,
}: {
  /** `zero` is an amount of nothing, `debt` an amount owed, `need` more needed, `bad` overspent. */
  readonly tone?: "zero" | "debt" | "need" | "bad";
  readonly children?: ReactNode;
}) {
  const isChip = tone === "bad" || tone === "need";
  return (
    <span className={classes("row-figure", tone)}>
      {isChip ? <Chip tone={tone}>{children}</Chip> : children}
    </span>
  );
}
