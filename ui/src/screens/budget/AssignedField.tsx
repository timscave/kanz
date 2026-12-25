import { type KeyboardEvent, useId, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { classes } from "../../parts/classes";
import {
  type CategoryView,
  type Seen,
  useAmount,
  useSeen,
  useUnsaved,
  useWrite,
} from "../../store";

const FIELD = "[data-assigned]";
const fieldsBeside = (field: Element) => [
  ...(field.closest(".budget-columns")?.querySelectorAll<HTMLInputElement>(FIELD) ?? []),
];

/** Where a key goes from a field: to the next one, or to the one before. */
function wayOf({ key, shiftKey, ctrlKey, altKey, metaKey }: KeyboardEvent): 1 | -1 | undefined {
  if (ctrlKey || altKey || metaKey) return undefined;
  if (key === "Enter" || key === "Tab") return shiftKey ? -1 : 1;
  if (key === "ArrowDown") return 1;
  return key === "ArrowUp" ? -1 : undefined;
}

interface AssignedFieldProps {
  readonly category: CategoryView;
  readonly month: string;
}

/**
 * What is assigned to a category, typed in place. Enter, Tab and Down save it and go to the next
 * amount, Shift and Up to the one before. Esc puts back what it was, and then goes to the category,
 * where the keys of a list are.
 */
export function AssignedField({ category, month }: AssignedFieldProps) {
  const { id, name, assigned } = category;
  const [typed, setTyped] = useState<string>();
  const [wrong, setWrong] = useState(false);
  const opened = useRef<Seen>(undefined);
  const errorId = useId();
  const seen = useSeen();
  const run = useWrite();
  useUnsaved(typed !== undefined);
  // An amount that was emptied is nothing.
  const text = typed?.trim() || "0";
  const { amount, problem } = useAmount(text);

  const leave = () => {
    setTyped(undefined);
    setWrong(false);
  };
  /** Whether the field can be left: not with a text that is no amount. */
  const save = (): boolean => {
    if (typed === undefined) return true;
    if (!amount) {
      setWrong(true);
      return false;
    }
    leave();
    if (amount.milli !== assigned.milli) {
      run("assign", { category: id, amount: text, month }, { basedOn: opened.current });
    }
    return true;
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      if (typed !== undefined) return leave();
      event.currentTarget.closest("li")?.querySelector<HTMLElement>("[data-row]")?.focus();
      return;
    }
    const way = wayOf(event);
    if (way === undefined) return;
    const before = fieldsBeside(event.currentTarget);
    const at = before.indexOf(event.currentTarget);
    const after = way > 0 ? before.slice(at + 1) : before.slice(0, at).reverse();
    // The next is found by its category: a write can move the groups to other columns.
    const wanted = after.map((field) => field.dataset.assigned);
    const list = event.currentTarget.closest(".budget-columns");
    if (event.key === "Tab" && after.length === 0) return;
    event.preventDefault();
    let saved = false;
    flushSync(() => {
      saved = save();
    });
    if (!saved) return;
    for (const one of wanted) {
      const next = list?.querySelector<HTMLInputElement>(`[data-assigned="${one}"]`);
      if (!next) continue;
      next.focus();
      next.select();
      return;
    }
  };

  return (
    <span className="assigned">
      <input
        data-assigned={id}
        className={classes(assigned.milli === 0 && typed === undefined && "zero")}
        aria-label={`Assigned to ${name}`}
        aria-invalid={wrong || undefined}
        aria-describedby={wrong ? errorId : undefined}
        inputMode="decimal"
        autoComplete="off"
        value={typed ?? assigned.text}
        onFocus={(event) => event.target.select()}
        onChange={(event) => {
          if (typed === undefined) opened.current = seen();
          setTyped(event.target.value);
          setWrong(false);
        }}
        onKeyDown={onKeyDown}
        onBlur={() => save() || leave()}
      />
      {wrong && problem && (
        <span id={errorId} className="assigned-error" role="alert">
          {problem.message}
        </span>
      )}
    </span>
  );
}
