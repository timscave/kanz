import type { ReactNode } from "react";

/** The figure of the report, always in the same place, with what it is under it. */
export function Figure({
  figure,
  children,
}: {
  readonly figure: string;
  readonly children: ReactNode;
}) {
  return (
    <div className="figure" aria-live="polite">
      <b>{figure}</b>
      <p>{children}</p>
    </div>
  );
}
