import { Dialog } from "../../parts/Dialog";
import { EmptyState } from "../../parts/EmptyState";
import type { OverProps } from "./types";

/** A place for its issue to fill. */
export function Search({ onClose }: OverProps) {
  return (
    <Dialog label="Search" onClose={onClose}>
      <EmptyState
        sentence="Search is not built yet."
        action={{ name: "Close", onClick: onClose }}
      />
    </Dialog>
  );
}
