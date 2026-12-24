import { useNavigate } from "react-router";
import { type ReportsPlace, reportsAt } from "../../frame/addresses";
import { Bar, Filters } from "../../parts/Bar";
import { Select } from "../../parts/Select";
import type { IncomeReport, SpendingReport } from "../../store";

const TABS = [
  { id: "spending", name: "Spending" },
  { id: "income", name: "Income and spending" },
] as const;

interface ReportBarProps {
  readonly place: ReportsPlace;
  /** Nothing when there is no report at this address. */
  readonly report: SpendingReport | IncomeReport | undefined;
}

/** The two tabs, and the months that are shown. */
export function ReportBar({ place, report }: ReportBarProps) {
  const navigate = useNavigate();
  const { show, last } = place;
  return (
    <Bar
      actions={
        report && (
          <Select
            look="bar"
            label="Months shown"
            options={periodsOf(report)}
            value={lastOf(report)}
            onChange={(id) =>
              id !== lastOf(report) &&
              navigate(reportsAt({ ...place, month: undefined, last: String(id) }))
            }
          />
        )
      }
    >
      <Filters
        label="Report"
        options={TABS}
        value={show ?? "spending"}
        onChange={(id) =>
          navigate(reportsAt({ show: id === "income" ? "income" : undefined, last }))
        }
      />
    </Bar>
  );
}

function lastOf({ months }: SpendingReport | IncomeReport): string {
  const last = months.at(-1);
  if (!last) return "";
  return typeof last.month === "string" ? last.month : last.month.month;
}

/** The periods to choose from. An address can name one that is not among them. */
function periodsOf(report: SpendingReport | IncomeReport) {
  const last = lastOf(report);
  const periods = report.periods.map((one) => ({ id: one.last, name: one.title }));
  return periods.some(({ id }) => id === last)
    ? periods
    : [{ id: last, name: report.title }, ...periods];
}
