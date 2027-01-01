import type { ReactNode } from "react";
import { Header, type HeaderFigure } from "../parts/Header";
import { useFrame } from "./FrameData";

interface PageProps {
  /** The `Drawer` that is open, on the right of the part that scrolls. */
  readonly drawer?: ReactNode;
  readonly children: ReactNode;
}

/** The page area of a screen: what scrolls, and the drawer beside it. */
export function Page({ drawer, children }: PageProps) {
  return (
    <>
      <div className="page">{children}</div>
      {/* It stays while one drawer takes the place of another, so that only the first one moves. */}
      {drawer && <div className="drawer-place">{drawer}</div>}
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
