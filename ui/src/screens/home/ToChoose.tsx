import { Actions } from "../../parts/Band";
import { Button } from "../../parts/Button";
import type { Keep, Settling } from "../../store";
import { AboutConflict, Sides } from "../conflicts/Choice";
import type { OpenConflict } from "../conflicts/useOpenConflict";

interface ToChooseProps {
  readonly open: OpenConflict;
  readonly settling: Settling | undefined;
  readonly onKeep: (keep: Keep) => void;
  /** Opens the conflict that is in the place of one that is gone. Nothing when there is none. */
  readonly onNext: (() => void) | undefined;
  /** Leaves one that is gone. */
  readonly onClose: () => void;
}

/** A conflict on Home, as the band of its own screen shows it. */
export function ToChoose({ open, settling, onKeep, onNext, onClose }: ToChooseProps) {
  return (
    <>
      <p className="home-kind">Conflict</p>
      <AboutConflict open={open} settling={settling} />
      {open.is === "gone" ? (
        <div className="home-do">
          <div>
            <Actions>
              {onNext && <Button onClick={onNext}>Next conflict</Button>}
              <Button look="quiet" onClick={onClose}>
                Close
              </Button>
            </Actions>
          </div>
        </div>
      ) : (
        <div className="conflict-sides">
          <Sides conflict={open.conflict} settling={settling} onKeep={onKeep} />
        </div>
      )}
    </>
  );
}
