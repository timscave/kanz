import { useCallback } from "react";
import { type ChangeView, type Problem, useWrite } from "../../store";

const needsChoice = ({ code }: Problem) => code === "needs_choice";

/**
 * Undoes a change, or redoes one that is undone. When later changes depend on it, it is opened: the
 * band has the choice.
 */
export function useTakeBack(onChoice: (id: number) => void) {
  const run = useWrite();
  return useCallback(
    async ({ id, undone }: Pick<ChangeView, "id" | "undone">) => {
      const { problem } = await run(
        undone ? "redo" : "undo",
        { change: id },
        { quiet: needsChoice },
      );
      if (problem && needsChoice(problem)) onChoice(id);
    },
    [run, onChoice],
  );
}
