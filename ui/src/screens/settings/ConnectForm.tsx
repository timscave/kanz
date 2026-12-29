import { type FormEvent, useEffect, useId, useRef, useState } from "react";
import { Actions, Hint } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { Labelled } from "../../parts/Fields";
import { Says } from "../../parts/Says";
import { type Problem, useMainServer } from "../../store";
import "./MainServer.css";
import "./Settings.css";

export const GETTING = "Getting the budget from the main server. This can take a minute.";
const LABEL = "The file from the main server";

interface ConnectFormProps {
  readonly file: string | undefined;
  readonly waits: boolean;
  /** The server has not said yet how it ended. */
  readonly unsure: boolean;
  readonly problem: Problem | undefined;
  /** `page` is the first screen: its heading names the field, and Connect is its blue button. */
  readonly look?: "band" | "page";
  /** The words of the button that leaves the form. A page has none while the budget may be on its way. */
  readonly leave?: string;
  readonly onConnect: (file: string) => void;
  readonly onLeave: () => void;
}

/** The file from the main server is all that connecting needs. No address and no token is typed. */
export function ConnectForm(props: ConnectFormProps) {
  const { file: asked = "", waits, unsure, problem, onConnect, onLeave } = props;
  const { look = "band", leave = "Cancel" } = props;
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

  const line = (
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
  );

  return (
    <form onSubmit={connect}>
      {look === "band" ? (
        <Labelled label={LABEL} htmlFor={id}>
          {line}
        </Labelled>
      ) : (
        <>
          <label className="unseen" htmlFor={id}>
            {LABEL}
          </label>
          {line}
        </>
      )}
      <Says id={`${id}-says`} text={text} problem={waits ? undefined : problem} />
      <Actions>
        <Button
          type="submit"
          look={waits || unsure ? "plain" : look === "band" ? "dark" : "main"}
          disabled={isEmpty}
          aria-disabled={waits || unsure}
        >
          {waits ? "Connecting" : "Connect"}
        </Button>
        {!waits && !(unsure && look === "page") && (
          <Button look="quiet" onClick={onLeave}>
            {leave}
          </Button>
        )}
      </Actions>
    </form>
  );
}

/** How a person gets the file, on the main server and then here. */
export function HowToGetIt() {
  return (
    <>
      <Hint>On the main server, run this in a terminal. The name is yours to choose.</Hint>
      <code className="token">kanz devices add laptop --to laptop.kanz</code>
      <Hint>Bring the file to this computer. It lets this computer in, so give it to nobody.</Hint>
    </>
  );
}
