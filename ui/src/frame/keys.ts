import { useEffect, useRef } from "react";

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
  { id: "open", keys: "Enter", does: "Open in the band, or commit a form" },
  { id: "close", keys: "Esc", does: "Close the band" },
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

type Answers = { readonly current: KeyAnswers };
const answering: Answers[] = [];
let started: { readonly key: string; readonly at: number } | undefined;

/** The one asked last answers, so an open band comes before the screen, and a screen before the frame. */
function answer(id: KeyId): (() => unknown) | undefined {
  for (let at = answering.length - 1; at >= 0; at -= 1) {
    const found = answering[at]?.current[id];
    if (found) return found;
  }
  return undefined;
}

function onKeyDown(event: KeyboardEvent) {
  // What has the focus was asked first, and an open dialog is over all of this.
  if (event.defaultPrevented || event.isComposing) return;
  if (document.querySelector("dialog[open]")) return;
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

/** Answers to keys while the component is on the screen. The newest answer to a key is the one used. */
export function useKeys(answers: KeyAnswers) {
  const latest = useRef(answers);
  useEffect(() => {
    latest.current = answers;
  });
  useEffect(() => {
    if (answering.length === 0) window.addEventListener("keydown", onKeyDown);
    answering.push(latest);
    return () => {
      answering.splice(answering.indexOf(latest), 1);
      if (answering.length === 0) window.removeEventListener("keydown", onKeyDown);
    };
  }, []);
}
