import { createContext, useContext, useEffect, useRef } from "react";

/** Every key of the app. A screen answers to the ones it needs with `useKeys`. */
export const KEYS = [
  { id: "search", keys: "Ctrl K", does: "Search" },
  { id: "addTransaction", keys: "N", does: "Add transaction" },
  { id: "undo", keys: "Ctrl Z", does: "Undo" },
  { id: "redo", keys: "Ctrl Shift Z", does: "Redo" },
  { id: "goHome", keys: "G H", does: "Go to Home" },
  { id: "goBudget", keys: "G B", does: "Go to Budget" },
  { id: "goSpending", keys: "G S", does: "Go to Spending" },
  { id: "goGoals", keys: "G G", does: "Go to Goals" },
  { id: "goReports", keys: "G R", does: "Go to Reports" },
  { id: "goHistory", keys: "G Y", does: "Go to History" },
  { id: "goConflicts", keys: "G C", does: "Go to Conflicts" },
  { id: "up", keys: "Up", does: "Move up in a list" },
  { id: "down", keys: "Down", does: "Move down in a list" },
  { id: "open", keys: "Enter", does: "Open what is chosen, or commit a form" },
  { id: "close", keys: "Esc", does: "Close what is open" },
  { id: "assign", keys: "A", does: "Assign to the selected category" },
  { id: "move", keys: "M", does: "Move money to or from the selected category" },
  { id: "previousMonth", keys: "Left", does: "Previous month on Budget" },
  { id: "nextMonth", keys: "Right", does: "Next month on Budget" },
] as const;

export type KeyId = (typeof KEYS)[number]["id"];
/** An answer that had nothing to do says so with `false`, and the browser does what it would. */
export type KeyAnswers = { readonly [Id in KeyId]?: () => unknown };

const NAMES: Readonly<Record<string, string>> = {
  ArrowUp: "Up",
  ArrowDown: "Down",
  ArrowLeft: "Left",
  ArrowRight: "Right",
  Escape: "Esc",
};
const MOVES = ["Up", "Down", "Left", "Right"];
const BY_KEYS = new Map<string, KeyId>(KEYS.map(({ id, keys }) => [keys, id]));
/** The keys that start one of two keys, and how long the second is waited for. */
const STARTS = new Set(
  KEYS.filter(({ keys }) => /^\w \w$/.test(keys)).map(({ keys }) => keys.charAt(0)),
);
const WAIT = 1500;

/** What was pressed, as the table writes it. Nothing for a mix that no key of the app uses. */
function written(event: KeyboardEvent): string | undefined {
  if (event.altKey || event.metaKey) return undefined;
  const key = NAMES[event.key] ?? (event.key.length === 1 ? event.key.toUpperCase() : event.key);
  if (event.ctrlKey) return `Ctrl ${event.shiftKey ? "Shift " : ""}${key}`;
  return event.shiftKey ? undefined : key;
}

const isField = (target: EventTarget | null): boolean =>
  target instanceof HTMLElement &&
  (target.isContentEditable || target.matches("input:not([type=checkbox]), textarea, select"));

/** Enter on one of these already does what it is for. */
const isPressed = (target: EventTarget | null): boolean =>
  target instanceof HTMLElement && target.closest("button, a[href], summary") !== null;

/**
 * What lies over what: the screen, a drawer, then a popover. What is in a dialog, such as a modal, is over
 * all that is outside of it, and starts again there.
 */
const OVER = { drawer: 1, popover: 2 } as const;
const DIALOG = 3;

/** How far over the screen something lies. `Drawer`, `Dialog` and `Popover` give it to what is in them. */
export const LevelContext = createContext(0);

/** The level of a drawer, a popover or a dialog that is drawn here. */
export function useLevel(kind: keyof typeof OVER | "dialog"): number {
  const around = useContext(LevelContext);
  const dialogs = around - (around % DIALOG);
  return dialogs + (kind === "dialog" ? DIALOG : OVER[kind]);
}

type Answers = { readonly level: number; readonly latest: { readonly current: KeyAnswers } };
/** The one that is asked first is at the end. */
const answering: Answers[] = [];
let started: { readonly key: string; readonly at: number } | undefined;

/**
 * What lies over the rest answers first, and of two at one level the newest: a popover, a modal, a drawer,
 * the screen, the frame. While a dialog is open, only what is in it answers.
 */
function answer(id: KeyId): (() => unknown) | undefined {
  const least = document.querySelectorAll("dialog[open]").length * DIALOG;
  return answering.findLast(({ level, latest }) => level >= least && latest.current[id])?.latest
    .current[id];
}

function onKeyDown(event: KeyboardEvent) {
  // What has the focus was asked first.
  if (event.defaultPrevented || event.isComposing) return;
  const key = written(event);
  if (key === undefined || ["Control", "Shift"].includes(event.key)) return;
  if (event.repeat && !MOVES.includes(key)) return;

  if (isField(event.target) && !event.ctrlKey && key !== "Esc" && key !== "Enter") return;
  if (key === "Enter" && isPressed(event.target)) return;

  const first = started && event.timeStamp - started.at < WAIT ? started.key : undefined;
  started = undefined;
  const id = (first && BY_KEYS.get(`${first} ${key}`)) || BY_KEYS.get(key);
  if (id === undefined) {
    if (STARTS.has(key)) started = { key, at: event.timeStamp };
    return;
  }
  const run = answer(id);
  if (run && run() !== false) event.preventDefault();
}

/**
 * Answers to keys while the component is on the screen, at the level of what it is in. A part that opens
 * gives its own `level`.
 */
export function useKeys(answers: KeyAnswers, level?: number) {
  const around = useContext(LevelContext);
  const at = level ?? around;
  const latest = useRef(answers);
  useEffect(() => {
    latest.current = answers;
  });
  useEffect(() => {
    const own: Answers = { level: at, latest };
    if (answering.length === 0) window.addEventListener("keydown", onKeyDown);
    answering.push(own);
    answering.sort((one, other) => one.level - other.level);
    return () => {
      answering.splice(answering.indexOf(own), 1);
      if (answering.length === 0) window.removeEventListener("keydown", onKeyDown);
    };
  }, [at]);
}
