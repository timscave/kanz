import { useMemo } from "react";
import { useSearchParams } from "react-router";
import type { ReportsPlace } from "../../frame/addresses";
import { Page, PageHeader } from "../../frame/Page";
import { Income } from "./Income";
import { Spending } from "./Spending";
import "./Reports.css";

const numberIn = (text: string | null): number | undefined =>
  text && /^\d+$/.test(text) ? Number(text) : undefined;

/** Where one is in the explorer, as the address has it. */
function usePlace(): ReportsPlace {
  const [fields] = useSearchParams();
  return useMemo(
    () => ({
      show: fields.get("show") === "income" ? "income" : undefined,
      group: numberIn(fields.get("group")),
      category: numberIn(fields.get("category")),
      month: fields.get("month") ?? undefined,
      last: fields.get("last") ?? undefined,
    }),
    [fields],
  );
}

export function Reports() {
  const place = usePlace();
  return (
    <Page>
      <PageHeader title="Reports" />
      {place.show === "income" ? <Income place={place} /> : <Spending place={place} />}
    </Page>
  );
}
