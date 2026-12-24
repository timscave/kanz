import { type KeyboardEvent, useRef } from "react";
import { classes } from "../../parts/classes";
import { isPlain, moveBy } from "../../parts/roving";
import { type Amount, hue } from "../../parts/types";
import type { SpendingReport } from "../../store";
import { highest, pixels } from "./scale";

/** The keys of a list, lying on its side. */
const ALONG: Readonly<Record<string, string>> = {
  ArrowRight: "ArrowDown",
  ArrowLeft: "ArrowUp",
  Home: "Home",
  End: "End",
};
/** A figure of more letters than this is wider than its column. */
const WIDE = 10;
const REST = "var(--rest)";

interface MonthChartProps {
  readonly report: SpendingReport;
  /** The place of the chosen month. */
  readonly chosen: number;
  readonly onChoose: (month: string) => void;
}

interface Part {
  readonly name: string;
  readonly colour: string;
  readonly spent: Amount;
}

/** What each month is made of: the parts of the strip at the top level, and one part below it. */
function partsOf({ group, columns, total }: SpendingReport, month: number): Part[] {
  const whole = total.months[month];
  if (group) return whole ? [{ name: total.name, colour: total.colour, spent: whole }] : [];
  return (columns[month] ?? []).map(({ of, colour, count, spent }) => ({
    name: of?.name ?? `${count} smaller ${count === 1 ? "group" : "groups"}`,
    colour: colour ?? REST,
    spent,
  }));
}

/**
 * The months as columns, with the average as a dotted line. A click on a column chooses its month.
 * Left, Right, Home and End walk them.
 */
export function MonthChart({ report, chosen, onChoose }: MonthChartProps) {
  const chart = useRef<HTMLDivElement>(null);
  const { total, months, title } = report;
  const columns = months.map((_, index) => partsOf(report, index));
  const sums = columns.map((parts) =>
    parts.reduce((sum, { spent }) => sum + Math.max(0, spent.milli), 0),
  );
  const most = highest([...sums, total.average?.milli ?? 0]);
  const isTight = total.months.some(({ text }) => text.length > WIDE);
  const line = total.average && most > 0 ? pixels(total.average.milli, most) : undefined;

  const onKeyDown = (event: KeyboardEvent) => {
    if (!chart.current || !isPlain(event)) return;
    const buttons = [...chart.current.querySelectorAll<HTMLElement>("button")];
    const at = buttons.indexOf(event.target as HTMLElement);
    const to = moveBy(ALONG[event.key] ?? "", at, buttons.length);
    if (at < 0 || to === undefined) return;
    event.preventDefault();
    buttons[to]?.focus();
  };

  return (
    <>
      {/* biome-ignore lint/a11y/useSemanticElements: a fieldset is for a form */}
      <div
        ref={chart}
        className={classes("chart", isTight && "tight")}
        role="group"
        aria-label={`Months, ${title}`}
        onKeyDown={onKeyDown}
      >
        <div className="chart-columns">
          {months.map(({ month, name, short }, index) => {
            const figure = total.months[index]?.text;
            return (
              <button
                key={month}
                type="button"
                className="month-column"
                aria-pressed={index === chosen}
                aria-label={`${name}, ${figure}`}
                tabIndex={index === chosen ? 0 : -1}
                onClick={() => index !== chosen && onChoose(month)}
              >
                <span className="month-parts">
                  {columns[index]?.map((part) => (
                    <i
                      key={part.name}
                      style={{ ...hue(part.colour), height: pixels(part.spent.milli, most) }}
                    />
                  ))}
                </span>
                <span
                  className="month-figure"
                  style={{ bottom: `calc(var(--base) + ${pixels(sums[index] ?? 0, most)}px)` }}
                >
                  {figure}
                </span>
                <span className="month-name">{short}</span>
              </button>
            );
          })}
        </div>
        {line !== undefined && (
          <div className="chart-average" style={{ bottom: `calc(var(--base) + ${line}px)` }}>
            <span>average</span>
            <b>{total.average?.text}</b>
          </div>
        )}
      </div>
      {!report.group && (
        <div className="report-key">
          {columns.at(-1)?.map(({ name, colour }) => (
            <span key={name}>
              <i style={hue(colour)} />
              {name}
            </span>
          ))}
        </div>
      )}
    </>
  );
}
