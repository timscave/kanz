import { useCallback } from "react";
import { type ChangeView, type Problem, type Seen, useWrite } from "../../store";

const needsChoice = ({ code }: Problem) => code === "needs_choice";

/**
 * Undoes a change, or redoes one that is undone, as the list that shows it has `seen` it. When later changes depend on it, it is opened: the
 * drawer has the choice.
 */
export function useTakeBack(onChoice: (id: number) => void) {
  const run = useWrite();
  return useCallback(
    async ({ id, undone }: Pick<ChangeView, "id" | "undone">, seen: Seen | undefined) => {
      const { problem } = await run(
        undone ? "redo" : "undo",
        { change: id },
        { basedOn: seen, quiet: needsChoice },
      );
      if (problem && needsChoice(problem)) onChoice(id);
    },
    [run, onChoice],
  );
}
