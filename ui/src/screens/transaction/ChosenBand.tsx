import { useState } from "react";
import { Actions, Band, BandTitle, Hint } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { Select } from "../../parts/Select";
import { usePreview, useWrite } from "../../store";
import { countOf } from "./fields";
import { useCategoryOptions } from "./useOptions";

const COLUMNS = "minmax(0, 0.8fr) minmax(0, 1fr) minmax(0, 1.1fr)";

interface ChosenBandProps {
  readonly chosen: readonly number[];
  /** Off for an account beside the budget. */
  readonly takesCategory: boolean;
  /** Lets go of them. */
  readonly onClose: () => void;
}

/** What can be done to several transactions at once, each as one change. */
export function ChosenBand({ chosen, takesCategory, onClose }: ChosenBandProps) {
  const run = useWrite();
  const options = useCategoryOptions(true);
  const [category, setCategory] = useState<number>();
  const giving = category === undefined ? undefined : { transactions: chosen, category };
  const { result, problem } = usePreview("set_category", giving);

  const send = async (sent: ReturnType<typeof run>) => {
    if (sent.predicted || (await sent).result) onClose();
  };
  const mark = (cleared: boolean) => send(run("mark_cleared", { transactions: chosen, cleared }));
  const notes = result?.effect.notes ?? [];
  return (
    <Band label="Chosen transactions" columns={COLUMNS} beside onClose={onClose}>
      <div>
        <div role="status">
          <BandTitle title={countOf(chosen.length, "transaction")} words="chosen" />
        </div>
      </div>
      <div>
        <Actions>
          <Button onClick={() => mark(true)}>Mark cleared</Button>
          <Button onClick={() => mark(false)}>Mark not cleared</Button>
        </Actions>
      </div>
      <div>
        {takesCategory && (
          <>
            <Actions>
              <Select
                look="line"
                label="Category"
                placeholder="Choose a category"
                options={options}
                value={category ?? null}
                onChange={(id) => setCategory(Number(id))}
              />
              <Button
                look="dark"
                disabled={!giving || problem !== undefined}
                onClick={() => giving && send(run("set_category", giving))}
              >
                Give
              </Button>
            </Actions>
            {problem ? (
              <Hint>{problem.message}</Hint>
            ) : (
              notes.map((note) => <Hint key={note}>{note}</Hint>)
            )}
          </>
        )}
      </div>
    </Band>
  );
}
