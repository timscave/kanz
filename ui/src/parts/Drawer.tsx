import { type ReactNode, useRef } from "react";
import { LevelContext, useKeys, useLevel } from "../frame/keys";
import { IconButton } from "./Button";
import { Chip } from "./Chip";
import { useFocusInside } from "./focus";
import { PanelBody, PanelFoot, PanelInside, type PanelProps } from "./Panel";
import "./Drawer.css";

interface DrawerProps extends PanelProps {
  /** Its group, or a few words. */
  readonly words?: string;
  readonly figure?: string;
  /** The ground of the figure: `bad` is overspent, `need` more needed. */
  readonly tone?: "bad" | "need";
  /** It opens while a person goes on in the list, so it leaves the focus there. */
  readonly beside?: boolean;
  /** Buttons that stay in view while the rest scrolls. A form has Cancel there and what commits it. */
  readonly foot?: ReactNode;
}

/**
 * One thing of a list, on the right of the page. It goes in the `drawer` of a `Page`, with the `key` of what
 * is open, so that opening another starts again. The list stays in use. With `onSubmit` it is a form: then
 * it has no cross, and Cancel in its foot is the way out.
 */
export function Drawer(props: DrawerProps) {
  const { title, words, figure, tone, label = title, beside, foot, children } = props;
  const { onClose, onSubmit } = props;
  const drawer = useRef<HTMLElement>(null);
  const level = useLevel("drawer");
  useKeys({ close: onClose }, level);
  useFocusInside(drawer, beside);

  return (
    <LevelContext value={level}>
      <section ref={drawer} className="drawer" tabIndex={-1} aria-label={label}>
        <PanelInside className="drawer-inside" onSubmit={onSubmit}>
          <div className="drawer-head">
            <h2 className="panel-title">{title}</h2>
            {(words !== undefined || figure !== undefined) && (
              <p className="drawer-about">
                {words}
                {figure !== undefined && <b>{tone ? <Chip tone={tone}>{figure}</Chip> : figure}</b>}
              </p>
            )}
          </div>
          <PanelBody>{children}</PanelBody>
          {foot && <PanelFoot>{foot}</PanelFoot>}
          {/* At the end, so that Tab comes to what the drawer is for first. */}
          {!onSubmit && <IconButton icon="plus" turned size={16} label="Close" onClick={onClose} />}
        </PanelInside>
      </section>
    </LevelContext>
  );
}
