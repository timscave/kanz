import { type CSSProperties, type ReactNode, useLayoutEffect, useRef, useState } from "react";
import { Link } from "react-router";
import { useKeys } from "../frame/keys";
import { IconButton } from "./Button";
import { Chip } from "./Chip";
import { classes } from "./classes";
import "./Band.css";

interface BandProps {
  /** Its name for a screen reader: what is open in it. */
  readonly label: string;
  readonly onClose: () => void;
  /** The widths of the three columns, as `grid-template-columns` takes them. */
  readonly columns?: string;
  /** It opens while a person goes on in the list, so it leaves the focus there. */
  readonly beside?: boolean;
  /** Three children, one a column: what it is, what you can do, what is behind it. */
  readonly children: ReactNode;
}

/**
 * Where things open, at the bottom of the page. Give it the `key` of what is open, so that opening
 * another starts again. The focus goes to the field that asks for it with `autoFocus`, else to the
 * band, and back to where it was when it closes.
 */
export function Band({ label, onClose, columns, beside = false, children }: BandProps) {
  const band = useRef<HTMLElement>(null);
  const [opener] = useState(() => document.activeElement);
  useKeys({ close: onClose });

  useLayoutEffect(() => {
    const open = band.current;
    if (open && !beside && !open.contains(document.activeElement)) {
      open.focus({ preventScroll: true });
    }
    return () => {
      const focused = document.activeElement;
      if (focused !== document.body && !open?.contains(focused)) return;
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
    };
  }, [opener, beside]);

  return (
    <section
      ref={band}
      className="band"
      tabIndex={-1}
      aria-label={label}
      style={columns ? ({ "--band-columns": columns } as CSSProperties) : undefined}
    >
      {children}
      <div className="band-close">
        <IconButton icon="plus" turned size={16} label="Close" onClick={onClose} />
      </div>
    </section>
  );
}

interface BandTitleProps {
  readonly title: string;
  /** Its group, or a few words. */
  readonly words?: string;
  readonly figure?: string;
  /** Overspent. */
  readonly bad?: boolean;
}

export function BandTitle({ title, words, figure, bad }: BandTitleProps) {
  return (
    <h2 className="band-title">
      <span className="band-name" title={title}>
        {title}
      </span>
      {words !== undefined && <span>{words}</span>}
      {figure !== undefined && <b>{bad ? <Chip tone="bad">{figure}</Chip> : figure}</b>}
    </h2>
  );
}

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

/** The short list of the third column: this month's transactions, or what went in. */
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
