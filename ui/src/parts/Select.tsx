import {
  type CSSProperties,
  type KeyboardEvent,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { classes } from "./classes";
import { Labelled } from "./Fields";
import { Icon } from "./Icon";
import { matching, plain } from "./match";
import { Square } from "./Square";
import "./Select.css";

export interface SelectOption {
  readonly id: string | number;
  readonly name: string;
  /** A few words on the right: "usually Eating out", or what is available. */
  readonly words?: string;
  /** The colour of its group. */
  readonly colour?: string;
}

interface SelectProps {
  readonly label: string;
  readonly options: readonly SelectOption[];
  /** The `id` of the chosen one, or `null` for none yet. */
  readonly value: SelectOption["id"] | null;
  readonly onChange: (id: SelectOption["id"]) => void;
  /** Shown while nothing is chosen. */
  readonly placeholder?: string;
  /** For a list that takes new names: the line that offers what was typed, and what adds it. */
  readonly onNew?: (name: string) => void;
  readonly newWords?: (typed: string) => string;
  /** The new name, until it is one of the options. */
  readonly newName?: string;
  /** For a choice that can be taken away: called when the field is left empty. */
  readonly onClear?: () => void;
  /**
   * `bar` is as wide as its text and stands in a bar, `line` in a row of buttons. `row` has its label
   * before it, in a list of settings.
   */
  readonly look?: "labelled" | "row" | "bar" | "line";
  /** The least it is wide, in pixels, for one that is as wide as its text. */
  readonly minWidth?: number;
  readonly autoFocus?: boolean;
  readonly disabled?: boolean;
  readonly error?: string;
}

/** Drawn at most: past it, typing is the way to the others. */
const DRAWN = 100;
const HEIGHT = 290;
const MARGIN = 1.25;

/** Below the field, or above it when there is more room there, whatever it is inside of. */
function placeUnder(field: DOMRect): CSSProperties {
  const below = window.innerHeight - field.bottom;
  const above = below < HEIGHT && field.top > below;
  const side = above
    ? { bottom: window.innerHeight - field.top + MARGIN }
    : { top: field.bottom + MARGIN };
  const room = (above ? field.top : below) - 12;
  const left = Math.max(8, Math.min(field.left, window.innerWidth - 338));
  return { ...side, left, minWidth: field.width, maxHeight: Math.min(HEIGHT, room) };
}

/**
 * One of a list, found by typing. Down or a click opens the list, Enter and Tab take the line that
 * is lit, Esc closes it and changes nothing.
 */
export function Select(props: SelectProps) {
  const { label, options, value, onChange, placeholder = "Choose one", onNew, newName } = props;
  const { onClear } = props;
  const { newWords = (typed) => `Add “${typed}”`, look = "labelled" } = props;
  const { minWidth, autoFocus, disabled, error } = props;
  const id = useId();
  const isLabelled = look === "labelled" || look === "row";
  const field = useRef<HTMLSpanElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  /** What was typed since the list opened. Nothing typed is not the same as an empty text. */
  const [typed, setTyped] = useState<string>();
  const [lit, setLit] = useState(0);
  const [place, setPlace] = useState<CSSProperties>();

  const names = useMemo(() => options.map(({ name }) => plain(name)), [options]);
  const found = useMemo(() => (open ? matching(names, typed ?? "") : []), [open, names, typed]);
  const drawn = found.slice(0, DRAWN);
  const wanted = typed?.trim() ?? "";
  const isNew = onNew !== undefined && wanted !== "" && !names.includes(plain(wanted));
  const count = drawn.length + (isNew ? 1 : 0);
  const chosen = options.find((option) => option.id === value);

  useLayoutEffect(() => {
    if (!open) return;
    const follow = () => {
      if (field.current) setPlace(placeUnder(field.current.getBoundingClientRect()));
    };
    follow();
    window.addEventListener("resize", follow);
    window.addEventListener("scroll", follow, true);
    return () => {
      window.removeEventListener("resize", follow);
      window.removeEventListener("scroll", follow, true);
    };
  }, [open]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: `lit` and `place` decide what is in view
  useLayoutEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView?.({ block: "nearest" });
  }, [lit, place]);

  const show = () => {
    if (open || disabled) return;
    setOpen(true);
    setLit(
      Math.min(
        DRAWN - 1,
        Math.max(
          0,
          options.findIndex((option) => option.id === value),
        ),
      ),
    );
  };
  const hide = () => {
    setOpen(false);
    setTyped(undefined);
  };
  const take = (line: number) => {
    const option = options[drawn[line] ?? -1];
    if (option) onChange(option.id);
    else if (isNew) onNew(wanted);
    hide();
  };

  /** A new name that was typed whole is not lost when the field is left with the pointer. */
  const leave = () => {
    if (typed !== undefined && wanted === "") onClear?.();
    else if (typed !== undefined && onNew) {
      const same = options[names.indexOf(plain(wanted))];
      if (same) onChange(same.id);
      else onNew(wanted);
    }
    hide();
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (!open) show();
      else if (count > 0) setLit((lit + (event.key === "ArrowDown" ? 1 : count - 1)) % count);
    } else if (event.key === "Enter" && open) {
      event.preventDefault();
      if (count > 0) take(lit);
    } else if (event.key === "Tab" && open && wanted !== "" && count > 0) {
      take(lit);
    } else if (event.key === "Escape" && open) {
      event.preventDefault();
      hide();
    }
  };

  const colour = typed === undefined ? chosen?.colour : undefined;
  const input = (
    <span
      ref={field}
      className={classes(
        "field",
        "select",
        `look-${look}`,
        colour && "coloured",
        minWidth !== undefined && "fits",
      )}
      style={{ minWidth }}
    >
      {colour && <Square colour={colour} />}
      <input
        id={id}
        role="combobox"
        aria-label={isLabelled ? undefined : label}
        aria-expanded={open}
        aria-controls={open ? `${id}-list` : undefined}
        aria-activedescendant={open && count > 0 ? `${id}-${lit}` : undefined}
        aria-autocomplete="list"
        aria-invalid={error !== undefined || undefined}
        aria-describedby={error !== undefined ? `${id}-error` : undefined}
        value={typed ?? chosen?.name ?? newName ?? ""}
        placeholder={placeholder}
        // biome-ignore lint/a11y/noAutofocus: a form that was just opened starts at its first field
        autoFocus={autoFocus}
        disabled={disabled}
        autoComplete="off"
        spellCheck={false}
        onFocus={(event) => event.target.select()}
        onClick={show}
        onBlur={leave}
        onKeyDown={onKeyDown}
        onChange={(event) => {
          setOpen(true);
          setTyped(event.target.value);
          setLit(0);
        }}
      />
      {look === "line" && chosen?.words !== undefined && typed === undefined ? (
        <span className="field-unit">{chosen.words}</span>
      ) : (
        !onNew && <Icon name="chevD" size={14} />
      )}
      {open && (
        <div
          ref={list}
          id={`${id}-list`}
          role="listbox"
          aria-label={label}
          className="options"
          style={place}
          // The focus stays in the field, so that a click on a line is not a way out of it.
          onPointerDown={(event) => event.preventDefault()}
          onMouseDown={(event) => event.preventDefault()}
        >
          {drawn.map((index, line) => {
            const option = options[index];
            return (
              option && (
                <OptionLine
                  key={option.id}
                  id={`${id}-${line}`}
                  option={option}
                  lit={line === lit}
                  onTake={() => take(line)}
                />
              )
            );
          })}
          {isNew && (
            <OptionLine
              id={`${id}-${drawn.length}`}
              option={{ id: "new", name: newWords(wanted) }}
              lit={lit === drawn.length}
              fresh
              onTake={() => take(drawn.length)}
            />
          )}
          {count === 0 && (
            <p className="options-none">
              {options.length === 0 ? "There is nothing to choose yet." : "Nothing has this name."}
            </p>
          )}
          {found.length > DRAWN && <p className="options-none">Type to find the others.</p>}
        </div>
      )}
    </span>
  );

  if (!isLabelled) return input;
  return (
    <Labelled label={label} htmlFor={id} error={error} row={look === "row"}>
      {input}
    </Labelled>
  );
}

interface OptionLineProps {
  readonly id: string;
  readonly option: SelectOption;
  readonly lit: boolean;
  /** The line that adds a new name. */
  readonly fresh?: boolean;
  readonly onTake: () => void;
}

function OptionLine({ id, option, lit, fresh, onTake }: OptionLineProps) {
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: the keys are the field's, which keeps the focus
    // biome-ignore lint/a11y/useFocusableInteractive: as above
    <div
      id={id}
      role="option"
      aria-selected={lit}
      className={classes("option", fresh && "fresh")}
      onClick={onTake}
    >
      {option.colour && <Square colour={option.colour} />}
      {option.name}
      {option.words !== undefined && <span>{option.words}</span>}
    </div>
  );
}
