import type { ReactNode } from "react";
import { Header, type HeaderFigure } from "../parts/Header";
import { useFrame } from "./FrameData";

interface PageProps {
  /** The `Band` that is open, under the part that scrolls. */
  readonly band?: ReactNode;
  readonly children: ReactNode;
}

/**
 * The page area of a screen: what scrolls, and the band under it. A band of the frame comes first,
 * and the screen's own waits behind it with what was typed in it.
 */
export function Page({ band, children }: PageProps) {
  const { band: ofFrame } = useFrame();
  return (
    <>
      <div className={band || ofFrame ? "page with-band" : "page"}>{children}</div>
      {band && (
        <div className="band-place" hidden={Boolean(ofFrame)}>
          {band}
        </div>
      )}
      {ofFrame}
    </>
  );
}

interface PageHeaderProps {
  readonly title: string;
  readonly figures?: readonly HeaderFigure[];
  readonly onPrevious?: () => void;
  readonly onNext?: () => void;
}

/** The header of a screen, with Undo, Redo and Add transaction from the frame. */
export function PageHeader(props: PageHeaderProps) {
  const { undo, redo, onUndo, onRedo, onAddTransaction } = useFrame();
  return (
    <Header
      {...props}
      undo={{ what: undo, onClick: onUndo }}
      redo={{ what: redo, onClick: onRedo }}
      onAddTransaction={onAddTransaction}
    />
  );
}
