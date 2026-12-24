import { Dialog } from "../../parts/Dialog";
import { EmptyState } from "../../parts/EmptyState";
import type { OverProps } from "./types";

/** A place for its issue to fill. */
export function AddTransaction({ onClose }: OverProps) {
  return (
    <Dialog label="Add transaction" onClose={onClose}>
      <EmptyState
        sentence="The form of a transaction is not built yet."
        action={{ name: "Close", onClick: onClose }}
      />
    </Dialog>
  );
}
