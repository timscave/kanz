import { useRef } from "react";
import { hue } from "../../parts/types";
import { useWidth } from "../../parts/useWidth";
import {
  type Amount,
  type CalendarMonth,
  type LoanPlan,
  type LoanPoint,
  type LoanSummary,
  useMonths,
} from "../../store";

const WIDTH = 976;
const HEIGHT = 212;
/** The first and the last point stand off the edges by the size of their dots. */
const EDGE = 4;
const TOP = 44;
const GROUND = 184;
/** How far along a line its words are. */
const WORDS_AT = 0.42;
/** The room the words of a line, the name of a month and a year take. */
const WORDS = 155;
const MONTH = 62;
const YEAR = 42;
const YEAR_STEPS = [1, 2, 5, 10, 25];

interface ChartProps {
  readonly loan: LoanSummary;
  readonly history: readonly LoanPoint[];
  readonly plan?: LoanPlan | null;
  /** The plan with more paid each month, and how much more. */
  readonly other?: LoanPlan;
  readonly otherWords?: string;
}

/** The balance month by month: what it was, how the plan goes on, and what paying more would do. */
export function Chart(props: ChartProps) {
  const first = props.history[0];
  return first ? <Drawn {...props} first={first} /> : null;
}

function Drawn(props: ChartProps & { readonly first: LoanPoint }) {
  const { loan, history, plan, other, otherWords, first } = props;
  const frame = useRef<HTMLDivElement>(null);
  const width = useWidth(frame, WIDTH);
  const now = history.at(-1) ?? first;
  const ahead = plan?.points ?? [];
  const instead = other?.points ?? [];
  // One more than there can be: a plan that starts this month has a point beside today's.
  const months = useMonths(history.length + Math.max(ahead.length, instead.length), first.month);
  const place = new Map(months.map(({ month }, index) => [month, index]));
  const at = ({ month }: LoanPoint) => place.get(month) ?? 0;
  const last = Math.max(
    1,
    ...[now, ahead.at(-1), instead.at(-1)].map((one) => (one ? at(one) : 0)),
  );
  const most = Math.max(1, ...[...history, ...ahead, ...instead].map(({ owed }) => owed.milli));

  const x = (index: number) => EDGE + (index * (width - 2 * EDGE)) / last;
  const y = (owed: Amount) => GROUND - (Math.max(0, owed.milli) / most) * (GROUND - TOP);
  const line = (points: readonly LoanPoint[]) =>
    points.map((point) => `${x(at(point)).toFixed(1)},${y(point.owed).toFixed(1)}`).join(" ");

  const today = { x: x(at(now)), y: y(now.owed) };
  const end = plan?.never ? undefined : ahead.at(-1);
  const otherEnd = other?.never ? undefined : instead.at(-1);
  const endX = end && x(at(end));
  const otherX = otherEnd && x(at(otherEnd));
  const otherName = otherX === undefined ? undefined : nameAround(otherX, width);
  const endName = endX === undefined ? undefined : nameAround(endX, width);
  // Two ends that are close have one name, of the plan that is tried. The other is in the figures.
  const isEndNamed = endName && !(otherName && overlap(endName, otherName));
  const taken = [isEndNamed ? endName : undefined, otherName].filter((one) => one !== undefined);
  const nameOf = (point: LoanPoint) => months[at(point)]?.text;

  const planWords = wordsAt([now, ...ahead]);
  const otherAt = wordsAt([now, ...instead]);
  const isStart = first.owed.milli === loan.original.milli;
  const isTodayApart = today.x > 180 || today.y > TOP + 30;

  return (
    <div ref={frame} className="loan-chart" style={hue(loan.colour ?? "var(--slate)")}>
      <svg
        width={width}
        height={HEIGHT}
        viewBox={`0 0 ${width} ${HEIGHT}`}
        role="img"
        aria-label={`The balance of the loan from ${nameOf(first)} to ${nameOf(end ?? now)}`}
      >
        <line className="ground" x1={0} x2={width} y1={GROUND} y2={GROUND} />
        <Years months={months.slice(0, last + 1)} x={x} width={width} taken={taken} />
        <line className="today" x1={today.x} x2={today.x} y1={TOP - 8} y2={GROUND} />
        <polyline className="was" points={line(history)} />
        {ahead.length > 0 && <polyline className="plan" points={line([now, ...ahead])} />}
        {instead.length > 0 && <polyline className="other" points={line([now, ...instead])} />}
        <circle cx={x(0)} cy={y(first.owed)} r={4.5} />
        {end && <circle cx={endX} cy={y(end.owed)} r={4.5} />}
        {otherEnd && <circle className="other-end" cx={otherX} cy={y(otherEnd.owed)} r={4.5} />}
        <circle className="now" cx={today.x} cy={today.y} r={5.5} />
        <text x={0} y={30}>
          <tspan className="figure">{first.owed.text}</tspan>
          {` ${isStart ? "borrowed" : "owed"} ${nameOf(first)}`}
        </text>
        {isTodayApart && <TodayWords x={today.x} y={today.y} width={width} owed={now.owed.text} />}
        {end && isEndNamed && <EndName x={endX} width={width} name={nameOf(end)} />}
        {otherEnd && <EndName x={otherX} width={width} name={nameOf(otherEnd)} isOther />}
        {planWords && x(at(planWords)) + WORDS < width && (
          <text x={x(at(planWords))} y={y(planWords.owed) - 9}>
            at {plan?.payment.text} a month
          </text>
        )}
        {otherAt && otherWords && x(at(otherAt)) - WORDS > today.x - WORDS / 5 && (
          <text
            className="other-words"
            x={x(at(otherAt))}
            y={y(otherAt.owed) + 18}
            textAnchor="end"
          >
            {otherWords}
          </text>
        )}
      </svg>
      <Table months={months} points={[...history, ...ahead]} now={now} />
    </div>
  );
}

/** From where to where the name of a month is, in pixels. */
type Room = readonly [from: number, to: number];

/** Centred under its point, or up to the edge when the point is there. */
const nameAround = (x: number, width: number): Room =>
  x > width - MONTH / 2 ? [width - MONTH, width] : [x - MONTH / 2, x + MONTH / 2];
const overlap = (one: Room, two: Room): boolean => one[0] < two[1] && two[0] < one[1];

/** The point the words of a line stand by. Nothing for a line that is too short for them. */
const wordsAt = (points: readonly LoanPoint[]): LoanPoint | undefined =>
  points.length > 6 ? points[Math.ceil((points.length - 1) * WORDS_AT)] : undefined;

interface YearsProps {
  readonly months: readonly CalendarMonth[];
  readonly x: (index: number) => number;
  readonly width: number;
  /** Where the name of an end is, which no year may touch. */
  readonly taken: readonly Room[];
}

function Years({ months, x, width, taken }: YearsProps) {
  const years = months.flatMap(({ first, year }, index) => (first ? [{ year, at: x(index) }] : []));
  const wide = x(12) - x(0);
  const step = YEAR_STEPS.find((one) => one * wide >= YEAR) ?? 50;
  const isFree = (at: number) =>
    at > YEAR / 2 &&
    at < width - YEAR / 2 &&
    !taken.some((one) => overlap(one, [at - YEAR / 2, at + YEAR / 2]));
  return years
    .filter(({ year }) => year % step === 0)
    .map(({ year, at }) => (
      <g key={year}>
        <line className="tick" x1={at} x2={at} y1={GROUND} y2={GROUND + 5} />
        {isFree(at) && (
          <text x={at} y={HEIGHT - 6} textAnchor="middle">
            {year}
          </text>
        )}
      </g>
    ));
}

interface TodayWordsProps {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly owed: string;
}

/** Above the line on its right, and under it on its left when it is near the end. */
function TodayWords({ x, y, width, owed }: TodayWordsProps) {
  const fits = x + WORDS < width;
  return (
    <text
      x={fits ? x + 12 : x - 12}
      y={fits ? y - 8 : Math.min(y + 20, GROUND - 6)}
      textAnchor={fits ? "start" : "end"}
    >
      <tspan className="figure">{owed}</tspan> today
    </text>
  );
}

interface EndNameProps {
  readonly x: number | undefined;
  readonly width: number;
  readonly name: string | undefined;
  readonly isOther?: boolean;
}

function EndName({ x = 0, width, name, isOther }: EndNameProps) {
  const isEdge = x > width - MONTH / 2;
  return (
    <text
      className={isOther ? "other-words" : "figure"}
      x={isEdge ? width : x}
      y={HEIGHT - 6}
      textAnchor={isEdge ? "end" : "middle"}
    >
      {name}
    </text>
  );
}

interface TableProps {
  readonly months: readonly CalendarMonth[];
  readonly points: readonly LoanPoint[];
  readonly now: LoanPoint;
}

/** The same for a screen reader: the start, every January, today and the end. */
function Table({ months, points, now }: TableProps) {
  const names = new Map(months.map((month) => [month.month, month]));
  const told = points.filter(
    (point, index) =>
      index === 0 || index === points.length - 1 || point === now || names.get(point.month)?.first,
  );
  return (
    <table className="unseen">
      <caption>What is owed at the end of a month</caption>
      <tbody>
        {told.map((point) => (
          <tr key={`${point.month} ${point.owed.milli}`}>
            <th scope="row">
              {names.get(point.month)?.text}
              {point === now && ", today"}
            </th>
            <td>{point.owed.text}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
