import type { ReactNode } from "react";
import { classes } from "./classes";
import { Icon } from "./Icon";
import { Square } from "./Square";
import { hue } from "./types";
import "./GroupHeading.css";

interface GroupHeadingProps {
  readonly name: string;
  /** The square before the name. A section that is not a group has none. */
  readonly colour?: string;
  /** A few words after the name: "23 transactions". */
  readonly words?: string;
  /** The figure on the right. */
  readonly figure?: string;
  /** A click on the name opens the group itself. It is one of the rows of its `List`. */
  readonly onOpen?: () => void;
  /** It can be dragged to another place. */
  readonly grip?: boolean;
  /** A click on the name folds the group or opens it again. */
  readonly onFold?: () => void;
  readonly folded?: boolean;
  /** The bar of the whole group, drawn while it is folded. */
  readonly track?: ReactNode;
  /** A button or a link on the right. */
  readonly action?: ReactNode;
}

/** The small capital heading a section starts with. */
export function GroupHeading(props: GroupHeadingProps) {
  const { name, colour, words, figure, onOpen, grip, track, action } = props;
  const { onFold, folded = false } = props;
  const title = (
    <>
      {grip && <Icon name="grip" size={14} stroke={2.4} />}
      {colour && <Square colour={colour} size={grip ? 11 : 10} />}
      {name}
      {folded && <Icon name="chevR" size={13} stroke={2.2} />}
    </>
  );
  return (
    <div className={classes("group-heading", folded && "folded")} style={hue(colour)}>
      <h2>
        {onFold ? (
          <button type="button" aria-expanded={!folded} onClick={onFold}>
            {title}
          </button>
        ) : onOpen ? (
          <button type="button" data-row="" onClick={onOpen}>
            {title}
          </button>
        ) : (
          title
        )}
      </h2>
      {words !== undefined && <span className="group-words">{words}</span>}
      {folded && <div className="group-track">{track}</div>}
      {figure !== undefined && <span className="group-figure">{figure}</span>}
      {action && <div className="group-action">{action}</div>}
    </div>
  );
}

interface ColumnHeadingProps {
  readonly name: string;
  readonly words?: string;
  /** The same widths as the rows under it. */
  readonly columns: string;
  readonly gap?: number;
  /** How many of the columns the name takes. */
  readonly span: number;
  /** The names of the columns after it. */
  readonly heads: readonly ColumnHead[];
}

interface ColumnHead {
  readonly name: string;
  readonly end?: boolean;
  /** Drawn in place of the name, such as the months of a calendar. */
  readonly drawn?: ReactNode;
}

/** A section's heading that names the columns of its rows too. */
export function ColumnHeading({ name, words, columns, gap = 14, span, heads }: ColumnHeadingProps) {
  return (
    <div className="group-heading columns" style={{ gridTemplateColumns: columns, gap }}>
      <div className="column-title" style={{ gridColumn: `1 / span ${span}` }}>
        <h2>{name}</h2>
        {words !== undefined && <span className="group-words">{words}</span>}
      </div>
      {heads.map((head) => (
        <span key={head.name} className={classes("column-head", head.end && "end")}>
          {head.drawn ?? head.name}
        </span>
      ))}
    </div>
  );
}
