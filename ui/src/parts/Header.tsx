import { Button, IconButton } from "./Button";
import { classes } from "./classes";
import "./Chip.css";
import "./Header.css";

/** A figure of the line under the title: "25 289.00 assigned". */
export interface HeaderFigure {
  readonly value?: string;
  readonly words: string;
  /** `ready` is Ready to assign in blue, `bad` is overspent, `need` is more needed. */
  readonly tone?: "ready" | "bad" | "need";
}

/** Undo or Redo: `what` is the change it is about, and there is none when it cannot be used. */
export interface HeaderStep {
  readonly what?: string;
  readonly onClick: () => void;
}

interface HeaderProps {
  readonly title: string;
  readonly onPrevious?: () => void;
  readonly onNext?: () => void;
  readonly figures?: readonly HeaderFigure[];
  readonly undo: HeaderStep;
  readonly redo: HeaderStep;
  readonly onAddTransaction: () => void;
}

export function Header(props: HeaderProps) {
  const { title, onPrevious, onNext, figures = [], undo, redo, onAddTransaction } = props;
  const months = onPrevious !== undefined || onNext !== undefined;
  return (
    <header className={classes("header", months && "months")}>
      <div className="header-top">
        <div className="header-title">
          {months && (
            <IconButton
              icon="chevL"
              size={18}
              stroke={2.2}
              label="Previous month"
              disabled={!onPrevious}
              onClick={onPrevious}
            />
          )}
          {/* It takes the focus when what had it is gone. */}
          <h1 tabIndex={-1}>{title}</h1>
          {months && (
            <IconButton
              icon="chevR"
              size={18}
              stroke={2.2}
              label="Next month"
              disabled={!onNext}
              onClick={onNext}
            />
          )}
        </div>
        <div className="header-tools">
          <Step name="Undo" icon="undo" step={undo} />
          <Step name="Redo" icon="redo" step={redo} />
          <Button look="main" icon="plus" onClick={onAddTransaction}>
            <span className="add-words">Add transaction</span>
          </Button>
        </div>
      </div>
      {figures.length > 0 && (
        <div className="header-figures">
          {figures.map(({ value, words, tone }) => (
            <span
              key={words}
              className={classes(tone, tone !== undefined && tone !== "ready" && "chip")}
            >
              {value !== undefined && <b>{value}</b>}
              {value !== undefined && " "}
              {words}
            </span>
          ))}
        </div>
      )}
    </header>
  );
}

function Step({ name, icon, step }: { name: string; icon: "undo" | "redo"; step: HeaderStep }) {
  return (
    <IconButton
      icon={icon}
      size={17}
      stroke={1.8}
      label={name}
      title={step.what ? `${name}: ${step.what}` : undefined}
      disabled={step.what === undefined}
      onClick={step.onClick}
    />
  );
}
