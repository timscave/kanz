import { classes } from "./classes";
import { Words } from "./Words";
import "./Says.css";

interface SaysProps {
  /** For the `aria-describedby` of the field it is about. */
  readonly id?: string;
  /** What it would do. */
  readonly text?: string;
  /** Why it would be refused. */
  readonly problem?: { readonly message: string; readonly next?: string | null };
}

/** The line of a form that tells what it would do before it is sent. It is read out as it changes. */
export function Says({ id, text, problem }: SaysProps) {
  return (
    <p id={id} role="status" className={classes("says", problem && "wrong")}>
      {problem ? (
        <Words text={[problem.message, problem.next].filter(Boolean).join(" ")} />
      ) : (
        withFigure(text ?? "")
      )}
    </p>
  );
}

/** The figure a sentence starts with stands out. */
function withFigure(text: string) {
  const end = text.indexOf(" ");
  if (!/^\d/.test(text) || end < 0) return text;
  return (
    <>
      <b>{text.slice(0, end)}</b>
      {text.slice(end)}
    </>
  );
}
