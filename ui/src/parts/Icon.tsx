import { classes } from "./classes";
import "./Icon.css";

const FILES = import.meta.glob<string>("../../../docs/design/icons/*.svg", {
  query: "?raw",
  import: "default",
  eager: true,
});

export const ICONS = [
  "activity",
  "arrow",
  "bank",
  "budget",
  "cash",
  "chart",
  "check",
  "chevD",
  "chevL",
  "chevR",
  "down",
  "download",
  "grip",
  "home",
  "piggy",
  "plus",
  "receipt",
  "redo",
  "restart",
  "search",
  "settings",
  "split",
  "swap",
  "target",
  "trash",
  "undo",
  "update",
  "user",
  "wait",
  "warning",
] as const;
export type IconName = (typeof ICONS)[number];

const DRAWINGS = new Map(
  Object.entries(FILES).map(([path, file]) => [
    path.replace(/^.*\/|\.svg$/g, ""),
    file.slice(file.indexOf(">") + 1, file.lastIndexOf("</svg>")),
  ]),
);

interface IconProps {
  readonly name: IconName;
  readonly size?: number;
  readonly stroke?: number;
  /** The plus turned by 45 degrees is the cross that closes. */
  readonly turned?: boolean;
}

/** An icon is always beside a word or in a button that has a name, so it is hidden from a reader. */
export function Icon({ name, size = 18, stroke = 2, turned = false }: IconProps) {
  return (
    <svg
      className={classes("icon", turned && "turned")}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={stroke}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      // biome-ignore lint/security/noDangerouslySetInnerHtml: the drawings are files of this repository
      dangerouslySetInnerHTML={{ __html: DRAWINGS.get(name) ?? "" }}
    />
  );
}
