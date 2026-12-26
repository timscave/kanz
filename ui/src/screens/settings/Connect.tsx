import { type FormEvent, type ReactNode, useEffect, useId, useRef, useState } from "react";
import { Actions, Band, BandTitle, Hint, Lead } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { Labelled } from "../../parts/Fields";
import { Says } from "../../parts/Says";
import { type Problem, type SyncView, useMainServer } from "../../store";
import { changesIn } from "./MainServer";

const ONE_BUDGET = "A budget is here already";
/** How long the question takes no click, so that a double click on Connect does not answer it. */
export const TO_READ = 700;
const GETTING = "Getting the budget from the main server. This can take a minute.";

interface ConnectProps {
  readonly sync: SyncView | undefined;
  /** The folder of the backups, where a budget is kept that is replaced. */
  readonly folder: string | undefined;
  readonly onClose: () => void;
}

/**
 * Connects this computer with a main server, with the file that was made there. What is under way
 * goes on when the band is closed, and the notice tells how it ended.
 */
export function Connect({ sync, folder, onClose }: ConnectProps) {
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
    <Band label={choice ? ONE_BUDGET : "Connect to a main server"} onClose={onClose}>
      {choice ? (
        <Replace
          choice={choice}
          waits={waits}
          sync={sync}
          folder={folder}
          onReplace={() => connectMain(joining.file, true)}
          onKeep={onClose}
        />
      ) : (
        <Form
          file={joining?.file}
          waits={waits}
          unsure={joining?.unsure ?? false}
          problem={joining?.problem}
          onConnect={(file) => connectMain(file)}
          onCancel={onClose}
        />
      )}
    </Band>
  );
}

interface FormProps {
  readonly file: string | undefined;
  readonly waits: boolean;
  /** The server has not said yet how it ended. */
  readonly unsure: boolean;
  readonly problem: Problem | undefined;
  readonly onConnect: (file: string) => void;
  readonly onCancel: () => void;
}

function Form({ file: asked = "", waits, unsure, problem, onConnect, onCancel }: FormProps) {
  const { chooseFile } = useMainServer();
  const [file, setFile] = useState(asked);
  const input = useRef<HTMLInputElement>(null);
  const id = useId();
  useEffect(() => {
    if (problem) input.current?.focus();
  }, [problem]);

  const isEmpty = file.trim() === "";
  const connect = (event: FormEvent) => {
    event.preventDefault();
    if (!isEmpty && !waits && !unsure) onConnect(file.trim());
  };
  const choose = async () => {
    const chosen = await chooseFile?.();
    if (chosen) setFile(chosen);
    input.current?.focus();
  };
  const text = waits
    ? GETTING
    : chooseFile
      ? undefined
      : "Type where the file is on this computer, with its whole path.";

  return (
    <>
      <div className="about-server">
        <BandTitle title="Connect to a main server" />
        <Hint>
          This computer gets a copy of the budget, which also works while the main server is off.
        </Hint>
      </div>
      <form onSubmit={connect}>
        <Labelled label="The file from the main server" htmlFor={id}>
          <div className="file-line">
            <span className="field file">
              <input
                ref={input}
                id={id}
                value={file}
                placeholder="/media/usb/laptop.kanz"
                // biome-ignore lint/a11y/noAutofocus: a form that was just opened starts at its first field
                autoFocus
                readOnly={waits}
                autoComplete="off"
                autoCapitalize="off"
                spellCheck={false}
                aria-invalid={problem !== undefined || undefined}
                aria-describedby={`${id}-says`}
                onChange={(event) => setFile(event.target.value)}
              />
            </span>
            {chooseFile && (
              <Button aria-disabled={waits} onClick={() => !waits && choose()}>
                Choose the file
              </Button>
            )}
          </div>
        </Labelled>
        <Says id={`${id}-says`} text={text} problem={waits ? undefined : problem} />
        <Actions>
          <Button
            type="submit"
            look={waits || unsure ? "plain" : "dark"}
            disabled={isEmpty}
            aria-disabled={waits || unsure}
          >
            {waits ? "Connecting" : "Connect"}
          </Button>
          {!waits && (
            <Button look="quiet" onClick={onCancel}>
              Cancel
            </Button>
          )}
        </Actions>
      </form>
      <div>
        <h3 className="lines-title">Where the file comes from</h3>
        <Hint>On the main server, run this in a terminal. The name is yours to choose.</Hint>
        <code className="token">kanz devices add laptop --to laptop.kanz</code>
        <Hint>
          Bring the file to this computer. It lets this computer in, so give it to nobody.
        </Hint>
      </div>
    </>
  );
}

interface ReplaceProps {
  readonly choice: Problem;
  readonly waits: boolean;
  readonly sync: SyncView | undefined;
  readonly folder: string | undefined;
  readonly onReplace: () => void;
  readonly onKeep: () => void;
}

/** Another budget is here. Nothing of it goes before the person has read what is in it. */
function Replace({ choice, waits, sync, folder, onReplace, onKeep }: ReplaceProps) {
  const title = useRef<HTMLDivElement>(null);
  // The field that had the focus is gone. The band takes it, and no button.
  useEffect(() => title.current?.closest<HTMLElement>(".band")?.focus({ preventScroll: true }), []);

  // It comes under the pointer of somebody who may still be pressing Connect.
  const [since] = useState(() => performance.now());
  const answers = (answer: () => void) => () => {
    if (performance.now() - since >= TO_READ) answer();
  };

  const { queued = 0, conflicts = 0 } = sync ?? {};
  const waiting = queued + conflicts > 0;
  // The first sentence is what is here, and the others are what is lost with it.
  const end = choice.message.indexOf(". ") + 1;
  const here = end > 0 ? choice.message.slice(0, end) : choice.message;
  const lost = end > 0 ? choice.message.slice(end + 1) : "";
  const first = `To have the ${queued === 1 ? "change" : changesIn(queued)} in this budget first, keep it and disconnect.`;

  return (
    <>
      <div ref={title} className="about-server">
        <BandTitle title={ONE_BUDGET} />
        <Hint>
          It is not the same as the one on the main server. Only one of them can stay here.
        </Hint>
      </div>
      <div>
        <Lead>On this computer now</Lead>
        <p className="here-now">{here}</p>
        {(lost || queued > 0) && (
          <Lead need>{[lost, queued > 0 && first].filter(Boolean).join(" ")}</Lead>
        )}
        {waits && <Says text={GETTING} />}
        <Apart>
          {!waits && <Button onClick={answers(onKeep)}>Keep this one</Button>}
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
        <Hint>
          {waiting
            ? "The budget that is here now is kept without them. Kanz keeps the queue and the conflicts beside it and does not use them again."
            : "This computer gets a copy of the budget on the main server. What only this computer has is not in it. The budget that is here now is kept, in"}
        </Hint>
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
