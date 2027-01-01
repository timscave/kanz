import { useEffect, useRef, useState } from "react";
import { type ManageSetupInput, type Problem, type Sent, useWrite } from "../../store";

export interface AtOnce {
  /** Runs it. `onDone` is called when it is done, which closes the modal or empties its field. */
  readonly run: (input: ManageSetupInput, onDone?: () => void) => Promise<void>;
  /** What was done last, in the words of History. */
  readonly did?: string;
  /** Why the last one was refused. */
  readonly problem?: Problem;
  /** Something was done, and Cancel does not take it back. */
  readonly hasDone: boolean;
}

/**
 * What a modal does at once while it stays open, such as Move up. The notice is behind the modal, so the
 * modal tells how it went. Once it is closed, the notice tells a refusal.
 */
export function useAtOnce(): AtOnce {
  const write = useWrite();
  const [told, setTold] = useState<Pick<AtOnce, "did" | "problem">>({});
  const [hasDone, setHasDone] = useState(false);
  const isOpen = useRef(false);
  const last = useRef<Sent>(undefined);
  useEffect(() => {
    isOpen.current = true;
    return () => {
      isOpen.current = false;
    };
  }, []);

  const run = async (input: ManageSetupInput, onDone?: () => void) => {
    const sent = write("manage_setup", input, { quiet: () => isOpen.current });
    last.current = sent;
    const isDone = (did: string) => {
      setTold({ did });
      setHasDone(true);
      onDone?.();
    };
    if (sent.predicted) isDone(sent.predicted.did);
    const { result, problem } = await sent;
    if (!isOpen.current) return;
    if (problem) setTold({ problem });
    else if (result && !sent.predicted && last.current === sent) isDone(result.did);
  };
  return { run, ...told, hasDone };
}
