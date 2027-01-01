import { useState } from "react";
import { useNavigate } from "react-router";
import { accountAt } from "../../frame/addresses";
import { Page, PageHeader } from "../../frame/Page";
import { Bar, Filters } from "../../parts/Bar";
import { Button } from "../../parts/Button";
import { EmptyState } from "../../parts/EmptyState";
import type { HeaderFigure } from "../../parts/Header";
import type { Goals as GoalsAnswer } from "../../store";
import { useMonths, useRead, useWrite } from "../../store";
import { NEW, type Show, useGoalsAddress } from "./address";
import { Calendar } from "./Calendar";
import { GoalDrawer } from "./GoalDrawer";
import "./Goals.css";
import { NewGoal } from "./NewGoal";

const MONTHS = 13;

export function Goals() {
  const { data, problem } = useRead("list_goals", {});
  if (problem) {
    return (
      <Page>
        <PageHeader title="Goals" />
        <EmptyState sentence={problem.message} />
      </Page>
    );
  }
  return <GoalsPage goals={data} />;
}

function GoalsPage({ goals: all }: { readonly goals: GoalsAnswer }) {
  const { show, open, change, go } = useGoalsAddress();
  const navigate = useNavigate();
  const run = useWrite();
  const months = useMonths(MONTHS);
  /** The arrows opened the goal, and go on in the calendar. */
  const [beside, setBeside] = useState(false);

  const isNeeded = show === "needed";
  const lacking = all.goals.filter(({ target }) => target && target.more_needed.milli > 0);
  const loansLacking = all.paying_off.filter((loan) => loan.more_needed.milli > 0);
  const goals = isNeeded ? lacking : all.goals;
  const payingOff = isNeeded ? loansLacking : all.paying_off;
  const owedToYou = isNeeded ? [] : all.owed_to_you;
  const isEmpty = goals.length + payingOff.length + owedToYou.length === 0;
  const opened = all.goals.find((goal) => goal.id === open);

  // In the order they are due, so that what there is goes to the soonest.
  const toFund = [
    ...lacking.map((goal) => goal.id),
    ...loansLacking.flatMap((loan) => loan.category?.id ?? []),
  ];
  const close = () => go({ open: undefined });

  const walk = (id: number) => {
    setBeside(true);
    go({ open: id }, "follow");
  };

  return (
    <Page
      drawer={
        opened && (
          <GoalDrawer
            key={opened.id}
            goal={opened}
            beside={beside}
            changing={change ?? false}
            onChange={(changing) => go({ change: changing })}
            onClose={close}
          />
        )
      }
    >
      <PageHeader title="Goals" figures={figures(all)} />
      <Bar
        actions={
          <>
            <Button
              figure={toFund.length === 0 ? undefined : all.more_needed.text}
              disabled={toFund.length === 0}
              why="Nothing to fund"
              onClick={() => run("fund_targets", { categories: toFund })}
            >
              Fund targets
            </Button>
            <Button icon="plus" onClick={() => go({ open: NEW })}>
              New goal
            </Button>
          </>
        }
      >
        <Filters<Show>
          label="Show"
          options={[
            { id: "all", name: "All" },
            { id: "needed", name: "More needed", count: all.behind || undefined },
          ]}
          value={show}
          onChange={(next) => go({ show: next })}
        />
      </Bar>
      {isEmpty ? (
        <EmptyState
          sentence={isNeeded ? "Nothing needs more this month." : "There are no goals yet."}
          action={
            isNeeded
              ? { name: "Show all goals", onClick: () => go({ show: "all" }) }
              : { name: "New goal", onClick: () => go({ open: NEW }) }
          }
        />
      ) : (
        <Calendar
          months={months}
          goals={goals}
          payingOff={payingOff}
          owedToYou={owedToYou}
          open={opened?.id}
          onOpen={(id) => {
            setBeside(false);
            go({ open: id });
          }}
          // What is typed in the form of a goal stays while the arrows go through the calendar.
          onWalk={opened && !change ? walk : undefined}
          onLoan={(id) => navigate(accountAt(id))}
        />
      )}
      {open === NEW && <NewGoal onClose={close} />}
    </Page>
  );
}

function figures(all: GoalsAnswer): HeaderFigure[] {
  const { goals, paying_off, saved, wanted, owed, monthly, more_needed } = all;
  const shown: HeaderFigure[] = [];
  if (goals.length > 0) shown.push({ value: saved.text, words: `saved of ${wanted.text}` });
  if (paying_off.length > 0) shown.push({ value: owed.text, words: "owed" });
  if (monthly.milli > 0) shown.push({ value: monthly.text, words: "a month for all of them" });
  if (more_needed.milli > 0) {
    shown.push({ value: more_needed.text, words: "more needed this month", tone: "need" });
  }
  return shown;
}
