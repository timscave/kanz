import type { ReactNode } from "react";
import { createPortal } from "react-dom";
import { Dialog } from "./Dialog";
import { PanelBody, PanelFoot, PanelInside, type PanelProps } from "./Panel";
import "./Modal.css";

interface ModalProps extends PanelProps {
  /** In pixels: 380 for one field or a question, 520 for a form, 660 for one with fields beside others. */
  readonly width?: 380 | 520 | 660;
  /** Its buttons: Cancel, then the one that commits. There is no cross. */
  readonly foot: ReactNode;
}

/**
 * In the middle, over a page that cannot be used meanwhile. For something new, or something that has to be
 * finished or left. Esc closes it, and a click beside it does not, as what was typed would be gone. It can be
 * drawn from anywhere, also from the `over` of the frame.
 */
export function Modal(props: ModalProps) {
  const { title, label = title, width = 520, onClose, onSubmit, foot, children } = props;
  // At the end of the page: a form in a form is not one.
  return createPortal(
    <Dialog label={label} className="modal" width={width} stays onClose={onClose}>
      <PanelInside className="modal-inside" onSubmit={onSubmit}>
        <h2 className="panel-title">{title}</h2>
        <PanelBody>{children}</PanelBody>
        <PanelFoot>{foot}</PanelFoot>
      </PanelInside>
    </Dialog>,
    document.body,
  );
}
