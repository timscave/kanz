import { useCallback, useRef } from "react";
import { flushSync } from "react-dom";
import { useNavigate } from "react-router";
import { homeAt } from "../../frame/addresses";
import { Page, PageHeader } from "../../frame/Page";
import { EmptyState } from "../../parts/EmptyState";
import { type Overview, useRead } from "../../store";
import { MonthStrip } from "../budget/MonthStrip";
import { LatestChanges } from "./LatestChanges";
import { ThingsToDo } from "./ThingsToDo";
import { ToSettle } from "./ToSettle";
import { type Thing, thingsOf, useChosen } from "./things";
import "./Home.css";

/** Today: what the month has, what waits for a person, and the place to settle it. */
export function Home() {
  const { data } = useRead("get_overview", {});
  return data ? <Today view={data} /> : null;
}

function Today({ view }: { readonly view: Overview }) {
  const { title, month, ready_to_assign, to_do } = view;
  const strip = useRead("get_month", { month }).data;
  const navigate = useNavigate();
  const things = thingsOf(to_do);
  const chosen = useChosen(things);
  const pane = useRef<HTMLDivElement>(null);
  const onChoose = useCallback(({ key }: Thing) => navigate(homeAt(key)), [navigate]);

  /** Settles what is open. The next one takes its place, and the focus stays beside the list. */
  const settle = (write: () => void) => {
    flushSync(write);
    if (document.activeElement === document.body) pane.current?.focus({ preventScroll: true });
  };

  return (
    <Page>
      <PageHeader
        title={title}
        figures={[
          {
            value: ready_to_assign.text,
            words: "ready to assign",
            tone: ready_to_assign.milli < 0 ? "need" : "ready",
          },
          { value: String(to_do.count), words: "to do" },
        ]}
      />
      {strip && <MonthStrip month={strip} />}
      <div className="home">
        <ThingsToDo things={things} chosen={chosen} view={view} onChoose={onChoose} />
        <div className="home-pane">
          <section ref={pane} tabIndex={-1} aria-label={chosen?.name ?? "Nothing to do"}>
            {chosen ? (
              <ToSettle key={chosen.key} thing={chosen} month={month} settle={settle} />
            ) : (
              <EmptyState sentence="Nothing waits for you." />
            )}
          </section>
          <LatestChanges />
        </div>
      </div>
    </Page>
  );
}
