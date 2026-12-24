import type { ReactNode } from "react";
import "./Bar.css";

interface BarProps {
  /** The words on the left, a `Filters`. */
  readonly children?: ReactNode;
  /** Fields and buttons on the right. */
  readonly actions?: ReactNode;
}

/** The line under the header. */
export function Bar({ children, actions }: BarProps) {
  return (
    <div className="bar">
      {children}
      {actions && <div className="bar-actions">{actions}</div>}
    </div>
  );
}

export interface Filter<Id extends string> {
  readonly id: Id;
  readonly name: string;
  readonly count?: number;
}

interface FiltersProps<Id extends string> {
  /** What the words choose, for a screen reader: "Show". */
  readonly label: string;
  readonly options: readonly Filter<Id>[];
  readonly value: Id;
  readonly onChange: (id: Id) => void;
}

export function Filters<Id extends string>({ label, options, value, onChange }: FiltersProps<Id>) {
  return (
    // biome-ignore lint/a11y/useSemanticElements: a fieldset cannot be laid out as a line of words
    <div className="filters" role="group" aria-label={label}>
      {options.map(({ id, name, count }) => (
        <button
          key={id}
          type="button"
          aria-pressed={id === value}
          onClick={() => id !== value && onChange(id)}
        >
          {name}
          {count !== undefined && (
            <>
              {" "}
              <span>{count}</span>
            </>
          )}
        </button>
      ))}
    </div>
  );
}
