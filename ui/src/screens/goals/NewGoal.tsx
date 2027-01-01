import { useMemo, useState } from "react";
import { useNavigate } from "react-router";
import { settingsAt } from "../../frame/addresses";
import { Hint } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { AmountField } from "../../parts/Fields";
import { Modal } from "../../parts/Modal";
import { MONTHS_AHEAD, MonthField } from "../../parts/MonthField";
import { Says } from "../../parts/Says";
import { Select } from "../../parts/Select";
import {
  type GroupView,
  type SetGoalInput,
  useAmount,
  useMonths,
  useOpened,
  usePreview,
  useRead,
  useSettings,
  useUnsaved,
  useWrite,
} from "../../store";
import { useCommit } from "./useCommit";

const TITLE = "New goal";
const WHAT = "A goal is a category with an amount and a date.";
const TIMES = [
  { id: "once", name: "Once" },
  { id: "yearly", name: "Every year" },
];

/** Where the most goals are is where the next one most likely goes. */
function usualGroup(groups: readonly GroupView[]): number | undefined {
  const goals = ({ categories }: GroupView) =>
    categories.filter(({ target }) => target?.kind === "by_date").length;
  const most = groups.toSorted((a, b) => goals(b) - goals(a))[0];
  return most?.id;
}

/** "It needs a name, an amount and a month." */
function listed(parts: readonly (string | false)[]): string | undefined {
  const all = parts.filter(Boolean);
  if (all.length === 0) return undefined;
  const last = all.at(-1);
  return `It needs ${all.length === 1 ? last : `${all.slice(0, -1).join(", ")} and ${last}`}.`;
}

export function NewGoal({ onClose }: { readonly onClose: () => void }) {
  const { currency } = useSettings();
  const months = useMonths(MONTHS_AHEAD);
  const opened = useOpened();
  const run = useWrite();
  const navigate = useNavigate();
  const month = useRead("get_month", {}).data;
  const groups = useMemo(() => month?.groups.filter((group) => !group.hidden) ?? [], [month]);
  const [name, setName] = useState<string>();
  const [category, setCategory] = useState<number>();
  const [chosenGroup, setGroup] = useState<number>();
  const [amount, setAmount] = useState("");
  const [by, setBy] = useState<string>();
  const [yearly, setYearly] = useState(false);
  const typed = useAmount(amount);
  useUnsaved(
    name !== undefined || category !== undefined || amount.trim() !== "" || by !== undefined,
  );

  const categories = useMemo(
    () =>
      groups
        .flatMap((group) => group.categories)
        .filter(({ hidden, target }) => !hidden && !target?.due && !target?.loan)
        .map((one) => ({
          id: one.id,
          name: one.name,
          colour: one.colour,
          words: one.target?.text ?? one.available.text,
        })),
    [groups],
  );
  const existing = groups.flatMap((one) => one.categories).find((one) => one.id === category);
  const group = existing?.group.id ?? chosenGroup ?? usualGroup(groups);

  const goal = existing
    ? { category: existing.id }
    : name && group
      ? { category: name, group }
      : undefined;
  const isWhole = goal !== undefined && amount.trim() !== "" && by !== undefined;
  const input: SetGoalInput | undefined = isWhole
    ? { ...goal, amount, by, yearly, kind: "by_date" }
    : undefined;
  const preview = usePreview("set_goal", input);
  const { commit, problem: refused } = useCommit(input, onClose);
  const problem = refused ?? preview.problem ?? (amount.trim() === "" ? undefined : typed.problem);

  const missing = listed([
    !goal && "a name",
    amount.trim() === "" && "an amount",
    by === undefined && "a month",
  ]);

  const create = () => {
    if (input && preview.result) {
      commit((quiet) => run("set_goal", input, { basedOn: opened, quiet }));
    }
  };
  const cancel = <Button onClick={onClose}>Cancel</Button>;

  if (month && groups.length === 0) {
    return (
      <Modal
        title={TITLE}
        width={380}
        onClose={onClose}
        foot={
          <>
            {cancel}
            <Button look="main" onClick={() => navigate(settingsAt("categories"))}>
              Add a group
            </Button>
          </>
        }
      >
        <Hint>{WHAT}</Hint>
        <Hint>A goal is in a group, and there are no groups yet.</Hint>
      </Modal>
    );
  }
  return (
    <Modal
      title={TITLE}
      onClose={onClose}
      onSubmit={create}
      foot={
        <>
          {cancel}
          <Button look="main" type="submit" disabled={!preview.result} why={missing}>
            Create the goal
          </Button>
        </>
      }
    >
      <Hint>{WHAT}</Hint>
      <Select
        label="Name"
        options={categories}
        value={category ?? null}
        newName={name}
        newWords={(text) => `New category “${text}”`}
        placeholder="A new name, or a category"
        onNew={(text) => {
          setName(text);
          setCategory(undefined);
        }}
        onChange={(id) => setCategory(Number(id))}
        autoFocus
      />
      <Select
        label="Group"
        options={groups.map(({ id, name }) => ({ id, name }))}
        value={group ?? null}
        onChange={(id) => setGroup(Number(id))}
        disabled={existing !== undefined}
      />
      <AmountField label="Amount" value={amount} unit={currency} onChange={setAmount} />
      <MonthField label="Due" months={months} value={by} onChange={setBy} />
      <Select
        label="How often"
        options={TIMES}
        value={yearly ? "yearly" : "once"}
        onChange={(id) => setYearly(id === "yearly")}
      />
      <section>
        <Says text={preview.result?.effect.notes.join(" ")} problem={problem} />
        <Hint>
          {existing ? (
            <>
              It has <b>{existing.available.text}</b> already.
            </>
          ) : (
            "Nothing is assigned yet."
          )}
          {existing?.target && ` Its target, ${existing.target.text}, is replaced.`}
          {month && (
            <>
              {" "}
              Ready to assign has <b>{month.ready_to_assign.amount.text}</b>.
            </>
          )}
        </Hint>
      </section>
    </Modal>
  );
}
