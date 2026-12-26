import { type FormEvent, useEffect, useId, useRef, useState } from "react";
import { Actions, Band, BandTitle, Hint, Lead } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { Labelled } from "../../parts/Fields";
import { Says } from "../../parts/Says";
import { type Problem, type SyncView, useMainServer } from "../../store";
import { changesIn } from "./MainServer";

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
  const { joining, connectMain, forgetJoining, watchJoining } = useMainServer();
  const waits = joining?.waiting ?? false;
  const choice = joining?.choice;
  useEffect(() => watchJoining(), [watchJoining]);

  // It is done when what was under way is gone.
  const waited = useRef(false);
  useEffect(() => {
    if (waited.current && !joining) onClose();
    waited.current = waits;
  }, [joining, waits, onClose]);

  const close = () => {
    forgetJoining();
    onClose();
  };
  return (
    <Band label={choice ? "Two different budgets" : "Connect to a main server"} onClose={close}>
      {choice ? (
        <Replace
          choice={choice}
          waits={waits}
          sync={sync}
          folder={folder}
          onReplace={() => connectMain(joining.file, true)}
          onKeep={close}
        />
      ) : (
        <Form
          file={joining?.file}
          waits={waits}
          problem={joining?.problem}
          onConnect={(file) => connectMain(file)}
          onCancel={close}
        />
      )}
    </Band>
  );
}

interface FormProps {
  readonly file: string | undefined;
  readonly waits: boolean;
  readonly problem: Problem | undefined;
  readonly onConnect: (file: string) => void;
  readonly onCancel: () => void;
}

function Form({ file: asked = "", waits, problem, onConnect, onCancel }: FormProps) {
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
    if (!isEmpty && !waits) onConnect(file.trim());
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
            look={waits ? "plain" : "dark"}
            disabled={isEmpty}
            aria-disabled={waits}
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
        <BandTitle title="Two different budgets" />
        <Hint>
          The one on the main server is not the one on this computer. Only one can stay here.
        </Hint>
      </div>
      <div>
        <Lead>On this computer now</Lead>
        <p className="here-now">{here}</p>
        {(lost || queued > 0) && (
          <Lead need>{[lost, queued > 0 && first].filter(Boolean).join(" ")}</Lead>
        )}
        {waits && <Says text={GETTING} />}
        <Actions>
          <Button look={waits ? "plain" : "dark"} aria-disabled={waits} onClick={onReplace}>
            {waits ? "Connecting" : "Replace the budget here"}
          </Button>
          {!waits && (
            <Button look="quiet" onClick={onKeep}>
              Keep this one
            </Button>
          )}
        </Actions>
      </div>
      <div>
        <h3 className="lines-title">If you replace it</h3>
        <Hint>
          {waiting
            ? "The budget that is here now is kept without them. Kanz keeps the queue and the conflicts beside it and does not use them again."
            : "This computer gets a copy of the budget on the main server. The one that is here now is kept, in"}
        </Hint>
        {folder && <code className="token">{folder}</code>}
      </div>
    </>
  );
}
