import { useState } from "react";
import type { Problem } from "../api/generated";
import type { Sent } from "./Store";

/**
 * Sends what a form in a modal commits, and closes it. The notice is behind a modal, so a refusal is told in
 * the form while that is open, and by the notice once it is closed. `form` is what is in the form: the
 * refusal goes when something else is typed.
 */
export function useCommit(form: unknown, onClose: () => void) {
  const now = JSON.stringify(form);
  const [refused, setRefused] = useState<{
    readonly problem: Problem;
    readonly form: string | undefined;
  }>();
  const [sending, setSending] = useState(false);

  const commit = async (start: (quiet: () => boolean) => Sent) => {
    if (sending) return;
    const sent: Sent = start(() => sent.predicted === undefined);
    if (sent.predicted) return onClose();
    setSending(true);
    const { problem } = await sent;
    setSending(false);
    if (problem) setRefused({ problem, form: now });
    else onClose();
  };
  return { commit, problem: refused && refused.form === now ? refused.problem : undefined };
}
