import { useCallback, useLayoutEffect, useMemo, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { useNavigate } from "react-router";
import { budgetAt, settingsAt } from "../../frame/addresses";
import { useKeys } from "../../frame/keys";
import { Page, PageHeader } from "../../frame/Page";
import { Bar, Filters } from "../../parts/Bar";
import { Button } from "../../parts/Button";
import { EmptyState } from "../../parts/EmptyState";
import { Segmented } from "../../parts/Fields";
import { openRow } from "../../parts/focus";
import type { HeaderFigure } from "../../parts/Header";
import { List } from "../../parts/List";
import {
  type CategoryView,
  type GroupView,
  type MonthView,
  type Preview,
  useMonth,
  usePreview,
  useRead,
  useWrite,
} from "../../store";
import { useFromStore } from "../../store/context";
import { type Show, useBudgetAddress } from "./address";
import { CategoryDrawer } from "./CategoryDrawer";
import { inColumns } from "./columns";
import { CategoryPopover, type FormKind, type OpenForm } from "./forms";
import { FigureHeads, Group, type Look } from "./Groups";
import { useKept } from "./kept";
import { MonthStrip } from "./MonthStrip";
import "./Budget.css";

const SHOWN: Readonly<Record<Show, (category: CategoryView) => boolean>> = {
  all: () => true,
  overspent: ({ available }) => available.milli < 0,
  underfunded: ({ to_fund }) => to_fund.milli > 0,
  available: ({ available }) => available.milli > 0,
};

const NONE: Readonly<Record<Exclude<Show, "all">, string>> = {
  overspent: "No category is overspent.",
  underfunded: "No target needs more this month.",
  available: "No category has money available.",
};

const LOOKS = [
  { id: "bars", name: "Bars" },
  { id: "figures", name: "Figures" },
] as const;

export function Budget() {
  const address = useBudgetAddress();
  const { data } = useRead("get_month", { month: address.month });
  const navigate = useNavigate();
  if (data) return <Month view={data} address={address} />;
  return (
    <Page>
      <PageHeader title="Budget" />
      <EmptyState
        sentence="There is no such month."
        action={{ name: "This month", onClick: () => navigate(budgetAt()) }}
      />
    </Page>
  );
}

function figuresOf(view: MonthView): HeaderFigure[] {
  const { ready_to_assign, assigned, spent, overspent } = view;
  const { amount, held_for_later } = ready_to_assign;
  return [
    // Below zero, more is assigned than there is.
    { value: amount.text, words: "ready to assign", tone: amount.milli < 0 ? "need" : "ready" },
    { value: assigned.text, words: "assigned" },
    { value: spent.text, words: "spent" },
    ...(overspent.milli > 0
      ? [{ value: overspent.text, words: "overspent", tone: "bad" } as const]
      : []),
    ...(held_for_later.milli > 0 ? [{ value: held_for_later.text, words: "held for later" }] : []),
  ];
}

/** What a button of the bar would do, in the words of its preview. */
const wouldDo = ({ result, problem }: Preview): string | undefined => {
  const words = result
    ? [result.leaves, ...result.effect.notes]
    : [problem?.message, problem?.next];
  return words.filter(Boolean).join(" ") || undefined;
};

const idOf = (element: Element | null, name: "category" | "group"): number | undefined => {
  const holder = element?.closest<HTMLElement>(`[data-${name}]`);
  return holder ? Number(holder.dataset[name]) : undefined;
};

const rowOf = (category: number) =>
  document.querySelector<HTMLElement>(`[data-category="${category}"] [data-row]`);
const openDrawer = () => document.querySelector<HTMLElement>(".drawer");
/** What a form is about: the row, or the open category when a folded group or the filter has no row for it. */
const placeOf = (category: number) => rowOf(category) ?? openDrawer()?.querySelector("h2") ?? null;

/** The category that is open. Nothing when there is no such category. */
function useOpenCategory(category: number | undefined, month: string) {
  const answer = useFromStore((store) =>
    category === undefined ? undefined : store.read("get_category", { category, month }),
  );
  return answer === "unknown" ? undefined : answer?.ok;
}

interface MonthProps {
  readonly view: MonthView;
  readonly address: ReturnType<typeof useBudgetAddress>;
}

function Month({ view, address }: MonthProps) {
  const { month, groups, counts, to_fund, overspent } = view;
  const { show, open, go } = address;
  const names = useMonth(month);
  const navigate = useNavigate();
  const run = useWrite();
  const [look, setLook] = useKept<Look>("look", "bars");
  const [folded, setFolded] = useKept<readonly number[]>("folded", []);
  const detail = useOpenCategory(open, month);
  /** The arrows opened it, so the focus stays in the list. */
  const [isBeside, setBeside] = useState(false);
  const [form, setForm] = useState<OpenForm>();
  const openForm = form?.month === month ? form : undefined;
  const [wasOpen, setWasOpen] = useState(open);
  // Another month or another category was gone to: the form does not come back with the one it was for. It may
  // be there a moment before its category, as a new address is drawn when there is time for it.
  if (form && !openForm) setForm(undefined);
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open !== undefined && form?.category !== open) setForm(undefined);
  }

  // It opens on the row it is about, which may be scrolled away.
  useLayoutEffect(() => {
    if (openForm) rowOf(openForm.category)?.scrollIntoView?.({ block: "nearest" });
  }, [openForm]);

  const openCategory = (category: number, beside = false) => {
    setForm(undefined);
    setBeside(beside);
    // With the arrows, Back does not go through every row.
    if (category !== open) go({ open: category }, beside);
    // It is open, and the focus went back to the list since.
    else if (!beside && !isBeside) openDrawer()?.focus();
  };
  const openWith = (kind: FormKind) => () => {
    const category = idOf(document.activeElement, "category") ?? form?.category ?? open;
    if (category === undefined) return false;
    if (open !== undefined && category !== open) openCategory(category, true);
    setForm({ kind, category, month });
    return true;
  };
  /** Where the arrows go on from, once a category has what it needs. */
  const backToRow = (category: number) => {
    flushSync(() => {
      setForm(undefined);
      setBeside(true);
    });
    (rowOf(category) ?? openDrawer() ?? openRow())?.focus();
  };
  const step = (to: string | undefined) => (to ? () => go({ month: to }) : undefined);
  const previous = step(names?.previous);
  const next = step(names?.next);
  useKeys({
    assign: openWith("assign"),
    move: openWith("move"),
    previousMonth: previous,
    nextMonth: next,
  });

  const fold = (group: number) => {
    const rest = folded.filter((one) => one !== group);
    flushSync(() => setFolded(rest.length < folded.length ? rest : [...folded, group]));
    // The group may be in the other column now, with another button.
    if (document.activeElement === document.body) {
      document.querySelector<HTMLElement>(`[data-group="${group}"] h2 button`)?.focus();
    }
  };

  // The same functions each time, so that only the groups and the rows that changed are drawn.
  const latest = useRef({ openCategory, fold });
  useLayoutEffect(() => {
    latest.current = { openCategory, fold };
  });
  const onOpen = useCallback((id: number) => latest.current.openCategory(id), []);
  const onFold = useCallback((id: number) => latest.current.fold(id), []);

  const covering = usePreview("cover_overspending", overspent.milli > 0 ? { month } : undefined);
  const funding = usePreview("fund_targets", to_fund.milli > 0 ? { month } : undefined);

  const isEmpty = groups.every((group) => group.categories.length === 0);
  const isFolded = (group: GroupView) => show === "all" && folded.includes(group.id);
  const shown = useMemo(
    () =>
      show === "all"
        ? groups
        : groups
            .map((group) => ({ ...group, categories: group.categories.filter(SHOWN[show]) }))
            .filter((group) => group.categories.length > 0),
    [groups, show],
  );
  const column = (part: readonly GroupView[]) => (
    <div>
      {look === "figures" && part.length > 0 && <FigureHeads />}
      {part.map((group) => (
        <Group
          key={group.id}
          group={group}
          look={look}
          month={month}
          open={open ?? openForm?.category}
          folded={isFolded(group)}
          onOpen={onOpen}
          onFold={show === "all" ? onFold : undefined}
        />
      ))}
    </div>
  );
  const [first, second] = inColumns(shown, isFolded);

  return (
    <Page
      drawer={
        detail && (
          <CategoryDrawer
            key={open}
            detail={detail}
            month={view}
            beside={isBeside}
            onForm={(kind) => setForm({ kind, category: detail.category.id, month })}
            onSettled={() => backToRow(detail.category.id)}
            onClose={() => go({ open: undefined })}
          />
        )
      }
    >
      <PageHeader
        title={view.title}
        onPrevious={previous}
        onNext={next}
        figures={figuresOf(view)}
      />
      <MonthStrip month={view} />
      {isEmpty ? (
        <EmptyState
          sentence="There are no categories yet."
          action={{
            name: "Add them in Settings",
            onClick: () => navigate(settingsAt("categories")),
          }}
        />
      ) : (
        <>
          <Bar
            actions={
              <>
                <Segmented label="Look" options={LOOKS} value={look} onChange={setLook} />
                <Button
                  figure={to_fund.milli === 0 ? undefined : to_fund.text}
                  disabled={to_fund.milli === 0}
                  why="All funded"
                  title={wouldDo(funding)}
                  onClick={() => run("fund_targets", { month })}
                >
                  Fund targets
                </Button>
                <Button
                  disabled={overspent.milli === 0}
                  why="All covered"
                  title={wouldDo(covering)}
                  onClick={() => run("cover_overspending", { month })}
                >
                  Cover overspending
                </Button>
              </>
            }
          >
            <Filters
              label="Show"
              options={[
                { id: "all", name: "All" },
                { id: "overspent", name: "Overspent", count: counts.overspent },
                { id: "underfunded", name: "Underfunded", count: counts.underfunded },
                { id: "available", name: "Money available", count: counts.with_money },
              ]}
              value={show}
              onChange={(next) => go({ show: next })}
            />
          </Bar>
          {show === "all" && <NothingAssigned view={view} />}
          {shown.length === 0 && show !== "all" && (
            <EmptyState
              sentence={NONE[show]}
              action={{ name: "Show all", onClick: () => go({ show: "all" }) }}
            />
          )}
          <List
            label="Categories"
            className={`budget-columns ${look}`}
            onWalk={detail && ((id) => openCategory(Number(id), true))}
          >
            {column(first)}
            {column(second)}
          </List>
        </>
      )}
      {openForm && (
        <CategoryPopover
          key={`${openForm.kind} ${openForm.category}`}
          form={openForm}
          month={view}
          anchor={() => placeOf(openForm.category)}
          onClose={() => setForm(undefined)}
          onDone={() => backToRow(openForm.category)}
        />
      )}
    </Page>
  );
}

/** In a month nothing is assigned in yet: the offer to start from the month before. */
function NothingAssigned({ view }: { readonly view: MonthView }) {
  const { month, title, groups } = view;
  const run = useWrite();
  const isNew = groups.every((group) => group.categories.every((one) => one.assigned.milli === 0));
  const input = { like: "last_month", month } as const;
  const preview = usePreview("assign", isNew ? input : undefined);
  if (!isNew) return null;
  return (
    <div className="nothing-assigned">
      <p>Nothing is assigned in {title} yet.</p>
      {preview.result && (
        <Button title={wouldDo(preview)} onClick={() => run("assign", input)}>
          Assign last month’s amounts
        </Button>
      )}
    </div>
  );
}
