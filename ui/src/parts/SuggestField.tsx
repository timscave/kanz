import { type KeyboardEvent, useId, useMemo, useRef, useState } from "react";
import { described, Labelled } from "./Fields";
import { matching, plain } from "./match";
import { DRAWN, type Option, OptionLine, Options } from "./Options";

interface SuggestFieldProps {
  readonly label: string;
  readonly value: string;
  readonly onChange: (value: string) => void;
  /** What was typed there before, in the order to offer it. */
  readonly options: readonly Option[];
  readonly placeholder?: string;
  readonly disabled?: boolean;
  /** What is wrong with it, in a sentence. */
  readonly error?: string;
}

const NOTHING = -1;

/**
 * Any text, with what was typed before under it. What is typed is what it holds: a line is only
 * taken with the pointer, or with Enter or Tab once the arrows are on it. Esc closes the list.
 */
export function SuggestField(props: SuggestFieldProps) {
  const { label, value, onChange, options, placeholder, disabled, error } = props;
  const id = useId();
  const field = useRef<HTMLSpanElement>(null);
  const [open, setOpen] = useState(false);
  const [lit, setLit] = useState(NOTHING);

  const names = useMemo(() => options.map(({ name }) => plain(name)), [options]);
  const found = useMemo(() => {
    if (!open) return [];
    const wanted = plain(value.trim());
    // What is there already is no suggestion.
    return matching(names, value)
      .filter((index) => names[index] !== wanted)
      .slice(0, DRAWN);
  }, [open, names, value]);
  const isOpen = found.length > 0;

  const show = () => {
    setOpen(true);
    setLit(NOTHING);
  };
  const hide = () => setOpen(false);
  const take = (line: number) => {
    const option = options[found[line] ?? NOTHING];
    if (option) onChange(option.name);
    hide();
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const count = found.length;
      if (!open) show();
      else if (event.key === "ArrowDown") setLit(lit + 1 < count ? lit + 1 : 0);
      else setLit(lit > 0 ? lit - 1 : count - 1);
    } else if (event.key === "Escape" && isOpen) {
      event.preventDefault();
      hide();
    } else if (isOpen && lit !== NOTHING && (event.key === "Enter" || event.key === "Tab")) {
      if (event.key === "Enter") event.preventDefault();
      take(lit);
    }
  };

  return (
    <Labelled label={label} htmlFor={id} error={error}>
      <span ref={field} className="field">
        <input
          id={id}
          role="combobox"
          aria-expanded={isOpen}
          aria-controls={isOpen ? `${id}-list` : undefined}
          aria-activedescendant={isOpen && lit !== NOTHING ? `${id}-${lit}` : undefined}
          aria-autocomplete="list"
          value={value}
          placeholder={placeholder}
          disabled={disabled}
          autoComplete="off"
          onClick={show}
          onBlur={hide}
          onKeyDown={onKeyDown}
          onChange={(event) => {
            show();
            onChange(event.target.value);
          }}
          {...described(id, error)}
        />
        {isOpen && (
          <Options id={`${id}-list`} label={label} field={field} lit={lit}>
            {found.map((index, line) => {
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
          </Options>
        )}
      </span>
    </Labelled>
  );
}
