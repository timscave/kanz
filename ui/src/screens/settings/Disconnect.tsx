import { useEffect, useRef, useState } from "react";
import { Actions, Band, BandTitle, Hint, Lead } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { Says } from "../../parts/Says";
import { type Problem, type SyncView, useMainServer } from "../../store";
import { changesIn } from "./MainServer";

interface DisconnectProps {
  readonly sync: SyncView | undefined;
  readonly onClose: () => void;
}

const queuedOnes = (count: number) =>
  count === 1
    ? "1 change is still queued. When you disconnect, it is made in the budget here, and is not sent any more. If it does not fit, it comes up under Conflicts."
    : `${changesIn(count)} are still queued. When you disconnect, they are made in the budget here, and are not sent any more. One that does not fit comes up under Conflicts.`;

/** Lets this computer go on by itself. It says what that means before it is done. */
export function Disconnect({ sync, onClose }: DisconnectProps) {
  const { disconnectMain } = useMainServer();
  const [waits, setWaits] = useState(false);
  const [problem, setProblem] = useState<Problem>();
  const queued = sync?.queued ?? 0;
  const isThere = useRef(true);
  useEffect(() => {
    isThere.current = true;
    return () => {
      isThere.current = false;
    };
  }, []);

  const disconnect = async () => {
    if (waits) return;
    setWaits(true);
    // Only what the person was told of. One that is queued meanwhile is told first.
    const refused = await disconnectMain(queued > 0, () => isThere.current);
    if (!isThere.current) return;
    setWaits(false);
    setProblem(refused);
    if (!refused) onClose();
  };
  // The lines above say this one, with what is queued by now.
  const told = problem?.code === "needs_choice" && queued > 0 ? undefined : problem;

  return (
    <Band label="Disconnect" onClose={onClose}>
      <div className="about-server">
        <BandTitle title="Disconnect" />
        <Hint>This computer keeps the whole budget and goes on by itself.</Hint>
      </div>
      <div>
        {queued > 0 && <Lead need>{queuedOnes(queued)}</Lead>}
        {told && <Says problem={told} />}
        <Actions>
          <Button look="dark" aria-disabled={waits} onClick={disconnect}>
            {queued > 0 ? "Disconnect all the same" : "Disconnect"}
          </Button>
          <Button look="quiet" onClick={onClose}>
            Cancel
          </Button>
        </Actions>
      </div>
      <div>
        <h3 className="lines-title">After that</h3>
        <Hint>
          What is changed here from then on is not on the main server. You can connect again with a
          new file. What only this computer has then comes up under Conflicts.
        </Hint>
      </div>
    </Band>
  );
}
