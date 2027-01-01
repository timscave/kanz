import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useSearchParams } from "react-router";
import { Page, PageHeader } from "../../frame/Page";
import { Bar, Filters } from "../../parts/Bar";
import { WordButton } from "../../parts/Button";
import { classes } from "../../parts/classes";
import { EmptyState } from "../../parts/EmptyState";
import { SearchField } from "../../parts/Fields";
import { Row } from "../../parts/Row";
import { Select } from "../../parts/Select";
import { VirtualList } from "../../parts/VirtualList";
import { type Area, type ChangeView, useLines, useToday } from "../../store";
import { ChangeDrawer, NOT_CONFIRMED } from "./ChangeDrawer";
import { useTakeBack } from "./useTakeBack";
import "./History.css";

const COLUMNS = "96px minmax(0, 1fr) 60px 52px";
const EVERY = "all";
const AREAS = ["transactions", "budget", "accounts"] as const satisfies readonly Area[];
const FIGURES = [{ words: "Every change is here and can be undone. An undo can be redone." }];

/** The fields of the address: the filter, what is looked for, the month and the open change. */
type Field = "show" | "text" | "month" | "open";
type Fields = { readonly [Name in Field]?: string };

function useAddress() {
  const [fields, setFields] = useSearchParams();
  const change = useCallback(
    (changed: Fields, replace = false, flushSync = false) =>
      setFields(
        (before) => {
          const next = new URLSearchParams(before);
          for (const [name, value] of Object.entries(changed)) {
            if (value) next.set(name, value);
            else next.delete(name);
          }
          return next;
        },
        { replace, flushSync },
      ),
    [setFields],
  );
  return [fields, change] as const;
}

/** How long after the last key a text is looked for. */
const PAUSE = 120;

/** What is typed shows at once, and goes to the address a moment later. Back brings it here again. */
function useTyped(text: string, onText: (text: string) => void) {
  const [typed, setTyped] = useState(text);
  const [seen, setSeen] = useState(text);
  const latest = useRef(onText);
  useEffect(() => {
    latest.current = onText;
  });
  if (seen !== text) {
    setSeen(text);
    if (typed.trim() !== text) setTyped(text);
  }
  useEffect(() => {
    if (typed.trim() === text) return;
    const timer = setTimeout(() => latest.current(typed.trim()), PAUSE);
    return () => clearTimeout(timer);
  }, [typed, text]);
  return [typed, setTyped] as const;
}

export function History() {
  const [fields, change] = useAddress();
  const show = AREAS.find((area) => area === fields.get("show"));
  const text = fields.get("text") ?? "";
  const month = fields.get("month") ?? undefined;
  const open = Number(fields.get("open")) || undefined;
  const { data, problem, seen, lines, more } = useLines("list_changes", {
    area: show,
    text: text || undefined,
    month,
  });
  const [typed, setTyped] = useTyped(text, (text) => change({ text }, true));

  // Another change takes the place of the open one, so that Back closes the drawer at once.
  const isOpen = open !== undefined;
  /** The one that the arrows brought to the drawer. The focus stays in the list then. */
  const [walked, setWalked] = useState<number>();
  const bring = useCallback(
    (id: number, beside: boolean) => {
      setWalked(beside ? id : undefined);
      // At once, or the next arrow is there before the drawer, and the list goes back to this line.
      change({ open: String(id) }, isOpen, beside);
    },
    [change, isOpen],
  );
  const onOpen = useCallback((id: number) => bring(id, false), [bring]);
  const takeBack = useTakeBack(onOpen);

  // A queued change gets another number once the main server has it. The address may still have the
  // old one, which stands for the same change.
  const [found, setFound] = useState<{ readonly open: number; readonly id: number }>();
  const onFound = useCallback((open: number, id: number) => setFound({ open, id }), []);
  const selected = found?.open === open ? found?.id : open;

  const row = useCallback(
    (one: ChangeView, index: number) => (
      <ChangeRow
        one={one}
        same={lines[index - 1]?.date === one.date}
        selected={one.id === selected}
        onOpen={onOpen}
        onTakeBack={(one) => takeBack(one, seen)}
      />
    ),
    [lines, seen, selected, onOpen, takeBack],
  );
  const months = useMemo(() => {
    const found = data?.months.map((one) => ({ id: one.month, name: one.title })) ?? [];
    return [{ id: EVERY, name: "Every month" }, ...found];
  }, [data?.months]);
  const showAll = () => {
    setTyped("");
    change({ show: undefined, text: undefined, month: undefined });
  };

  return (
    <Page
      drawer={
        open !== undefined && (
          <ChangeDrawer
            key={open}
            id={open}
            line={lines.find(({ id }) => id === selected)}
            beside={walked === open}
            onFound={onFound}
            onOpen={onOpen}
            onTakeBack={takeBack}
            onClose={() => change({ open: undefined }, true)}
          />
        )
      }
    >
      <PageHeader title="History" figures={FIGURES} />
      <Bar
        actions={
          <>
            <SearchField label="Search the changes" value={typed} onChange={setTyped} />
            <Select
              look="bar"
              label="Month"
              options={months}
              value={month ?? EVERY}
              onChange={(id) => change({ month: id === EVERY ? undefined : String(id) })}
            />
          </>
        }
      >
        <Filters
          label="Show"
          options={[
            { id: EVERY, name: "All" },
            { id: "transactions", name: "Transactions", count: data?.transactions },
            { id: "budget", name: "Budget", count: data?.budget },
            { id: "accounts", name: "Accounts", count: data?.accounts },
          ]}
          value={show ?? EVERY}
          onChange={(id) => change({ show: id === EVERY ? undefined : id })}
        />
      </Bar>
      {problem && (
        <EmptyState
          sentence={problem.message}
          action={{ name: "Show every change", onClick: showAll }}
        />
      )}
      {data && lines.length === 0 && (
        <EmptyState
          sentence="There are no such changes."
          action={{ name: "Show every change", onClick: showAll }}
        />
      )}
      <div className="history">
        <VirtualList
          label="Changes"
          items={lines}
          keyOf={idOf}
          row={row}
          selected={selected}
          onWalk={isOpen ? ({ id }) => bring(id, true) : undefined}
          onEnd={more}
        />
      </div>
    </Page>
  );
}

const idOf = (one: ChangeView) => one.id;

interface ChangeRowProps {
  readonly one: ChangeView;
  /** Of the same day as the one above it. */
  readonly same: boolean;
  readonly selected: boolean;
  readonly onOpen: (id: number) => void;
  readonly onTakeBack: (one: ChangeView) => void;
}

function ChangeRow({ one, same, selected, onOpen, onTakeBack }: ChangeRowProps) {
  const { did, date, day, time, undone, made, queued, can_undo, can_redo } = one;
  const today = useToday();
  const word = undone ? "Redo" : "Undo";
  return (
    <Row
      columns={COLUMNS}
      same={same}
      selected={selected}
      onOpen={() => onOpen(one.id)}
      holds
      label={[
        `${did}${undone ? ", undone" : ""}, ${day} at ${time}`,
        made?.text,
        queued && `Queued. ${NOT_CONFIRMED}`,
      ]
        .filter(Boolean)
        .join(". ")}
    >
      <span className={classes("change-day", date === today && "today")}>{!same && day}</span>
      <span className={classes("change-did", undone && "undone")}>
        {did}
        {undone && <i>Undone</i>}
        {made && <i>{made.text}</i>}
        {/* The last one, so that nothing takes its place when it goes. */}
        {queued && <i>Queued</i>}
      </span>
      <span className="change-time">{time}</span>
      {(can_undo || can_redo) && (
        // Out of the way of Tab, which would stop at every line: Enter opens the change, where
        // the same button is.
        <WordButton tabIndex={-1} aria-label={`${word}: ${did}`} onClick={() => onTakeBack(one)}>
          {word}
        </WordButton>
      )}
    </Row>
  );
}
