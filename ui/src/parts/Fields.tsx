import { type HTMLAttributes, type ReactNode, useId, useRef } from "react";
import { classes } from "./classes";
import { Icon } from "./Icon";
import "./Fields.css";

/** A label over a field, or before it in a `row` of a list. The text of `error` is read with it. */
export function Labelled({
  label,
  htmlFor,
  error,
  row,
  children,
}: {
  readonly label: string;
  readonly htmlFor: string;
  readonly error?: string;
  readonly row?: boolean;
  readonly children: ReactNode;
}) {
  return (
    <div className={classes("labelled", row && "row-of-form")}>
      <label htmlFor={htmlFor}>{label}</label>
      {children}
      {error !== undefined && (
        <span id={`${htmlFor}-error`} className="field-error" role="alert">
          {error}
        </span>
      )}
    </div>
  );
}

/** What a screen reader is told of a field: whether it was refused, and why. */
export const described = (id: string, error: string | undefined) => ({
  "aria-invalid": error !== undefined || undefined,
  "aria-describedby": error !== undefined ? `${id}-error` : undefined,
});

interface TextFieldProps {
  readonly label: string;
  readonly value: string;
  readonly onChange: (value: string) => void;
  readonly placeholder?: string;
  readonly autoFocus?: boolean;
  readonly disabled?: boolean;
  /** What is wrong with it, in a sentence. */
  readonly error?: string;
  /** `row` has its label before it, in a list of settings. */
  readonly look?: "labelled" | "row";
}

export function TextField(props: TextFieldProps) {
  const { label, value, onChange, placeholder, autoFocus, disabled, error, look } = props;
  const id = useId();
  return (
    <Labelled label={label} htmlFor={id} error={error} row={look === "row"}>
      <span className="field">
        <input
          id={id}
          value={value}
          placeholder={placeholder}
          // biome-ignore lint/a11y/noAutofocus: a form that was just opened starts at its first field
          autoFocus={autoFocus}
          disabled={disabled}
          autoComplete="off"
          // A value that was filled in for a person is replaced by typing.
          onFocus={look === "row" ? (event) => event.target.select() : undefined}
          onChange={(event) => onChange(event.target.value)}
          {...described(id, error)}
        />
      </span>
    </Labelled>
  );
}

interface AmountFieldProps extends Omit<TextFieldProps, "look"> {
  /** What is after the figure: the currency, or what is available. */
  readonly unit?: string;
  /** `line` stands in a row of buttons and hides its label, `big` is the amount of a transaction. */
  readonly look?: "labelled" | "row" | "line" | "big";
  /** The least it is wide, in pixels. It grows with its text. */
  readonly minWidth?: number;
}

/** An amount as it is typed, sums included. `kanz-core` reads the text: this only holds it. */
export function AmountField(props: AmountFieldProps) {
  const { label, value, onChange, unit, look = "labelled", minWidth } = props;
  const { placeholder, autoFocus, disabled, error } = props;
  const id = useId();
  const isLabelled = look !== "line";
  const field = (
    <span className={classes("field", "amount", `look-${look}`)} style={{ minWidth }}>
      <input
        id={id}
        value={value}
        placeholder={placeholder}
        aria-label={isLabelled ? undefined : label}
        inputMode="decimal"
        // biome-ignore lint/a11y/noAutofocus: a form that was just opened starts at its first field
        autoFocus={autoFocus}
        disabled={disabled}
        autoComplete="off"
        onFocus={(event) => event.target.select()}
        onChange={(event) => onChange(event.target.value)}
        {...described(id, error)}
      />
      {unit !== undefined && <span className="field-unit">{unit}</span>}
    </span>
  );
  if (isLabelled) {
    return (
      <Labelled label={label} htmlFor={id} error={error} row={look === "row"}>
        {field}
      </Labelled>
    );
  }
  return (
    <span className="alone">
      {field}
      {error !== undefined && (
        <span id={`${id}-error`} className="field-error" role="alert">
          {error}
        </span>
      )}
    </span>
  );
}

interface DateFieldProps {
  readonly label: string;
  /** `2026-12-15`, or empty. */
  readonly value: string;
  /** The same date in the format of Settings, from `kanz-core`: "Today, 15 Dec". */
  readonly text: string;
  readonly onChange: (value: string) => void;
  readonly autoFocus?: boolean;
  readonly disabled?: boolean;
  readonly error?: string;
}

/**
 * A date. It is drawn as `text`, and typed or picked in the browser's own date field, which knows the
 * calendar, so the page works out no date.
 */
export function DateField(props: DateFieldProps) {
  const { label, value, text, onChange, autoFocus, disabled, error } = props;
  const id = useId();
  const input = useRef<HTMLInputElement>(null);
  return (
    <Labelled label={label} htmlFor={id} error={error}>
      <span className={classes("field", "date", value === "" && "unset")}>
        <input
          ref={input}
          id={id}
          type="date"
          value={value}
          // biome-ignore lint/a11y/noAutofocus: a form that was just opened starts at its first field
          autoFocus={autoFocus}
          disabled={disabled}
          onChange={(event) => event.target.value && onChange(event.target.value)}
          onClick={() => input.current?.showPicker?.()}
          {...described(id, error)}
        />
        <span className="date-text" aria-hidden="true">
          {value === "" ? "Choose a day" : text}
        </span>
        <Icon name="chevD" size={14} />
      </span>
    </Labelled>
  );
}

interface SearchFieldProps extends Pick<HTMLAttributes<HTMLInputElement>, "onKeyDown"> {
  /** What it searches, which is also the text in it while it is empty. */
  readonly label: string;
  readonly value: string;
  readonly onChange: (value: string) => void;
}

/** The search in a bar. Esc empties it before it does anything else. */
export function SearchField({ label, value, onChange, onKeyDown }: SearchFieldProps) {
  return (
    <span className="field search">
      <Icon name="search" size={17} />
      <input
        type="search"
        aria-label={label}
        placeholder={label}
        value={value}
        autoComplete="off"
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape" && value !== "") {
            event.preventDefault();
            onChange("");
          }
          onKeyDown?.(event);
        }}
      />
    </span>
  );
}

interface SegmentedProps<Id extends string> {
  readonly label: string;
  readonly options: readonly {
    readonly id: Id;
    readonly name: string;
    readonly disabled?: boolean;
  }[];
  readonly value: Id;
  readonly onChange: (id: Id) => void;
}

/** One of two or three, all of them in view. Left and Right change it. */
export function Segmented<Id extends string>(props: SegmentedProps<Id>) {
  const { label, options, value, onChange } = props;
  const name = useId();
  return (
    <span className="segmented" role="radiogroup" aria-label={label}>
      {options.map((option) => (
        <label key={option.id} className={classes(option.id === value && "on")}>
          <input
            type="radio"
            className="unseen"
            name={name}
            checked={option.id === value}
            disabled={option.disabled}
            onChange={() => onChange(option.id)}
          />
          {option.name}
        </label>
      ))}
    </span>
  );
}

interface ToggleProps {
  readonly label: string;
  readonly checked: boolean;
  readonly onChange: (checked: boolean) => void;
  readonly disabled?: boolean;
}

/** On or off, at once. */
export function Switch({ label, checked, onChange, disabled }: ToggleProps) {
  return (
    <button
      type="button"
      role="switch"
      className="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
    >
      <i />
    </button>
  );
}

/** Yes or no in a form, with its words beside it. */
export function Checkbox({ label, checked, onChange, disabled }: ToggleProps) {
  return (
    <label className="checkbox">
      <input
        type="checkbox"
        className="unseen"
        checked={checked}
        disabled={disabled}
        onChange={(event) => onChange(event.target.checked)}
      />
      <i>{checked && <Icon name="check" size={13} stroke={3} />}</i>
      {label}
    </label>
  );
}
