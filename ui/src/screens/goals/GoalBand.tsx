import { type FormEvent, type ReactNode, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { useNavigate } from "react-router";
import { budgetAt } from "../../frame/addresses";
import { useKeys } from "../../frame/keys";
import { Actions, Band, BandTitle, Facts, Hint, Lead, Lines } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { AmountField, Checkbox } from "../../parts/Fields";
import { MONTHS_AHEAD, MonthField } from "../../parts/MonthField";
import { Says } from "../../parts/Says";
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

const COLUMNS = "clamp(250px, 28.85cqi, 300px) minmax(0, 1fr) clamp(210px, 24.05cqi, 250px)";
const MONTHS_BACK = 4;

interface GoalBandProps {
  readonly goal: CategoryView;
  readonly changing: boolean;
  readonly onChange: (changing: boolean) => void;
  readonly onClose: () => void;
}

/** A goal, open: how it gets there, what helps it, and what went in. */
export function GoalBand(props: GoalBandProps) {
  const { goal, changing, onChange, onClose } = props;
  const { target } = goal;
  const [changed, setChanged] = useState(false);
  const closeForm = () => {
    setChanged(true);
    onChange(false);
  };
  // Over the band's own: Esc closes the form first.
  useKeys({ close: changing ? closeForm : onClose });
  if (!target) return null;

  return (
    <Band label={goal.name} columns={COLUMNS} onClose={onClose}>
      <div className="goal-what">
        <BandTitle
          title={goal.name}
          words={goal.group.name}
          figure={goal.available.text}
          bad={goal.available.milli < 0}
        />
        <Facts
          facts={[
            ["Goal", target.amount.text],
            ...(target.to_go ? ([["To go", target.to_go.text]] as const) : []),
          ]}
        />
        {target.outlook && <Hint>{target.outlook}</Hint>}
      </div>
      {changing ? (
        <ChangeForm goal={goal} target={target} onClose={closeForm} />
      ) : (
        <WhatToDo
          goal={goal}
          target={target}
          changed={changed}
          onChange={() => onChange(true)}
          onClose={onClose}
        />
      )}
      <WentIn goal={goal.id} since={target.since} />
    </Band>
  );
}

interface WhatToDoProps {
  readonly goal: CategoryView;
  readonly target: TargetView;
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
  const buttons = useRef<HTMLDivElement>(null);
  const fund = to_fund.milli > 0 ? { categories: [id] } : undefined;
  const funding = usePreview("fund_targets", fund);
  const notes = funding.result?.effect.notes ?? [];
  const thisMonth = useToday().slice(0, 7);
  const isPast = target.due ? target.due < thisMonth : false;

  /** Does what a button says. The button may go with it, and then the focus stays in the band. */
  const act = (write: () => void) => {
    flushSync(write);
    if (document.activeElement === document.body) buttons.current?.querySelector("button")?.focus();
  };

  let lead: ReactNode;
  if (available.milli < 0) lead = <Lead need>It is overspent. Cover it on Budget first.</Lead>;
  else if (fund) lead = <Lead need>{to_fund.text} more needed this month</Lead>;
  else if (state === "on_track") lead = <Lead>Nothing more is needed this month</Lead>;

  return (
    <div ref={buttons}>
      {lead}
      <Actions>
        {fund && (
          <Button
            figure={to_fund.text}
            disabled={funding.problem !== undefined}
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
      {(funding.problem || notes.length > 0) && (
        <Says text={notes.join(" ")} problem={funding.problem} />
      )}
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
    </div>
  );
}

interface ChangeFormProps {
  readonly goal: CategoryView;
  readonly target: TargetView;
  readonly onClose: () => void;
}

function ChangeForm({ goal, target, onClose }: ChangeFormProps) {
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

  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (!preview.result) return;
    const sent = run("set_goal", input, { basedOn: opened });
    if (sent.predicted || (await sent).result) onClose();
  };
  return (
    <form className="goal-form" onSubmit={save}>
      <Lead>Change the goal</Lead>
      <Actions>
        <AmountField
          look="line"
          label="Goal"
          value={amount}
          unit={currency}
          onChange={setAmount}
          autoFocus
        />
        <Lead>by</Lead>
        <MonthField label="Due" months={months} value={by} onChange={setBy} />
      </Actions>
      <div className="goal-says">
        <Says text={preview.result?.effect.notes.join(" ")} problem={preview.problem} />
        <Checkbox label="Every year" checked={yearly} onChange={setYearly} />
      </div>
      <Actions>
        <Button
          look="main"
          type="submit"
          disabled={!preview.result}
          why={isSame ? "Nothing is changed yet" : undefined}
        >
          Save changes
        </Button>
        <Button onClick={onClose}>Cancel</Button>
      </Actions>
    </form>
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
