import { type RefObject, useLayoutEffect, useMemo, useRef } from "react";
import { Link, useNavigate } from "react-router";
import { budgetAt, type ReportsPlace, reportsAt, spendingAt } from "../../frame/addresses";
import { LinkButton } from "../../parts/Button";
import { classes } from "../../parts/classes";
import { EmptyState } from "../../parts/EmptyState";
import { ColumnHeading, GroupHeading } from "../../parts/GroupHeading";
import { Icon } from "../../parts/Icon";
import { List } from "../../parts/List";
import { Row, RowName } from "../../parts/Row";
import { rowsIn } from "../../parts/roving";
import { Square } from "../../parts/Square";
import { hue } from "../../parts/types";
import { VirtualList } from "../../parts/VirtualList";
import {
  type MonthName,
  type Reference,
  type SpendingReport,
  type SpendingRow,
  useLines,
  useRead,
} from "../../store";
import { Figure } from "./Figure";
import { MonthChart } from "./MonthChart";
import { ReportBar } from "./ReportBar";
import { highest } from "./scale";
import { EntryRow, keyOfEntry, useAccountRow, useEntries } from "./Transactions";

const COLUMNS = "minmax(0, 1fr) 58px var(--report-average) var(--report-month)";
const GAP = 12;
/** How many of a group's latest transactions are under its categories. */
const LATEST = 7;

/** The explorer: groups, a group's categories, a category's transactions. */
export function Spending({ place }: { readonly place: ReportsPlace }) {
  const navigate = useNavigate();
  const { group, category, last } = place;
  const { data: report, problem } = useRead(
    "spending_report",
    category !== undefined ? { category, last } : { group, last },
  );
  const level = useRef<HTMLDivElement>(null);
  useFocusAcrossLevels(level, place, report);

  if (!report) {
    return (
      <>
        <ReportBar place={place} report={undefined} />
        <EmptyState
          sentence={problem.message}
          action={{ name: "Show all spending", onClick: () => navigate(reportsAt()) }}
        />
      </>
    );
  }

  const found = report.months.findIndex(({ month }) => month === place.month);
  const chosen = found < 0 ? report.months.length - 1 : found;
  const month = report.months[chosen];
  if (!month) return null;
  const { total } = report;
  const isEmpty = !report.category && report.rows.length === 0;
  return (
    <>
      <ReportBar place={place} report={report} />
      <div ref={level}>
        <Crumbs report={report} place={place} />
        {isEmpty ? (
          <EmptyState
            sentence={
              report.group
                ? `There are no categories in ${report.group.name} yet.`
                : "There are no categories yet, so there is no spending to show."
            }
            action={{ name: "Open Budget", onClick: () => navigate(budgetAt()) }}
          />
        ) : (
          <div className="report">
            <div className="report-list">
              {report.category ? (
                <CategoryTransactions category={report.category} month={month} />
              ) : (
                <Rows report={report} chosen={chosen} month={month} place={place} />
              )}
            </div>
            <div>
              <Figure figure={total.months[chosen]?.text ?? ""}>
                {report.said[chosen]}
                {total.average && (
                  <>
                    {" "}
                    The average month is <b>{total.average.text}</b>.
                  </>
                )}
              </Figure>
              <MonthChart
                report={report}
                chosen={chosen}
                onChoose={(month) => navigate(reportsAt({ ...place, month }))}
              />
              <Table report={report} />
            </div>
          </div>
        )}
      </div>
    </>
  );
}

/**
 * Another level takes away the row or the crumb that was used. Up, the focus goes to the row one came
 * from. Down, it goes to the name of the new level.
 */
function useFocusAcrossLevels(
  level: RefObject<HTMLDivElement | null>,
  { month, last }: ReportsPlace,
  report: SpendingReport | undefined,
) {
  const group = report?.group?.id;
  const category = report?.category?.id;
  const before = useRef({ group, category });
  useLayoutEffect(() => {
    const from = before.current;
    if (!report || (from.group === group && from.category === category)) return;
    before.current = { group, category };
    if (!level.current || document.activeElement !== document.body) return;
    const back = [{ category: from.category }, { group: from.group }].map((one) =>
      reportsAt({ ...one, month, last }),
    );
    const row = rowsIn(level.current).find((one) =>
      back.some((at) => one.getAttribute("href")?.endsWith(at)),
    );
    (row ?? level.current.querySelector<HTMLElement>("[aria-current='page']"))?.focus();
  });
}

function Crumbs({
  report,
  place: { month, last },
}: {
  readonly report: SpendingReport;
  readonly place: ReportsPlace;
}) {
  const { group, category } = report;
  const above = [{ name: "All spending", at: reportsAt({ month, last }) }];
  if (group && category) {
    above.push({ name: group.name, at: reportsAt({ group: group.id, month, last }) });
  }
  return (
    <nav className="crumbs" aria-label="Level">
      {group &&
        above.map(({ name, at }) => (
          <span key={at} className="crumb">
            <Link to={at}>{name}</Link>
            <Icon name="chevR" size={13} />
          </span>
        ))}
      <b aria-current="page" tabIndex={-1}>
        {(category ?? group)?.name ?? "All spending"}
      </b>
    </nav>
  );
}

interface RowsProps {
  readonly report: SpendingReport;
  readonly chosen: number;
  readonly month: MonthName;
  readonly place: ReportsPlace;
}

/** The groups, or a group's categories with its latest transactions under them. */
function Rows({ report, chosen, month, place }: RowsProps) {
  const { group, rows, months } = report;
  const ends = [months[0], months.at(-1)].map((one) => one?.short);
  const at = ({ id }: SpendingRow) =>
    reportsAt({
      ...(group ? { category: id } : { group: id }),
      month: place.month,
      last: place.last,
    });
  return (
    <List label={group ? `Categories in ${group.name}` : "Groups"}>
      <ColumnHeading
        name={group ? "Categories" : "Groups"}
        words={String(rows.length)}
        columns={COLUMNS}
        gap={GAP}
        span={1}
        heads={[
          { name: ends.join(" to ") },
          { name: "Average", end: true },
          { name: month.name, end: true },
        ]}
      />
      {rows.map((row) => (
        <SpentRow
          key={row.id}
          row={row}
          chosen={chosen}
          month={month}
          to={at(row)}
          square={!group}
        />
      ))}
      {group && <Latest group={group} rows={rows} month={month} />}
    </List>
  );
}

interface SpentRowProps {
  readonly row: SpendingRow;
  readonly chosen: number;
  readonly month: MonthName;
  readonly to: string;
  /** Before the name of a group. The categories of one group need none. */
  readonly square: boolean;
}

function SpentRow({ row, chosen, month, to, square }: SpentRowProps) {
  const { name, colour, months, average } = row;
  const spent = months[chosen];
  const words = [
    name,
    `${spent?.text} in ${month.name}`,
    average && `${average.text} in an average month`,
  ];
  return (
    <Row
      columns={COLUMNS}
      gap={GAP}
      colour={colour}
      to={to}
      label={words.filter(Boolean).join(", ")}
    >
      <RowName>
        {square && <Square colour={colour} />}
        <span className={classes("report-name", !spent?.milli && "nothing")}>{name}</span>
      </RowName>
      <Sparkline row={row} chosen={chosen} />
      <span className="report-figure">{average?.text}</span>
      <span className={classes("report-spent", !spent?.milli && "nothing")}>{spent?.text}</span>
    </Row>
  );
}

const SPARK = 18;

/** The months of one row, each against the highest of them. */
function Sparkline({ row, chosen }: { readonly row: SpendingRow; readonly chosen: number }) {
  const amounts = row.months.map(({ milli }) => milli);
  const most = highest(amounts);
  const height = (milli: number) =>
    most > 0 ? Math.round((Math.max(0, milli) / most) * SPARK) : 0;
  return (
    <span className="sparkline" style={hue(row.colour)}>
      {amounts.map((milli, index) => (
        <i
          // biome-ignore lint/suspicious/noArrayIndexKey: a month is known by its place
          key={index}
          className={classes(index === chosen && "chosen")}
          style={{ height: height(milli) }}
        />
      ))}
    </span>
  );
}

function Latest({
  group,
  rows,
  month,
}: {
  readonly group: Reference;
  readonly rows: readonly SpendingRow[];
  readonly month: MonthName;
}) {
  const { data, problem } = useRead("find_transactions", {
    group: group.id,
    month: month.month,
    limit: LATEST,
  });
  const categories = useMemo(() => new Set(rows.map(({ id }) => id)), [rows]);
  const entries = useEntries(data?.transactions ?? NONE, categories).slice(0, LATEST);
  return (
    <>
      <GroupHeading name={`Latest in ${group.name}`} />
      {entries.map((entry) => (
        <EntryRow key={entry.key} entry={entry} place="category" />
      ))}
      {data && entries.length === 0 && <NoTransactions month={month} />}
      {problem && <EmptyState sentence={problem.message} />}
      <Link className="report-link" to={spendingAt({ group: group.id, month: month.month })}>
        All of {group.name} in Spending
      </Link>
    </>
  );
}
const NONE: readonly never[] = [];

const NoTransactions = ({ month }: { readonly month: MonthName }) => (
  <EmptyState sentence={`There are no transactions in ${month.name}.`} />
);

function CategoryTransactions({
  category,
  month,
}: {
  readonly category: Reference;
  readonly month: MonthName;
}) {
  const { data, problem, lines, more } = useLines("find_transactions", {
    category: category.id,
    month: month.month,
  });
  const categories = useMemo(() => new Set([category.id]), [category.id]);
  const entries = useEntries(lines, categories);
  const row = useAccountRow();
  const count = data?.count;
  return (
    <>
      <GroupHeading
        name={month.name}
        words={count === undefined ? undefined : `${count} transaction${count === 1 ? "" : "s"}`}
        action={
          <LinkButton icon="budget" to={budgetAt(month.month, category.id)}>
            Open in Budget
          </LinkButton>
        }
      />
      {count === 0 && <NoTransactions month={month} />}
      {problem && <EmptyState sentence={problem.message} />}
      <VirtualList
        label={`${category.name} in ${month.name}`}
        items={entries}
        keyOf={keyOfEntry}
        row={row}
        onEnd={more}
      />
    </>
  );
}

/** What the columns and the small bars show, as text for a screen reader. */
function Table({ report }: { readonly report: SpendingReport }) {
  const { title, months, rows, total } = report;
  return (
    <div className="unseen">
      <table>
        <caption>Spent in each month, {title}</caption>
        <thead>
          <tr>
            <td />
            {months.map(({ month, name }) => (
              <th key={month} scope="col">
                {name}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {[...rows, { ...total, id: 0 }].map((row) => (
            <tr key={row.id}>
              <th scope="row">{row.name}</th>
              {row.months.map(({ text }, index) => (
                <td key={months[index]?.month}>{text}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
