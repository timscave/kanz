import { useState } from "react";
import { Button } from "../../parts/Button";
import { Hint } from "../../parts/Details";
import { Drawer } from "../../parts/Drawer";
import { Select } from "../../parts/Select";
import { usePreview, useWrite } from "../../store";
import { countOf } from "./fields";
import { useCategoryOptions } from "./useOptions";

const LABEL = "Chosen transactions";

interface ChosenTransactionsProps {
  readonly chosen: readonly number[];
  /** Off for an account beside the budget. */
  readonly takesCategory: boolean;
  /** Lets go of them. */
  readonly onClose: () => void;
}

/** The drawer with what can be done to several transactions at once, as one change. */
export function ChosenTransactions(props: ChosenTransactionsProps) {
  const { chosen, takesCategory, onClose } = props;
  const run = useWrite();
  const options = useCategoryOptions(true);
  const [category, setCategory] = useState<number>();
  const giving =
    takesCategory && category !== undefined ? { transactions: chosen, category } : undefined;
  const { result, problem } = usePreview("set_category", giving);

  const give = async () => {
    if (!giving || problem) return;
    const sent = run("set_category", giving);
    if (sent.predicted || (await sent).result) onClose();
  };
  const title = `${countOf(chosen.length, "transaction")} chosen`;
  const count = (
    <p className="unseen" role="status">
      {title}
    </p>
  );
  if (!takesCategory) {
    return (
      <Drawer title={title} label={LABEL} beside onClose={onClose}>
        {count}
        <Hint>They are beside the budget, so they take no category.</Hint>
      </Drawer>
    );
  }
  return (
    <Drawer
      title={title}
      label={LABEL}
      beside
      onClose={onClose}
      onSubmit={give}
      foot={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button
            look="main"
            type="submit"
            disabled={!giving || problem !== undefined}
            why={giving ? undefined : "Choose a category first"}
          >
            Give
          </Button>
        </>
      }
    >
      {count}
      <Select
        label="Category"
        placeholder="Choose a category"
        options={options}
        value={category ?? null}
        onChange={(id) => setCategory(Number(id))}
      />
      {problem ? (
        <Hint>{problem.message}</Hint>
      ) : (
        result?.effect.notes.map((note) => <Hint key={note}>{note}</Hint>)
      )}
    </Drawer>
  );
}
