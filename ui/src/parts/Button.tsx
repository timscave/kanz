import type { ButtonHTMLAttributes, ReactNode } from "react";
import { classes } from "./classes";
import { Icon, type IconName } from "./Icon";
import "./Button.css";

interface ButtonProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "className"> {
  /**
   * `plain` has an outline. `main` is filled with ink, one to a screen. `dark` commits a form. `quiet`
   * is a word alone, and `red` one that deletes.
   */
  readonly look?: "plain" | "main" | "dark" | "quiet" | "red";
  readonly icon?: IconName;
  /** A figure after the words, in lighter type. */
  readonly figure?: string;
  readonly children: ReactNode;
}

export function Button({ look = "plain", icon, figure, children, ...rest }: ButtonProps) {
  return (
    <button type="button" {...rest} className={classes("button", look)}>
      {icon && (
        <Icon name={icon} size={look === "main" ? 15 : 14} stroke={look === "main" ? 2.6 : 2.4} />
      )}
      {children}
      {figure !== undefined && <span className="button-figure">{figure}</span>}
    </button>
  );
}

interface IconButtonProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "className"> {
  readonly icon: IconName;
  readonly size?: number;
  readonly stroke?: number;
  readonly turned?: boolean;
  /** Its name for a screen reader. */
  readonly label: string;
}

export function IconButton({ icon, size, stroke, turned, label, ...rest }: IconButtonProps) {
  return (
    <button type="button" aria-label={label} {...rest} className="icon-button">
      <Icon name={icon} size={size} stroke={stroke} turned={turned} />
    </button>
  );
}

/** A small underlined word at the end of a line, such as Undo. */
export function WordButton(props: Omit<ButtonHTMLAttributes<HTMLButtonElement>, "className">) {
  return <button type="button" {...props} className="word-button" />;
}
