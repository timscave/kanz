import { useRef, useState } from "react";
import { flushSync } from "react-dom";
import { useNavigate } from "react-router";
import { budgetAt } from "../../frame/addresses";
import { Button } from "../../parts/Button";
import { Actions, Facts, Hint, Lines } from "../../parts/Details";
import { Drawer } from "../../parts/Drawer";
import { AmountField, Checkbox } from "../../parts/Fields";
import { MONTHS_AHEAD, MonthField } from "../../parts/MonthField";
import { Says } from "../../parts/Says";
import { GoalTrack } from "../../parts/Track";
import {
  type CategoryView,
  type TargetView,
  useMonths,
  useOpened,
  usePreview,
  useRead,
  useSettings,
  useToday,
  useUnsaved,
  useWrite,
} from "../../store";
import { CategoryPopover } from "../budget/forms";
import { outlookOf } from "./outlook";

const MONTHS_BACK = 4;

interface GoalDrawerProps {
  readonly goal: CategoryView;
  /** The arrows opened it, and go on in the calendar. */
  readonly beside: boolean;
  readonly changing: boolean;
  readonly onChange: (changing: boolean) => void;
  readonly onClose: () => void;
}

/** A goal, open: how it gets there, what helps it, and what went in. */
export function GoalDrawer(props: GoalDrawerProps) {
  const { goal, beside, changing, onChange, onClose } = props;
  const { target } = goal;
  const [changed, setChanged] = useState(false);
  if (!target) return null;
  if (changing) {
    const closeForm = () => {
      setChanged(true);
      onChange(false);
    };
    return <ChangeGoal goal={goal} target={target} onClose={closeForm} />;
  }
  return (
    <Drawer {...head(goal)} title={goal.name} beside={beside} onClose={onClose}>
      <HowFar goal={goal} target={target} />
      <WhatToDo
        goal={goal}
        target={target}
        changed={changed}
        onChange={() => onChange(true)}
        onClose={onClose}
      />
      <WentIn goal={goal.id} since={target.since} />
    </Drawer>
  );
}

const head = ({ group, available }: CategoryView) => ({
  words: group.name,
  figure: available.text,
  tone: available.milli < 0 ? ("bad" as const) : undefined,
});

interface GoalProps {
  readonly goal: CategoryView;
  readonly target: TargetView;
}

/** What is saved of it, what is to go, and when it is due. */
function HowFar({ goal, target }: GoalProps) {
  const { amount, to_go, due_text, monthly } = target;
  const outlook = outlookOf(target);
  return (
    <section className="goal-far">
      <GoalTrack saved={goal.available} wanted={amount} colour={goal.colour} />
      <Facts
        facts={[
          ["Goal", amount.text],
          ...(to_go ? ([["To go", to_go.text]] as const) : []),
          ...(due_text ? ([["Due", due_text]] as const) : []),
          ...(monthly.milli > 0 ? ([["A month", monthly.text]] as const) : []),
        ]}
      />
      {outlook && <Hint>{outlook}</Hint>}
    </section>
  );
}

interface WhatToDoProps extends GoalProps {
  /** The form was just closed, so its button has the focus again. */
  readonly changed: boolean;
  readonly onChange: () => void;
  readonly onClose: () => void;
}

function WhatToDo({ goal, target, changed, onChange, onClose }: WhatToDoProps) {
  const { id, to_fund, available, pinned } = goal;
  const { state } = target;
  const run = useWrite();
  const navigate = useNavigate();
  const buttons = useRef<HTMLElement>(null);
  const fund = to_fund.milli > 0 ? { categories: [id] } : undefined;
  const funding = usePreview("fund_targets", fund);
  const notes = funding.result?.effect.notes ?? [];
  const thisMonth = useToday().slice(0, 7);
  const isPast = target.due ? target.due < thisMonth : false;

  /** Does what a button says. The button may go with it, and then the focus stays in the drawer. */
  const act = (write: () => void) => {
    flushSync(write);
    if (document.activeElement === document.body) buttons.current?.querySelector("button")?.focus();
  };

  const isOverspent = available.milli < 0;
  const [covering, setCovering] = useState(false);
  const month = useRead("get_month", {}).data;

  return (
    <section ref={buttons}>
      <Actions>
        {isOverspent && (
          <Button look="main" onClick={() => setCovering(true)}>
            Cover
          </Button>
        )}
        {fund && (
          <Button
            look={isOverspent ? "plain" : "main"}
            figure={to_fund.text}
            disabled={funding.problem !== undefined}
            why={funding.problem?.message}
            onClick={() => act(() => run("fund_targets", fund))}
          >
            Fund this month
          </Button>
        )}
        <Button onClick={onChange} autoFocus={changed}>
          Change the goal
        </Button>
        {state !== "reached" && (
          <Button
            onClick={() => act(() => run("set_goal", { category: id, paused: state !== "paused" }))}
          >
            {state === "paused" ? "Resume" : "Pause"}
          </Button>
        )}
      </Actions>
      {notes.length > 0 && <Says text={notes.join(" ")} />}
      <Actions>
        <Button look="minor" icon="budget" onClick={() => navigate(budgetAt(undefined, id))}>
          Open in Budget
        </Button>
        <Button
          look="minor"
          icon="home"
          onClick={() => act(() => run("pin_category", { category: id, pinned: !pinned }))}
        >
          {pinned ? "Take off Home" : "Pin to Home"}
        </Button>
      </Actions>
      {(state === "reached" || isPast) && (
        <Actions apart>
          <Button
            look="danger"
            icon="trash"
            onClick={() => {
              run("set_goal", { category: id, remove: true });
              onClose();
            }}
          >
            Remove the goal
          </Button>
        </Actions>
      )}
      {covering && isOverspent && month && (
        <CategoryPopover
          form={{ kind: "cover", category: id, month: month.month }}
          month={month}
          anchor={() => buttons.current?.querySelector("button") ?? null}
          onClose={() => setCovering(false)}
          onDone={() => act(() => setCovering(false))}
        />
      )}
    </section>
  );
}

/** The form of a goal, in the place of its buttons. */
function ChangeGoal({ goal, target, onClose }: GoalProps & { readonly onClose: () => void }) {
  const { currency } = useSettings();
  const months = useMonths(MONTHS_AHEAD);
  const opened = useOpened();
  const run = useWrite();
  const [amount, setAmount] = useState(target.amount.text);
  const [by, setBy] = useState(target.due ?? undefined);
  const [yearly, setYearly] = useState(target.yearly);
  const isSame = amount === target.amount.text && by === target.due && yearly === target.yearly;
  const input = { category: goal.id, amount, by, yearly };
  const preview = usePreview("set_goal", isSame ? undefined : input);
  useUnsaved(!isSame);

  const save = async () => {
    if (!preview.result) return;
    const sent = run("set_goal", input, { basedOn: opened });
    if (sent.predicted || (await sent).result) onClose();
  };
  return (
    <Drawer
      {...head(goal)}
      title={`Change ${goal.name}`}
      onClose={onClose}
      onSubmit={save}
      foot={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button
            look="main"
            type="submit"
            disabled={!preview.result}
            why={isSame ? "Nothing is changed yet" : undefined}
          >
            Save changes
          </Button>
        </>
      }
    >
      <HowFar goal={goal} target={target} />
      <AmountField label="Goal" value={amount} unit={currency} onChange={setAmount} autoFocus />
      <MonthField label="Due" months={months} value={by} onChange={setBy} />
      <Checkbox label="Every year" checked={yearly} onChange={setYearly} />
      <Says text={preview.result?.effect.notes.join(" ")} problem={preview.problem} />
      <WentIn goal={goal.id} since={target.since} />
    </Drawer>
  );
}

function WentIn({ goal, since }: { readonly goal: number; readonly since: string }) {
  const history = useRead("get_category", { category: goal }).data?.history ?? [];
  const [first] = useMonths(1, since);
  return (
    <Lines
      title="What went in"
      words={first && `since ${first.text}`}
      lines={history.slice(0, MONTHS_BACK).map(({ month, name, assigned }) => ({
        id: month,
        name,
        figure: assigned.text,
      }))}
    />
  );
}
