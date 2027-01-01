import { useEffect, useRef, useState } from "react";
import { Button } from "../../parts/Button";
import { Hint, Lead } from "../../parts/Details";
import { Modal } from "../../parts/Modal";
import { Says } from "../../parts/Says";
import { type Problem, useMainServer } from "../../store";
import { ConnectButton, FileField, GETTING, HowToGetIt, useFile } from "./ConnectForm";

const TITLE = "Connect to a main server";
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
 * goes on when the modal is closed, and the notice tells how it ended.
 */
export function Connect({ folder, onClose }: ConnectProps) {
  const { joining, connectMain, watchJoining } = useMainServer();
  const waits = joining?.waiting ?? false;
  const unsure = joining?.unsure ?? false;
  const choice = joining?.choice;
  useEffect(() => watchJoining(), [watchJoining]);
  const form = useFile({
    file: joining?.file,
    waits,
    unsure,
    problem: joining?.problem,
    onConnect: (file) => connectMain(file),
  });

  // It is done when what was under way is gone.
  const isOpen = waits || unsure;
  const wasOpen = useRef(false);
  useEffect(() => {
    if (wasOpen.current && !joining) onClose();
    wasOpen.current = isOpen;
  }, [joining, isOpen, onClose]);

  if (choice) {
    const { title, isLost } = asks(choice);
    return (
      <Modal
        title={title}
        onClose={onClose}
        foot={
          <Answers
            isLost={isLost}
            waits={waits}
            onReplace={() => connectMain(joining.file, true)}
            onKeep={onClose}
          />
        }
      >
        <Question choice={choice} waits={waits} folder={folder} />
      </Modal>
    );
  }
  return (
    <Modal
      title={TITLE}
      onClose={onClose}
      onSubmit={form.connect}
      foot={
        <>
          {/* Closing it stops nothing that is under way. */}
          <Button onClick={onClose}>{isOpen ? "Close" : "Cancel"}</Button>
          <ConnectButton form={form} />
        </>
      }
    >
      <Hint>
        This computer gets a copy of the budget, which also works while the main server is off. What
        only this computer has of the same budget comes up under Conflicts.
      </Hint>
      <section>
        <FileField form={form} />
      </section>
      <section className="about-file">
        <h3 className="lines-title">Where the file comes from</h3>
        <HowToGetIt />
      </section>
    </Modal>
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

interface QuestionProps {
  readonly choice: Problem;
  readonly waits: boolean;
  readonly folder: string | undefined;
}

/** Another budget is here. Nothing of it goes before the person has read what is in it. */
function Question({ choice, waits, folder }: QuestionProps) {
  const now = useRef<HTMLElement>(null);
  // The field that had the focus is gone. The modal takes it, and no button.
  useEffect(() => now.current?.closest("dialog")?.focus({ preventScroll: true }), []);

  const { here, waits: waiting, keep, isLost } = asks(choice);
  const after = isLost
    ? "This computer gets a copy of the budget on the main server. The list of what waits is kept, and Kanz does not use it again. It is in"
    : waiting
      ? "The budget that is here now is kept without them. Kanz keeps the queue and the conflicts beside it and does not use them again."
      : "This computer gets a copy of the budget on the main server. What only this computer has is not in it. The budget that is here now is kept, in";

  return (
    <>
      <Hint>
        {isLost
          ? "It is not the one on the main server. What still waits here is for that budget and fits no other."
          : "It is not the same as the one on the main server. Only one of them can stay here."}
      </Hint>
      <section ref={now}>
        <Lead>On this computer now</Lead>
        <p className="here-now">{here}</p>
        {(waiting || keep) && <Lead need>{[waiting, keep].filter(Boolean).join(" ")}</Lead>}
      </section>
      <section className="about-file">
        <h3 className="lines-title">If you replace it</h3>
        <Hint>{after}</Hint>
        {folder && <code className="token">{folder}</code>}
      </section>
      {waits && <Says text={GETTING} />}
    </>
  );
}

interface AnswersProps {
  readonly isLost: boolean;
  readonly waits: boolean;
  readonly onReplace: () => void;
  readonly onKeep: () => void;
}

/** The two answers. They come where Connect was, under the pointer of somebody who may still press it. */
function Answers({ isLost, waits, onReplace, onKeep }: AnswersProps) {
  const [since] = useState(() => performance.now());
  const answers = (answer: () => void) => () => {
    if (performance.now() - since >= TO_READ) answer();
  };
  return (
    <>
      {waits ? (
        <Button onClick={onKeep}>Close</Button>
      ) : (
        <Button onClick={answers(onKeep)}>{isLost ? "Keep what waits" : "Keep this one"}</Button>
      )}
      <Button look="main" aria-disabled={waits} onClick={answers(onReplace)}>
        {waits ? "Connecting" : "Replace the budget here"}
      </Button>
    </>
  );
}
