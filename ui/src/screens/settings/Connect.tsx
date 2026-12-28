import { type ReactNode, useEffect, useRef, useState } from "react";
import { Actions, Band, BandTitle, Hint, Lead } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { Says } from "../../parts/Says";
import { type Problem, useMainServer } from "../../store";
import { ConnectForm, GETTING, HowToGetIt } from "./ConnectForm";

const ONE_BUDGET = "A budget is here already";
/** The file of the other one is missing or damaged, and something still waits for it. */
const LOST_BUDGET = "This computer had another budget";
/** How long the question takes no click, so that a double click on Connect does not answer it. */
export const TO_READ = 700;

interface ConnectProps {
  /** The folder of the backups, where a budget is kept that is replaced. */
  readonly folder: string | undefined;
  readonly onClose: () => void;
}

/**
 * Connects this computer with a main server, with the file that was made there. What is under way
 * goes on when the band is closed, and the notice tells how it ended.
 */
export function Connect({ folder, onClose }: ConnectProps) {
  const { joining, connectMain, watchJoining } = useMainServer();
  const waits = joining?.waiting ?? false;
  const choice = joining?.choice;
  useEffect(() => watchJoining(), [watchJoining]);

  // It is done when what was under way is gone.
  const isOpen = waits || (joining?.unsure ?? false);
  const wasOpen = useRef(false);
  useEffect(() => {
    if (wasOpen.current && !joining) onClose();
    wasOpen.current = isOpen;
  }, [joining, isOpen, onClose]);

  return (
    <Band label={choice ? asks(choice).title : "Connect to a main server"} onClose={onClose}>
      {choice ? (
        <Replace
          choice={choice}
          waits={waits}
          folder={folder}
          onReplace={() => connectMain(joining.file, true)}
          onKeep={onClose}
        />
      ) : (
        <>
          <div className="about-server">
            <BandTitle title="Connect to a main server" />
            <Hint>
              This computer gets a copy of the budget, which also works while the main server is
              off. What only this computer has of the same budget comes up under Conflicts.
            </Hint>
          </div>
          <ConnectForm
            file={joining?.file}
            waits={waits}
            unsure={joining?.unsure ?? false}
            problem={joining?.problem}
            onConnect={(file) => connectMain(file)}
            onLeave={onClose}
          />
          <div>
            <h3 className="lines-title">Where the file comes from</h3>
            <HowToGetIt />
          </div>
        </>
      )}
    </Band>
  );
}

/**
 * What the server asks, for a person who answers with a button. Its first sentence is what is here,
 * and the others are what becomes of all that waits for it. Its `next` begins with how to keep it, when
 * there is a way, and goes on with how to replace the budget from a terminal.
 */
function asks({ message, next }: Problem) {
  const end = message.indexOf(". ") + 1;
  const here = end > 0 ? message.slice(0, end) : message;
  const keep = next?.split(/To (?:replace|put) /)[0]?.trim();
  const isLost = here.includes("missing or damaged");
  const title = isLost ? LOST_BUDGET : ONE_BUDGET;
  const waits = end > 0 ? message.slice(end + 1) : "";
  return { title, here, waits, keep, isLost };
}

interface ReplaceProps {
  readonly choice: Problem;
  readonly waits: boolean;
  readonly folder: string | undefined;
  readonly onReplace: () => void;
  readonly onKeep: () => void;
}

/** Another budget is here. Nothing of it goes before the person has read what is in it. */
function Replace({ choice, waits, folder, onReplace, onKeep }: ReplaceProps) {
  const title = useRef<HTMLDivElement>(null);
  // The field that had the focus is gone. The band takes it, and no button.
  useEffect(() => title.current?.closest<HTMLElement>(".band")?.focus({ preventScroll: true }), []);

  // It comes under the pointer of somebody who may still be pressing Connect.
  const [since] = useState(() => performance.now());
  const answers = (answer: () => void) => () => {
    if (performance.now() - since >= TO_READ) answer();
  };

  const { title: name, here, waits: waiting, keep, isLost } = asks(choice);
  const after = isLost
    ? "This computer gets a copy of the budget on the main server. The list of what waits is kept, and Kanz does not use it again. It is in"
    : waiting
      ? "The budget that is here now is kept without them. Kanz keeps the queue and the conflicts beside it and does not use them again."
      : "This computer gets a copy of the budget on the main server. What only this computer has is not in it. The budget that is here now is kept, in";

  return (
    <>
      <div ref={title} className="about-server">
        <BandTitle title={name} />
        <Hint>
          {isLost
            ? "It is not the one on the main server. What still waits here is for that budget and fits no other."
            : "It is not the same as the one on the main server. Only one of them can stay here."}
        </Hint>
      </div>
      <div>
        <Lead>On this computer now</Lead>
        <p className="here-now">{here}</p>
        {(waiting || keep) && <Lead need>{[waiting, keep].filter(Boolean).join(" ")}</Lead>}
        {waits && <Says text={GETTING} />}
        <Apart>
          {!waits && (
            <Button onClick={answers(onKeep)}>
              {isLost ? "Keep what waits" : "Keep this one"}
            </Button>
          )}
          <Button
            look={waits ? "plain" : "dark"}
            aria-disabled={waits}
            onClick={answers(onReplace)}
          >
            {waits ? "Connecting" : "Replace the budget here"}
          </Button>
        </Apart>
      </div>
      <div>
        <h3 className="lines-title">If you replace it</h3>
        <Hint>{after}</Hint>
        {folder && <code className="token">{folder}</code>}
      </div>
    </>
  );
}

/** Two answers on one line. The last is at the end, away from where Connect was. */
function Apart({ children }: { readonly children: ReactNode }) {
  return (
    <div className="apart">
      <Actions>{children}</Actions>
    </div>
  );
}
