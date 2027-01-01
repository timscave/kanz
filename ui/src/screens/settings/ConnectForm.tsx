import { useEffect, useId, useRef, useState } from "react";
import { Button } from "../../parts/Button";
import { Hint } from "../../parts/Details";
import { Labelled } from "../../parts/Fields";
import { Says } from "../../parts/Says";
import { type Problem, useMainServer } from "../../store";
import "./MainServer.css";
import "./Settings.css";

export const GETTING = "Getting the budget from the main server. This can take a minute.";
const LABEL = "The file from the main server";

interface FileProps {
  readonly file: string | undefined;
  readonly waits: boolean;
  /** The server has not said yet how it ended. */
  readonly unsure: boolean;
  readonly problem: Problem | undefined;
  readonly onConnect: (file: string) => void;
}

/**
 * The file from the main server is all that connecting needs. No address and no token is typed. The field
 * and the button are for the form around them: the modal of Settings, and the first screen.
 */
export function useFile({ file: asked = "", waits, unsure, problem, onConnect }: FileProps) {
  const { chooseFile } = useMainServer();
  const [file, setFile] = useState(asked);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (problem) input.current?.focus();
  }, [problem]);
  const isEmpty = file.trim() === "";
  const connect = () => {
    if (!isEmpty && !waits && !unsure) onConnect(file.trim());
  };
  return { file, setFile, input, isEmpty, chooseFile, connect, waits, unsure, problem };
}

interface PartProps {
  readonly form: ReturnType<typeof useFile>;
}

/** `named` is for a page where a heading has the words of the label already. */
export function FileField({ form, named }: PartProps & { readonly named?: boolean }) {
  const { file, setFile, input, chooseFile, waits, problem } = form;
  const id = useId();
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
    <>
      {named ? (
        <>
          <label className="unseen" htmlFor={id}>
            {LABEL}
          </label>
          {line}
        </>
      ) : (
        <Labelled label={LABEL} htmlFor={id}>
          {line}
        </Labelled>
      )}
      <Says id={`${id}-says`} text={text} problem={waits ? undefined : problem} />
    </>
  );
}

export function ConnectButton({ form }: PartProps) {
  const { chooseFile, isEmpty, waits, unsure } = form;
  return (
    <Button
      type="submit"
      look="main"
      disabled={isEmpty}
      why={chooseFile && "Choose the file first"}
      aria-disabled={waits || unsure}
    >
      {waits ? "Connecting" : "Connect"}
    </Button>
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
