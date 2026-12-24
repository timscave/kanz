import { type ReportsPlace, reportsAt } from "../../frame/addresses";
import { classes } from "../../parts/classes";
import { EmptyState } from "../../parts/EmptyState";
import { ColumnHeading } from "../../parts/GroupHeading";
import { List } from "../../parts/List";
import { Row, RowFigure, RowName } from "../../parts/Row";
import { type IncomeRow, useRead } from "../../store";
import { Figure } from "./Figure";
import { ReportBar } from "./ReportBar";
import { highest, pixels } from "./scale";

const COLUMNS = "minmax(0, 1fr) var(--income-column) var(--income-column) var(--income-column)";
const HEADS = ["Income", "Spent", "Left over"].map((name) => ({ name, end: true }));

/** Income against spending. A month leads to what was spent in it. */
export function Income({ place }: { readonly place: ReportsPlace }) {
  const { last } = place;
  const { data, problem } = useRead("income_report", { last });
  if (!data) {
    return (
      <>
        <ReportBar place={place} report={undefined} />
        <EmptyState sentence={problem.message} />
      </>
    );
  }
  const figure = data.average_left ?? data.months.at(-1)?.left;
  return (
    <>
      <ReportBar place={place} report={data} />
      <div className="report income">
        <List label="Months" className="report-list">
          <ColumnHeading name="Months" columns={COLUMNS} gap={12} span={1} heads={HEADS} />
          {data.months.toReversed().map((row) => (
            <MonthRow key={row.month.month} row={row} last={last} />
          ))}
        </List>
        <div>
          <Figure figure={figure?.text ?? ""}>{data.said}</Figure>
          <IncomeChart months={data.months} title={data.title} />
          <div className="report-key">
            <span>
              <i className="key-income" />
              Income
            </span>
            <span>
              <i className="key-spent" />
              Spending
            </span>
          </div>
        </div>
      </div>
    </>
  );
}

function MonthRow({ row, last }: { readonly row: IncomeRow; readonly last: string | undefined }) {
  const { month, income, spent, left } = row;
  const soFar = month.running ? " so far" : "";
  return (
    <Row
      columns={COLUMNS}
      gap={12}
      to={reportsAt({ month: month.month, last })}
      label={`${month.name}${soFar}, income ${income.text}, spent ${spent.text}, left over ${left.text}`}
    >
      <RowName>
        {month.name}
        {month.running && <span className="report-so-far">so far</span>}
      </RowName>
      <span className="report-figure">{income.text}</span>
      <span className="report-figure">{spent.text}</span>
      <RowFigure tone={left.milli < 0 ? "bad" : undefined}>{left.text}</RowFigure>
    </Row>
  );
}

/** The list beside it has every figure of it, so for a screen reader it is one picture. */
function IncomeChart({
  months,
  title,
}: {
  readonly months: readonly IncomeRow[];
  readonly title: string;
}) {
  const most = highest(months.flatMap(({ income, spent }) => [income.milli, spent.milli]));
  return (
    <div className="chart" role="img" aria-label={`Income and spending, ${title}`}>
      <div className="chart-columns whole">
        {months.map(({ month, income, spent }) => (
          <div key={month.month} className={classes("month-column", "pair")}>
            <i className="pair-income" style={{ height: pixels(income.milli, most) }} />
            <i className="pair-spent" style={{ height: pixels(spent.milli, most) }} />
            <span className="month-name">{month.short}</span>
          </div>
        ))}
      </div>
    </div>
  );
}
