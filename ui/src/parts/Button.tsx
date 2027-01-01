import { type ButtonHTMLAttributes, type ReactNode, useId } from "react";
import { Link } from "react-router";
import { classes } from "./classes";
import { Icon, type IconName } from "./Icon";
import "./Button.css";

/**
 * How much a button weighs. `main` is filled with ink, one to a surface: it commits a form. `plain` has a
 * grey ground. `minor` has an outline, for what leads elsewhere or matters less, and `danger` deletes.
 * These two have an icon.
 */
type Look =
  | { readonly look?: "plain" | "main"; readonly icon?: IconName }
  | { readonly look: "minor" | "danger"; readonly icon: IconName };

type ButtonProps = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "className"> &
  Look & {
    /** A figure after the words, in lighter type. */
    readonly figure?: string;
    /** Why it cannot be used, in a few words. They are beside it while it is `disabled`. */
    readonly why?: string;
    readonly children: ReactNode;
  };

export function Button({ look = "plain", icon, figure, why, children, ...rest }: ButtonProps) {
  const id = useId();
  const told = rest.disabled ? why : undefined;
  return (
    <>
      <button
        type="button"
        aria-describedby={told && id}
        {...rest}
        className={classes("button", look)}
      >
        {icon && <Icon name={icon} size={15} stroke={look === "main" ? 2.6 : 2} />}
        {children}
        {figure !== undefined && (
          <>
            {" "}
            <span className="button-figure">{figure}</span>
          </>
        )}
      </button>
      {told && (
        <span id={id} className="button-why">
          {told}
        </span>
      )}
    </>
  );
}

interface LinkButtonProps {
  readonly icon: IconName;
  /** The address it opens. */
  readonly to: string;
  readonly children: ReactNode;
}

/** A `minor` button that is a link, as it leads to another screen. */
export function LinkButton({ icon, to, children }: LinkButtonProps) {
  return (
    <Link className="button minor" to={to}>
      <Icon name={icon} size={15} />
      {children}
    </Link>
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
