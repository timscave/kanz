import { flushSync } from "react-dom";
import { spendingAt } from "../../frame/addresses";
import { Button } from "../../parts/Button";
import { Actions, Facts, Hint, Lead, Lines } from "../../parts/Details";
import { Drawer } from "../../parts/Drawer";
import { Says } from "../../parts/Says";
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
import type { FormKind } from "./forms";

/** The most the server answers with at once, and more than a category has in a month. */
const LINES = 500;
const MONTHS_BEFORE = 3;

interface CategoryDrawerProps {
  readonly detail: CategoryDetail;
  readonly month: MonthView;
  /** The arrows opened it, and go on in the list. */
  readonly beside: boolean;
  readonly onForm: (kind: FormKind) => void;
  /** A button did what it was for and went away with it, and the focus has to go somewhere. */
  readonly onSettled: () => void;
  readonly onClose: () => void;
}

/** A category of the month, open. */
export function CategoryDrawer(props: CategoryDrawerProps) {
  const { detail, month, beside, onForm, onSettled, onClose } = props;
  const { id, name, group, assigned, activity, available, target, pinned } = detail.category;
  const run = useWrite();
  const act = (write: () => void) => {
    flushSync(write);
    if (document.activeElement === document.body) onSettled();
  };
  return (
    <Drawer
      title={name}
      words={group.name}
      figure={available.text}
      tone={available.milli < 0 ? "bad" : undefined}
      beside={beside}
      onClose={onClose}
    >
      <section>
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
        <Actions>
          <Button onClick={() => onForm("assign")}>Assign</Button>
          <Button onClick={() => onForm("move")}>Move money</Button>
          <Button
            look="minor"
            icon="home"
            onClick={() => run("pin_category", { category: id, pinned: !pinned })}
          >
            {pinned ? "Take off Home" : "Pin to Home"}
          </Button>
        </Actions>
      </section>
      <WhatToDo detail={detail} act={act} onOther={() => onForm("cover")} />
      <MonthLines category={id} month={month} />
    </Drawer>
  );
}

interface SettleProps {
  readonly detail: CategoryDetail;
  /** Does what a button says: the button may go with it. */
  readonly act: (write: () => void) => void;
}

/** An overspent category: the ones that can cover it. */
export function Cover(props: SettleProps & { readonly onOther: () => void }) {
  const { detail, act, onOther } = props;
  const { category, month, overspent, cover_from } = detail;
  const run = useWrite();
  const cover = (from: number) => () =>
    act(() => run("cover_overspending", { category: category.id, from, month }));
  return (
    <div className="settles">
      <Lead>Cover {overspent.text} from</Lead>
      <Actions>
        {cover_from.map(({ id, name, available }) => (
          <Button key={id} figure={available.text} onClick={cover(id)}>
            {name}
          </Button>
        ))}
        <Button onClick={onOther}>Another category</Button>
      </Actions>
    </div>
  );
}

/** A category whose target needs more this month. */
export function Fund({ detail, act }: SettleProps) {
  const { category, month } = detail;
  const { id, to_fund } = category;
  const run = useWrite();
  const input = { categories: [id], month };
  const { result, problem } = usePreview("fund_targets", input);
  const notes = result?.effect.notes ?? [];
  return (
    <div className="settles">
      <Actions>
        <Button
          figure={to_fund.text}
          disabled={problem !== undefined}
          why={problem?.message}
          onClick={() => act(() => run("fund_targets", input))}
        >
          Fund this month
        </Button>
      </Actions>
      {notes.length > 0 && <Says text={notes.join(" ")} />}
    </div>
  );
}

/** What settles the category, or what it had before when nothing has to. */
function WhatToDo(props: SettleProps & { readonly onOther: () => void }) {
  const { detail } = props;
  const { category, month, overspent, history } = detail;
  if (overspent.milli > 0) return <Cover {...props} />;
  if (category.to_fund.milli > 0) return <Fund {...props} />;
  const before = history.filter((one) => one.month < month).slice(0, MONTHS_BEFORE);
  if (before.length === 0) return null;
  return (
    <Lines
      title="Assigned before"
      lines={before.map((one) => ({
        id: one.month,
        name: one.name,
        words: `Activity ${one.activity.text}`,
        figure: one.assigned.text,
      }))}
    />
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
    <section>
      <Lines title={isNow ? "This month" : month.title} words={words} lines={lines} />
      {problem && <Hint>{problem.message}</Hint>}
    </section>
  );
}
