import { Dialog } from "../../parts/Dialog";
import { EmptyState } from "../../parts/EmptyState";
import type { OverProps } from "./types";

/** A place for its issue to fill. */
export function AddAccount({ onClose }: OverProps) {
  return (
    <Dialog label="Add account" onClose={onClose}>
      <EmptyState
        sentence="The form of an account is not built yet."
        action={{ name: "Close", onClick: onClose }}
      />
    </Dialog>
  );
}
