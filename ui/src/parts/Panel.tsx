import type { ReactNode } from "react";
import "./Panel.css";

/** What a drawer, a modal and a popover have in common. */
export interface PanelProps {
  readonly title: string;
  /** Its name for a screen reader, when the title does not say enough. */
  readonly label?: string;
  /** Called by Esc. */
  readonly onClose: () => void;
  /**
   * Makes a form of it: Enter in a field and a button with `type="submit"`, also one in the foot, call it.
   */
  readonly onSubmit?: () => void;
  readonly children: ReactNode;
}

interface InsideProps {
  readonly className: string;
  readonly onSubmit?: () => void;
  readonly children: ReactNode;
}

/** All that is in a panel, as a form when it commits something. */
export function PanelInside({ className, onSubmit, children }: InsideProps) {
  if (!onSubmit) return <div className={className}>{children}</div>;
  return (
    <form
      className={className}
      noValidate
      onSubmit={(event) => {
        event.preventDefault();
        // A popover is in what opened it for React, and that can be a form too.
        event.stopPropagation();
        onSubmit();
      }}
    >
      {children}
    </form>
  );
}

/** The part that scrolls. */
export function PanelBody({ children }: { readonly children: ReactNode }) {
  return <div className="panel-body">{children}</div>;
}

/** The buttons at the end, on the right. The one that commits is the last. */
export function PanelFoot({ children }: { readonly children: ReactNode }) {
  return <div className="panel-foot">{children}</div>;
}
