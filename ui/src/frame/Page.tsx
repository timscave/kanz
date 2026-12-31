import type { ReactNode } from "react";
import { Header, type HeaderFigure } from "../parts/Header";
import { useFrame } from "./FrameData";
import { LevelContext, useLevel } from "./keys";

interface PageProps {
  /** The `Drawer` that is open, on the right of the part that scrolls. */
  readonly drawer?: ReactNode;
  /** The `Band` that is open, under the part that scrolls. */
  readonly band?: ReactNode;
  readonly children: ReactNode;
}

/**
 * The page area of a screen: what scrolls, the drawer beside it and the band under it. A band of the frame
 * comes first, and the screen's own band or drawer waits behind it with what was typed in it.
 */
export function Page({ drawer, band, children }: PageProps) {
  const { band: ofFrame } = useFrame();
  const ofFrameLevel = useLevel("drawer");
  return (
    <>
      <div className={band || ofFrame ? "page with-band" : "page"}>{children}</div>
      {band && (
        <div className="band-place" hidden={Boolean(ofFrame)}>
          {band}
        </div>
      )}
      {/* It stays while one drawer takes the place of another, so that only the first one moves. */}
      {drawer && (
        <div className="drawer-place" hidden={Boolean(ofFrame)}>
          {drawer}
        </div>
      )}
      {/* As high as a drawer, so that the newest of the two closes first. */}
      <LevelContext value={ofFrameLevel}>{ofFrame}</LevelContext>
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
