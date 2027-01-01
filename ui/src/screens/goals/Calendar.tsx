import { type RefObject, useRef } from "react";
import { Chip } from "../../parts/Chip";
import { classes } from "../../parts/classes";
import { ColumnHeading } from "../../parts/GroupHeading";
import { List } from "../../parts/List";
import { Row, RowFigure } from "../../parts/Row";
import type { Amount } from "../../parts/types";
import { useWidth } from "../../parts/useWidth";
import { type CalendarMonth, type CategoryView, type LoanSummary, useRead } from "../../store";

const COLUMNS = "170px minmax(0, 1fr) 100px 92px";
/** The calendar of a window of 1280, until it is measured. */
const WIDTH = 572;
/** The narrowest column with room for the name of its month. */
const MONTH = 27;
/** The width of a letter of the words beside a dot, a little more than the most have. */
const LETTER = 6.6;
/** What the ground of a chip has beside its words. */
const CHIP = 12;
/** From the middle of a dot to the words after it, and to the far end of the ground of those before it. */
const AFTER = 15;
const BEFORE = 22;

interface CalendarProps {
  readonly months: readonly CalendarMonth[];
  readonly goals: readonly CategoryView[];
  readonly payingOff: readonly LoanSummary[];
  readonly owedToYou: readonly LoanSummary[];
  readonly open: number | undefined;
  readonly onOpen: (goal: number) => void;
  /** The arrows went to another goal while one is open. A loan opens on its own screen, so it is not told. */
  readonly onWalk?: (goal: number) => void;
  readonly onLoan: (account: number) => void;
}

/** The months ahead, with a line for each goal that ends in a dot at the month it is due. */
export function Calendar(props: CalendarProps) {
  const { months, goals, payingOff, owedToYou, open, onOpen, onWalk, onLoan } = props;
  const names = useRef<HTMLDivElement>(null);
  const width = useWidth(names, WIDTH);
  const accounts = useRead("get_overview", {}).data?.accounts;
  const balanceOf = (loan: LoanSummary) =>
    accounts?.find((one) => one.id === loan.account.id)?.balance ?? loan.owed;

  return (
    <List label="Goals and loans" onWalk={onWalk && ((id) => onWalk(Number(id)))}>
      <ColumnHeading
        name="Saving for"
        words={goals.length === 1 ? "1 goal" : `${goals.length} goals`}
        columns={COLUMNS}
        span={1}
        heads={[
          { name: "months", drawn: <MonthNames months={months} width={width} names={names} /> },
          { name: "Each month", end: true },
          { name: "Saved", end: true },
        ]}
      />
      {goals.map((goal) => (
        <Goal
          key={goal.id}
          goal={goal}
          months={months}
          width={width}
          selected={goal.id === open}
          onOpen={() => onOpen(goal.id)}
        />
      ))}
      {payingOff.length > 0 && (
        <ColumnHeading
          name="Paying off"
          words={payingOff.length === 1 ? "1 loan" : `${payingOff.length} loans`}
          columns={COLUMNS}
          span={2}
          heads={[
            { name: "Payment", end: true },
            { name: "Owed", end: true },
          ]}
        />
      )}
      {payingOff.map((loan) => (
        <Row
          key={loan.account.id}
          columns={COLUMNS}
          colour={loan.colour ?? "var(--slate)"}
          onOpen={() => onLoan(loan.account.id)}
          label={sentence(
            loan.account.name,
            `${loan.owed.text} owed`,
            loan.owed.milli > 0 && !loan.ends_text && "no date",
            loan.ends_text && `paid off by ${loan.ends_text}`,
            loan.monthly.milli > 0 && `${loan.monthly.text} a month`,
            needed(loan.more_needed),
          )}
        >
          <Name>{loan.account.name}</Name>
          <TimeLine
            months={months}
            width={width}
            due={loan.ends}
            dueText={loan.ends_text ?? (loan.owed.milli > 0 ? "No date" : "Paid off")}
            part={loan.paid}
            whole={loan.original}
            need={needed(loan.more_needed)}
            amountNeeded={loan.more_needed.text}
          />
          <Monthly amount={loan.monthly} />
          <RowFigure tone="debt">{balanceOf(loan).text}</RowFigure>
        </Row>
      ))}
      {owedToYou.length > 0 && (
        <ColumnHeading name="Owed to you" columns={COLUMNS} span={2} heads={[]} />
      )}
      {owedToYou.map((loan) => (
        <Row
          key={loan.account.id}
          columns={COLUMNS}
          onOpen={() => onLoan(loan.account.id)}
          label={sentence(loan.account.name, `${loan.owed.text} owed to you`, loan.who)}
        >
          <Name>{loan.account.name}</Name>
          <div className="goal-line">
            {loan.owed.milli > 0 && (
              <span className="goal-words start">{loan.who || "Somebody"} owes you</span>
            )}
          </div>
          <span />
          <RowFigure tone={loan.owed.milli === 0 ? "zero" : undefined}>{loan.owed.text}</RowFigure>
        </Row>
      ))}
    </List>
  );
}

const sentence = (...parts: readonly (string | false | null | undefined)[]): string =>
  parts.filter(Boolean).join(", ");
const needed = (amount: Amount): string | undefined =>
  amount.milli > 0 ? `${amount.text} more needed` : undefined;

function Name({ children }: { readonly children: string }) {
  return <span className="goal-name">{children}</span>;
}

/** A month that asks for nothing has no figure. */
function Monthly({ amount }: { readonly amount: Amount }) {
  return <span className="goal-monthly">{amount.milli > 0 ? amount.text : ""}</span>;
}

interface MonthNamesProps {
  readonly months: readonly CalendarMonth[];
  readonly width: number;
  readonly names: RefObject<HTMLDivElement | null>;
}

/** January is written as its year. In a narrow window every third month has its name. */
function MonthNames({ months, width, names }: MonthNamesProps) {
  const january = months.findIndex((month) => month.first);
  const isWide = width / months.length >= MONTH;
  return (
    <div ref={names} className="goal-months" aria-hidden="true">
      {months.map(({ month, name, year, first }, index) => (
        <span key={month} className={classes(first && "year")}>
          {first ? year : (isWide || (index - january) % 3 === 0) && name}
        </span>
      ))}
    </div>
  );
}

interface GoalProps {
  readonly goal: CategoryView;
  readonly months: readonly CalendarMonth[];
  readonly width: number;
  readonly selected: boolean;
  readonly onOpen: () => void;
}

const STATES = { paused: "Paused", reached: "Reached" } as const;

function Goal({ goal, months, width, selected, onOpen }: GoalProps) {
  const { name, colour, available, target } = goal;
  if (!target) return null;
  const { state } = target;
  const isPaused = state === "paused";
  const isLate = target.due && months[0] && target.due < months[0].month;
  const need = isPaused ? undefined : needed(target.more_needed);
  const late = isLate && state === "behind" ? `was due ${target.due_text}` : undefined;
  const at = isPaused || state === "reached" ? STATES[state] : undefined;
  return (
    <Row
      id={goal.id}
      columns={COLUMNS}
      colour={colour}
      selected={selected}
      onOpen={onOpen}
      label={sentence(
        name,
        `${available.text} saved`,
        target.text,
        at?.toLowerCase(),
        !isPaused && target.monthly.milli > 0 && `${target.monthly.text} a month`,
        need,
      )}
    >
      <Name>{name}</Name>
      <TimeLine
        months={months}
        width={width}
        due={target.due}
        dueText={target.due_text}
        part={available}
        whole={target.amount}
        need={sentence(need, late) || undefined}
        amountNeeded={need && target.more_needed.text}
        words={at}
      />
      {isPaused ? <span /> : <Monthly amount={target.monthly} />}
      <RowFigure tone={available.milli < 0 ? "bad" : available.milli === 0 ? "zero" : undefined}>
        {available.text}
      </RowFigure>
    </Row>
  );
}

interface TimeLineProps {
  readonly months: readonly CalendarMonth[];
  readonly width: number;
  readonly due?: string | null;
  readonly dueText?: string | null;
  /** What is there of the whole: the filled part of the line. */
  readonly part: Amount;
  readonly whole: Amount;
  /** What it still needs. */
  readonly need?: string;
  /** The amount of it, which is all that is written where there is no room for the words. */
  readonly amountNeeded?: string;
  readonly words?: string;
}

/** About how wide these words are beside a dot. */
const lengthOf = (need = "", words = "") => `${need}${words}`.length * LETTER + (need ? CHIP : 0);

/**
 * Where words go that are this long: after the dot, or before it if they leave the first `kept` of the
 * line to be seen. Nowhere if they fit on neither side.
 */
function sideOf(length: number, dot: number, width: number, kept: number) {
  if (dot + AFTER + length <= width) return "after";
  return dot - BEFORE - length >= kept ? "before" : undefined;
}

/** A line to the month it is due. One that is due later than the calendar goes fades out. */
function TimeLine(props: TimeLineProps) {
  const { months, width, due, dueText, part, whole, need, amountNeeded, words } = props;
  const share = whole.milli > 0 ? Math.min(1, Math.max(0, part.milli / whole.milli)) : 0;
  const fill = <i style={{ width: `${Math.round(share * 100)}%` }} />;
  const at = due
    ? Math.max(0, months.filter(({ month }) => month <= due).length - 1)
    : months.length;
  const isFar = at === months.length || (due ?? "") > (months.at(-1)?.month ?? "");
  const say = (needs: string | undefined) => (
    <>
      {needs && <Chip tone="need">{needs}</Chip>}
      {needs && words && " "}
      {words}
    </>
  );
  if (isFar) {
    const isRoom = lengthOf(need, `${words ?? ""} ${dueText ?? ""}`) <= width * (1 - share);
    return (
      <div className="goal-line">
        <div className="goal-bar far">{fill}</div>
        <span className="goal-words end">
          {say(isRoom ? need : (amountNeeded ?? need))} {dueText}
        </span>
      </div>
    );
  }
  const place = ((at + 0.5) / months.length) * 100;
  const dot = (width * place) / 100;
  const sideFor = (needs: string | undefined, kept: number) =>
    sideOf(lengthOf(needs, words), dot, width, kept);
  // The amount alone may cover the share when it is near the dot, but never more than half of the line.
  const withWords = sideFor(need, dot * share);
  const side =
    withWords ?? sideFor(amountNeeded, dot * share) ?? sideFor(amountNeeded, dot / 2) ?? "end";
  const styles = {
    after: { left: `calc(${place}% + 10px)` },
    before: { right: `calc(${100 - place}% + 6px)` },
    end: undefined,
  };
  return (
    <div className="goal-line">
      <div className="goal-bar" style={{ width: `${place}%` }}>
        {fill}
        <u />
      </div>
      {(need || words) && (
        <span className={classes("goal-words", side !== "after" && side)} style={styles[side]}>
          {say(withWords ? need : amountNeeded)}
        </span>
      )}
    </div>
  );
}
