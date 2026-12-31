import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { Link, useLocation, useNavigationType } from "react-router";
import { useFrame } from "../../frame/FrameData";
import { Page, PageHeader } from "../../frame/Page";
import { Bar, Filters } from "../../parts/Bar";
import { IconButton } from "../../parts/Button";
import { EmptyState } from "../../parts/EmptyState";
import { SearchField } from "../../parts/Fields";
import type { HeaderFigure } from "../../parts/Header";
import { Select } from "../../parts/Select";
import { type AccountView, type Found, type Show, useLines, useMonth, useRead } from "../../store";
import { ChosenTransactions } from "./ChosenTransactions";
import { OpenTransaction } from "./OpenTransaction";
import { TransactionList } from "./TransactionList";
import { useAccounts } from "./useOptions";
import { type Narrow, usePlace } from "./usePlace";
import "./transaction.css";

const EVERY = "all";
/** After the last key, so that a word is looked for once. */
const PAUSE = 150;
const NOBODY: ReadonlySet<number> = new Set();

interface TransactionsProps {
  readonly title: string;
  readonly figures: readonly HeaderFigure[];
  /** The one account they are of. Without it, those of the budget, and a field to choose one. */
  readonly account?: AccountView;
  /** A button in the bar. */
  readonly action?: ReactNode;
}

/** A screen that is a list of transactions: Spending, or an account. */
export function Transactions({ title, figures, account, action }: TransactionsProps) {
  const { place, go, query } = usePlace();
  const { onAddTransaction } = useFrame();
  const { show, text, open, narrowed } = place;
  const within = { account: account?.id ?? place.account, ...narrowed };
  const month = useMonth(place.month === EVERY ? undefined : place.month);
  const inMonth = place.month === EVERY ? undefined : (place.month ?? month?.month);
  const filter = {
    ...within,
    ...(inMonth && { month: inMonth }),
    ...(show !== "all" && { show }),
    ...(text && { text }),
  };
  const { data, lines, more, problem } = useLines("find_transactions", filter);
  /** Every month that has something, whatever is looked for in it. */
  const months = useRead("find_transactions", { ...within, limit: 1 }).data?.months ?? [];
  const older = inMonth && months.find((one) => one.month < inMonth);

  const listed = JSON.stringify(filter);
  const [choice, setChoice] = useState({ listed, ids: NOBODY });
  const ids = choice.listed === listed ? choice.ids : NOBODY;
  /** Only those still in the list: another may have been deleted meanwhile. */
  const chosen = useMemo(
    () =>
      ids.size === 0 ? NOBODY : new Set(lines.map(({ id }) => id).filter((id) => ids.has(id))),
    [ids, lines],
  );
  const choose = (next: ReadonlySet<number>) => setChoice({ listed, ids: next });

  /** A person goes on in the list, with the arrows or choosing, so what opens leaves the focus there. */
  const [inList, setInList] = useState(false);
  const isOpen = typeof open === "number";
  const close = () => {
    setInList(false);
    go({ open: undefined });
  };
  const line = lines.find((one) => one.id === open);
  const opened =
    chosen.size > 0 ? (
      <ChosenTransactions
        chosen={[...chosen]}
        takesCategory={account?.on_budget !== false}
        onClose={() => choose(NOBODY)}
      />
    ) : (
      isOpen && <OpenTransaction key={open} id={open} line={line} beside={inList} onClose={close} />
    );

  return (
    <Page drawer={opened}>
      <PageHeader title={title} figures={figures} />
      <Bar
        actions={
          <>
            <Search text={text} onSearch={(typed) => go({ text: typed }, true)} />
            {action}
            {!account && (
              <AccountChoice chosen={place.account} onChange={(id) => go({ account: id })} />
            )}
            <MonthChoice
              months={months}
              chosen={inMonth}
              name={month?.name}
              onChange={(id) => go({ month: id })}
            />
          </>
        }
      >
        <ShowChoice
          data={data}
          show={show}
          takesCategory={account?.on_budget !== false}
          onChange={(id) => go({ show: id === "all" ? undefined : id })}
        />
        <Narrowed narrowed={narrowed} onRemove={(name) => go({ [name]: undefined })} />
      </Bar>
      {lines.length > 0 ? (
        <TransactionList
          lines={lines}
          months={data?.months ?? []}
          balance={account !== undefined}
          open={isOpen ? open : undefined}
          onOpen={(id) => {
            choose(NOBODY);
            setInList(false);
            if (id !== open) go({ open: id });
          }}
          onWalk={
            isOpen && chosen.size === 0
              ? (id) => {
                  setInList(true);
                  // In the place of the step before, or Back would go through every line.
                  go({ open: id }, true);
                }
              : undefined
          }
          chosen={chosen}
          onChoose={(next) => {
            setInList(true);
            choose(next);
          }}
          onEnd={more}
        />
      ) : problem ? (
        <EmptyState sentence={problem.message} />
      ) : (
        data &&
        (months.length === 0 && show === "all" && !text ? (
          <EmptyState
            sentence="There are no transactions yet."
            action={
              account?.closed ? undefined : { name: "Add transaction", onClick: onAddTransaction }
            }
          />
        ) : (
          <EmptyState
            sentence={nothing(show, text, inMonth && month?.name)}
            action={
              inMonth && months.length > 0
                ? { name: "Look in all months", onClick: () => go({ month: EVERY }) }
                : undefined
            }
          />
        ))
      )}
      {older && (
        <Link className="older" to={query({ month: older.month, open: undefined })}>
          {older.title}
        </Link>
      )}
    </Page>
  );
}

const NOTHING: Readonly<Record<Show, string>> = {
  all: "There are no transactions",
  needs_category: "Nothing needs a category",
  deleted: "Nothing is deleted",
};
const nothing = (show: Show, text: string, month: string | undefined) =>
  `${text ? `Nothing is found for “${text}”` : NOTHING[show]}${month ? ` in ${month}` : ""}.`;

interface SearchProps {
  readonly text: string;
  readonly onSearch: (text: string) => void;
}

/** What is typed is shown at once and looked for a moment later. Back brings the text it had. */
function Search({ text, onSearch }: SearchProps) {
  const [typed, setTyped] = useState(text);
  const { key } = useLocation();
  const how = useNavigationType();
  const shown = useRef(text);
  // biome-ignore lint/correctness/useExhaustiveDependencies: once for each step, not for its own
  useEffect(() => {
    if (how !== "REPLACE" && text !== shown.current) setTyped(text);
    shown.current = text;
  }, [key]);
  const search = useRef(onSearch);
  useEffect(() => {
    search.current = onSearch;
  });
  // biome-ignore lint/correctness/useExhaustiveDependencies: only typing starts it
  useEffect(() => {
    if (typed.trim() === text) return;
    const timer = setTimeout(() => search.current(typed.trim()), PAUSE);
    return () => clearTimeout(timer);
  }, [typed]);
  return <SearchField label="Search title, note or category" value={typed} onChange={setTyped} />;
}

interface ShowChoiceProps {
  readonly data: Found | undefined;
  readonly show: Show;
  readonly takesCategory: boolean;
  readonly onChange: (show: Show) => void;
}

function ShowChoice({ data, show, takesCategory, onChange }: ShowChoiceProps) {
  const some = (count: number | undefined) => (count ? count : undefined);
  const deleted = some(data?.deleted);
  return (
    <Filters<Show>
      label="Show"
      options={[
        { id: "all", name: "All" },
        ...(takesCategory
          ? ([
              { id: "needs_category", name: "Needs a category", count: some(data?.needs_category) },
            ] as const)
          : []),
        ...(deleted || show === "deleted"
          ? ([{ id: "deleted", name: "Deleted", count: deleted }] as const)
          : []),
      ]}
      value={show}
      onChange={onChange}
    />
  );
}

interface AccountChoiceProps {
  readonly chosen: number | undefined;
  readonly onChange: (id: number | undefined) => void;
}

function AccountChoice({ chosen, onChange }: AccountChoiceProps) {
  const accounts = useAccounts();
  return (
    <Select
      look="bar"
      label="Account"
      options={[
        { id: EVERY, name: "All accounts" },
        ...accounts.map(({ id, name }) => ({ id, name })),
      ]}
      value={chosen ?? EVERY}
      onChange={(id) => onChange(id === EVERY ? undefined : Number(id))}
    />
  );
}

interface MonthChoiceProps {
  readonly months: Found["months"];
  /** Nothing for all of them. */
  readonly chosen: string | undefined;
  readonly name: string | undefined;
  readonly onChange: (month: string) => void;
}

function MonthChoice({ months, chosen, name, onChange }: MonthChoiceProps) {
  const known = months.map((one) => ({ id: one.month, name: one.name }));
  if (chosen && name && !known.some((one) => one.id === chosen)) {
    known.push({ id: chosen, name });
    known.sort((a, b) => (a.id < b.id ? 1 : -1));
  }
  return (
    <Select
      look="bar"
      label="Month"
      options={[{ id: EVERY, name: "All months" }, ...known]}
      value={chosen ?? EVERY}
      onChange={(id) => onChange(String(id))}
    />
  );
}

interface NarrowedProps {
  readonly narrowed: { readonly [Name in Narrow]?: number };
  readonly onRemove: (name: Narrow) => void;
}

/** What another screen asked for and the bar has no field for, each with a way to take it off. */
function Narrowed({ narrowed, onRemove }: NarrowedProps) {
  const setup = useRead("get_setup", {}).data;
  const groups = setup?.groups ?? [];
  const lists = {
    category: groups.flatMap((group) => group.categories),
    group: groups,
  };
  return (Object.entries(narrowed) as [Narrow, number][]).map(([name, id]) => {
    const what = lists[name].find((one) => one.id === id)?.name ?? `${name} ${id}`;
    return (
      <span key={name} className="narrowed">
        In {what}
        <IconButton
          icon="plus"
          turned
          size={13}
          label={`Take off ${what}`}
          onClick={() => onRemove(name)}
        />
      </span>
    );
  });
}
