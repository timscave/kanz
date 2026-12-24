import type { CSSProperties } from "react";
import tokens from "../../../docs/design/tokens.json";

/** An amount as every result carries it. The parts draw `text`; `milli` only gives lengths. */
export interface Amount {
  readonly milli: number;
  readonly text: string;
}

/** The hues a group can have, as its `colour` field holds them. */
export const HUES: readonly string[] = tokens.groupHues;

/** A group's colour, for what is drawn inside: `var(--h)` in the CSS. */
export const hue = (colour: string | undefined): CSSProperties =>
  colour ? ({ "--h": colour } as CSSProperties) : {};
