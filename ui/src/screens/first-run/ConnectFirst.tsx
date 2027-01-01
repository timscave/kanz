import { useEffect, useRef, useState } from "react";
import { Button } from "../../parts/Button";
import { Actions } from "../../parts/Details";
import { GroupHeading } from "../../parts/GroupHeading";
import { useMainServer } from "../../store";
import { ConnectButton, FileField, HowToGetIt, useFile } from "../settings/ConnectForm";

interface ConnectFirstProps {
  readonly onLeave: () => void;
}

/**
 * Gets the budget of a main server on a computer that has none. It has the field of Settings, so each
 * refusal is told as there. Once the budget is here, the app takes the place of this screen.
 */
export function ConnectFirst({ onLeave }: ConnectFirstProps) {
  const { joining, connectMain, watchJoining } = useMainServer();
  useEffect(() => watchJoining(), [watchJoining]);

  const waits = joining?.waiting ?? false;
  const unsure = joining?.unsure ?? false;
  // It is done when what was under way is gone. The budget is still to be loaded then.
  const [isDone, setIsDone] = useState(false);
  const wasOpen = useRef(false);
  useEffect(() => {
    if (wasOpen.current && !joining) setIsDone(true);
    wasOpen.current = waits || unsure;
  }, [joining, waits, unsure]);

  const form = useFile({
    file: joining?.file,
    waits: waits || isDone,
    unsure,
    // A budget that came here by another door meanwhile is asked about in Settings.
    problem: joining?.problem ?? joining?.choice,
    onConnect: (file) => connectMain(file),
  });

  return (
    <>
      <h1>Connect to your budget</h1>
      <p>
        This computer gets a copy of the budget on your main server, which also works while that one
        is off.
      </p>
      <GroupHeading name="Where the file comes from" />
      <div className="how-to-get-it">
        <HowToGetIt />
      </div>
      <GroupHeading name="The file" />
      <form
        onSubmit={(event) => {
          event.preventDefault();
          form.connect();
        }}
      >
        <FileField form={form} named />
        <Actions>
          <ConnectButton form={form} />
          {/* There is no way out while the budget may be on its way. */}
          {!form.waits && !unsure && <Button onClick={onLeave}>Start a new budget instead</Button>}
        </Actions>
      </form>
    </>
  );
}
