import type { ReactNode } from "react";
import { classes } from "./classes";
import "./Chip.css";

interface ChipProps {
  /** `bad` is overspent, `need` is more needed. */
  readonly tone: "bad" | "need";
  readonly children: ReactNode;
}

/** The tinted ground of what is wrong: an overspent figure, or "643.00 more needed". */
export function Chip({ tone, children }: ChipProps) {
  return <span className={classes("chip", tone)}>{children}</span>;
}
