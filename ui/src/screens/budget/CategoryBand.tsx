import { type ReactNode, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { spendingAt } from "../../frame/addresses";
import { useKeys } from "../../frame/keys";
import { Actions, Band, BandTitle, Facts, Hint, Lead, Lines } from "../../parts/Band";
import { Button } from "../../parts/Button";
import {
  type CategoryDetail,
  type MonthView,
  type TransactionView,
  useDay,
  usePreview,
  useRead,
  useToday,
  useWrite,
} from "../../store";
import { AssignForm, Leaves, MoveForm, useAssignPreview } from "./forms";

export type FormKind = "assign" | "move";
/** The form that is open in the band. Another object each time it is opened, so it starts again. */
export interface OpenForm {
  readonly kind: FormKind;
  readonly category: number;
  readonly month: string;
}

const COLUMNS = "clamp(250px, 28.2cqi, 292px) minmax(0, 1fr) clamp(210px, 24.62cqi, 256px)";
/** The most the server answers with at once, and more than a category has in a month. */
const LINES = 500;
const MONTHS_BEFORE = 3;

interface CategoryBandProps {
  readonly category: number;
  readonly month: MonthView;
  readonly form: OpenForm | undefined;
  readonly onForm: (kind: FormKind | undefined) => void;
  readonly onClose: () => void;
}

/** A category of the month, open. Nothing when there is no such category. */
export function CategoryBand(props: CategoryBandProps) {
  const { category, month } = props;
  const { data } = useRead("get_category", { category, month: month.month });
  return data ? <OpenCategory {...props} detail={data} /> : null;
}

function OpenCategory(props: CategoryBandProps & { readonly detail: CategoryDetail }) {
  const { month, form, onForm, onClose, detail } = props;
  const { category, overspent } = detail;
  const { id, name, group, assigned, activity, available, target, to_fund, pinned } = category;
  const run = useWrite();
  const buttons = useRef<HTMLDivElement>(null);
  /** The form that was closed last: the focus goes back to its button. */
  const [closed, setClosed] = useState<FormKind>();
  const [typed, setTyped] = useState<{ readonly form: OpenForm; readonly text: string }>();
  const lacks = [overspent, to_fund].find((one) => one.milli > 0)?.text;
  const text = typed && typed.form === form ? typed.text : (lacks ?? "");

  const closeForm = () => {
    setClosed(form?.kind);
    onForm(undefined);
  };
  // Over the band's own: Esc closes the form first.
  useKeys({ close: form ? closeForm : onClose });

  /** Does what a button says. The button may go with it, and then the focus stays in the band. */
  const act = (write: () => void) => {
    flushSync(write);
    if (document.activeElement === document.body) buttons.current?.querySelector("button")?.focus();
  };

  return (
    <Band label={name} columns={COLUMNS} onClose={onClose}>
      <div ref={buttons}>
        <BandTitle
          title={name}
          words={group.name}
          figure={available.text}
          bad={available.milli < 0}
        />
        <Facts
          facts={[
            ["Assigned", assigned.text],
            ["Activity", activity.text],
          ]}
        />
        {target && (
          <Hint>
            Target: {target.text}
            {target.state === "paused" && ", paused"}
          </Hint>
        )}
        {form === undefined && (
          <Actions>
            <Button onClick={() => onForm("assign")} autoFocus={closed === "assign"}>
              Assign
            </Button>
            <Button onClick={() => onForm("move")} autoFocus={closed === "move"}>
              Move money
            </Button>
            <Button
              look="minor"
              icon="home"
              onClick={() => run("pin_category", { category: id, pinned: !pinned })}
            >
              {pinned ? "Take off Home" : "Pin to Home"}
            </Button>
          </Actions>
        )}
        {form?.kind === "assign" && (
          <AssignForm
            category={category}
            month={month}
            text={text}
            onText={(next) => setTyped({ form, text: next })}
            onClose={closeForm}
          />
        )}
      </div>
      {form?.kind === "move" ? (
        <MoveForm category={category} month={month} lacks={lacks} onClose={closeForm} />
      ) : (
        <WhatToDo detail={detail} act={act} onOther={() => onForm("move")}>
          {form && <AssignLeaves category={id} month={month.month} text={text} />}
        </WhatToDo>
      )}
      <MonthLines category={id} month={month} />
    </Band>
  );
}

function AssignLeaves(props: { category: number; month: string; text: string }) {
  return <Leaves of={useAssignPreview(props.category, props.month, props.text)} />;
}

interface SettleProps {
  readonly detail: CategoryDetail;
  /** Does what a button says: the button may go with it. */
  readonly act: (write: () => void) => void;
  /** What an open form would leave, in the place of what happens without it. */
  readonly children?: ReactNode;
}

/** An overspent category: the ones that can cover it, and what happens when nobody does. */
export function Cover(props: SettleProps & { readonly onOther: () => void }) {
  const { detail, act, onOther, children } = props;
  const { category, month, overspent, if_left, cover_from } = detail;
  const run = useWrite();
  const cover = (from: number) => () =>
    act(() => run("cover_overspending", { category: category.id, from, month }));
  return (
    <div>
      <Lead>Cover {overspent.text} from</Lead>
      <Actions>
        {cover_from.map(({ id, name, available }) => (
          <Button key={id} figure={available.text} onClick={cover(id)}>
            {name}
          </Button>
        ))}
        <Button onClick={onOther}>Another category</Button>
      </Actions>
      {children || <Hint>{if_left}</Hint>}
    </div>
  );
}

/** A category whose target needs more this month. */
export function Fund({ detail, act, children }: SettleProps) {
  const { category, month } = detail;
  const { id, to_fund } = category;
  const run = useWrite();
  const input = { categories: [id], month };
  const preview = usePreview("fund_targets", input);
  return (
    <div>
      <Lead need>{to_fund.text} more needed this month</Lead>
      <Actions>
        <Button figure={to_fund.text} onClick={() => act(() => run("fund_targets", input))}>
          Fund this month
        </Button>
      </Actions>
      {children || <Leaves of={preview} />}
    </div>
  );
}

/** The middle of the band: what settles the category, or what it had before when nothing has to. */
function WhatToDo(props: SettleProps & { readonly onOther: () => void }) {
  const { detail, children } = props;
  const { category, month, overspent, history } = detail;
  if (overspent.milli > 0) return <Cover {...props} />;
  if (category.to_fund.milli > 0) return <Fund {...props} />;
  const before = history.filter((one) => one.month < month).slice(0, MONTHS_BEFORE);
  return (
    <div>
      {before.length > 0 && (
        <Lines
          title="Assigned before"
          lines={before.map((one) => ({
            id: one.month,
            name: one.name,
            words: `Activity ${one.activity.text}`,
            figure: one.assigned.text,
          }))}
        />
      )}
      {children}
    </div>
  );
}

function ShortDay({ date }: { readonly date: string }) {
  return useDay(date)?.short;
}

/** The lines of a transaction that count in the category: one that is split may have several. */
const linesIn = (category: number, one: TransactionView) =>
  one.lines
    .filter((line) => line.category?.id === category)
    .map((line, at) => ({
      id: `${one.id} ${at}`,
      name: one.title,
      words: (
        <>
          <ShortDay date={one.date} /> · {one.account.name}
        </>
      ),
      figure: line.amount.text,
      to: spendingAt({ open: one.id }),
    }));

/** The month's transactions in a category, newest first, and how many there are. */
export function useMonthLines(category: number, month: string) {
  const { data, problem } = useRead("find_transactions", { category, month, limit: LINES });
  const count = data?.count;
  const words =
    count === undefined
      ? undefined
      : count === 0
        ? "No transactions"
        : `${count} transaction${count === 1 ? "" : "s"}`;
  const lines = data?.transactions.flatMap((one) => linesIn(category, one)) ?? [];
  return { words, lines, problem };
}

function MonthLines({ category, month }: { readonly category: number; readonly month: MonthView }) {
  const isNow = useToday().startsWith(month.month);
  const { words, lines, problem } = useMonthLines(category, month.month);
  return (
    <div className="month-lines">
      <Lines title={isNow ? "This month" : month.title} words={words} lines={lines} />
      {problem && <Hint>{problem.message}</Hint>}
    </div>
  );
}
