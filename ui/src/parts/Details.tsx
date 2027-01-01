import type { ReactNode } from "react";
import { Link } from "react-router";
import { classes } from "./classes";
import "./Details.css";

/** Figures with their name before them: "Assigned 300.00". */
export function Facts({ facts }: { readonly facts: readonly (readonly [string, string])[] }) {
  return (
    <div className="facts">
      {facts.map(([name, value]) => (
        <span key={name}>
          {name} <b>{value}</b>
        </span>
      ))}
    </div>
  );
}

/** The words over a field or a row of buttons. `need` is more needed. */
export function Lead({
  need,
  children,
}: {
  readonly need?: boolean;
  readonly children: ReactNode;
}) {
  return <p className={classes("lead", need && "need")}>{children}</p>;
}

/** A sentence that explains, in smaller type. */
export function Hint({ children }: { readonly children: ReactNode }) {
  return <p className="hint">{children}</p>;
}

/**
 * Buttons and fields on one line, that go on to the next when there is no room. `apart` is for what
 * deletes: it is under the others, with a line between.
 */
export function Actions({
  apart,
  children,
}: {
  readonly apart?: boolean;
  readonly children: ReactNode;
}) {
  return <div className={classes("actions", apart && "apart-from")}>{children}</div>;
}

export interface Line {
  readonly id: string | number;
  readonly name: string;
  readonly words?: ReactNode;
  readonly figure: string;
  /** The address it opens. */
  readonly to?: string;
}

interface LinesProps {
  readonly title: string;
  readonly words?: string;
  readonly lines: readonly Line[];
}

/** A short list of what is behind something: this month's transactions, or what went in. */
export function Lines({ title, words, lines }: LinesProps) {
  return (
    <div>
      <h3 className="lines-title">
        {title}
        {words !== undefined && <span>{words}</span>}
      </h3>
      <ul className="lines">
        {lines.map(({ id, name, words: after, figure, to }) => {
          const cells = (
            <>
              {name}
              <span>{after}</span>
              <b>{figure}</b>
            </>
          );
          return <li key={id}>{to === undefined ? cells : <Link to={to}>{cells}</Link>}</li>;
        })}
      </ul>
    </div>
  );
}
