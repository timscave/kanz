import { type KeyboardEvent, memo, useCallback, useMemo, useRef } from "react";
import { ClearedMark } from "../../parts/ClearedMark";
import { classes } from "../../parts/classes";
import { ColumnHeading } from "../../parts/GroupHeading";
import { Icon } from "../../parts/Icon";
import { Row, RowFigure, RowName, RowWords } from "../../parts/Row";
import { Square } from "../../parts/Square";
import { VirtualList } from "../../parts/VirtualList";
import { type MonthCount, type TransactionView, useToday } from "../../store";
import { countOf } from "./fields";
import "./transaction.css";

const COLUMNS = "var(--transaction-columns)";
const MARKS = { uncleared: "no", cleared: "yes", reconciled: "reconciled" } as const;
const MONTH = "2026-12".length;
const monthOf = (one: TransactionView) => one.date.slice(0, MONTH);
const startsMonth = (one: TransactionView, before: TransactionView | undefined) =>
  !before || monthOf(one) !== monthOf(before);
const keyOf = (one: TransactionView) => one.id;

interface TransactionListProps {
  /** Newest first. */
  readonly lines: readonly TransactionView[];
  /** The months they are in, for the headings. */
  readonly months: readonly MonthCount[];
  /** Shows what the account held after each, in place of its account. */
  readonly balance?: boolean;
  /** The one open in the band. */
  readonly open?: number;
  readonly onOpen: (id: number) => void;
  /** The ones to do something with together. */
  readonly chosen: ReadonlySet<number>;
  readonly onChoose: (chosen: ReadonlySet<number>) => void;
  readonly onEnd?: () => void;
}

/**
 * The lines of Spending and of an account. The square at the start of a line chooses it, and with
 * Shift the ones between; on the keyboard Space does, and Shift with Up or Down.
 */
export function TransactionList(props: TransactionListProps) {
  const { lines, months, balance = false, open, onOpen, chosen, onChoose, onEnd } = props;
  const today = useToday();
  /** Where a choice of several starts. */
  const anchor = useRef<number>(undefined);
  if (chosen.size === 0) anchor.current = undefined;

  const latest = useRef({ lines, chosen, onChoose, onOpen });
  latest.current = { lines, chosen, onChoose, onOpen };
  const choose = useCallback((index: number, through = false) => {
    const now = latest.current;
    const next = new Set(now.chosen);
    const from = through ? (anchor.current ?? index) : index;
    anchor.current = from;
    for (const one of now.lines.slice(Math.min(from, index), Math.max(from, index) + 1)) {
      if (!through && next.has(one.id)) next.delete(one.id);
      else next.add(one.id);
    }
    now.onChoose(next);
  }, []);
  const openLine = useCallback((id: number) => latest.current.onOpen(id), []);

  const onKeyDown = (event: KeyboardEvent) => {
    const target = event.target as HTMLElement;
    if (target.dataset.row === undefined || event.ctrlKey || event.altKey || event.metaKey) return;
    const index = Number(target.closest("li")?.dataset.index);
    if (event.key === " ") {
      event.preventDefault();
      choose(index, event.shiftKey);
    } else if (event.shiftKey && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
      const to = index + (event.key === "ArrowDown" ? 1 : -1);
      if (!lines[to]) return;
      anchor.current ??= index;
      choose(to, true);
    }
  };

  const names = useMemo(() => new Map(months.map((month) => [month.month, month])), [months]);
  const heading = useCallback(
    (one: TransactionView) => {
      const month = names.get(monthOf(one));
      return (
        <ColumnHeading
          name={month?.name ?? ""}
          words={month && countOf(month.count, "transaction")}
          columns={COLUMNS}
          span={5}
          heads={[
            balance ? { name: "Balance", end: true } : { name: "Account" },
            { name: "Amount", end: true },
          ]}
        />
      );
    },
    [names, balance],
  );
  const isChoosing = chosen.size > 0;
  const row = useCallback(
    (one: TransactionView, index: number) => (
      <TransactionRow
        one={one}
        index={index}
        isSameDay={lines[index - 1]?.date === one.date}
        isToday={one.date === today}
        isOpen={one.id === open}
        isChosen={chosen.has(one.id)}
        balance={balance}
        onOpen={openLine}
        onChoose={choose}
      />
    ),
    [lines, chosen, open, today, balance, choose, openLine],
  );

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: the keys are those of the list in it
    <div
      className={classes("transactions", balance && "of-account", isChoosing && "choosing")}
      onKeyDown={onKeyDown}
    >
      <VirtualList
        label="Transactions"
        items={lines}
        keyOf={keyOf}
        startsGroup={startsMonth}
        heading={heading}
        row={row}
        selected={open}
        onEnd={onEnd}
      />
    </div>
  );
}

interface TransactionRowProps {
  readonly one: TransactionView;
  readonly index: number;
  /** As the line above, so the day is not written again. */
  readonly isSameDay: boolean;
  readonly isToday: boolean;
  readonly isOpen: boolean;
  readonly isChosen: boolean;
  readonly balance: boolean;
  readonly onOpen: (id: number) => void;
  readonly onChoose: (index: number, through: boolean) => void;
}

/** Kept while it stays in view, so that a scroll draws only the lines that come in. */
const TransactionRow = memo(function TransactionRow(props: TransactionRowProps) {
  const { one, index, isSameDay, isToday, isOpen, isChosen, balance, onOpen, onChoose } = props;
  return (
    <>
      {/* biome-ignore lint/a11y/useSemanticElements: a click with Shift chooses several */}
      <button
        type="button"
        role="checkbox"
        className="transaction-choose"
        tabIndex={-1}
        aria-checked={isChosen}
        aria-label={`Choose ${one.title}, ${one.date_text}, ${one.amount.text}`}
        onClick={(event) => onChoose(index, event.shiftKey)}
      >
        <i>{isChosen && <Icon name="check" size={11} stroke={3} />}</i>
      </button>
      <Row columns={COLUMNS} same={isSameDay} selected={isOpen} onOpen={() => onOpen(one.id)}>
        <span className={classes("transaction-day", isToday && "today")}>
          <span className="unseen">
            {isChosen && "Chosen, "}
            {one.date_text}
          </span>
          {!isSameDay && <span aria-hidden="true">{one.day_text}</span>}
        </span>
        <ClearedMark cleared={MARKS[one.cleared]} />
        <RowName>
          <span className="transaction-name">{one.title}</span>
        </RowName>
        <Where one={one} />
        <RowWords>{one.memo}</RowWords>
        {balance ? (
          <span className="transaction-balance">{one.balance?.text}</span>
        ) : (
          <span className="transaction-account">{one.account.name}</span>
        )}
        <RowFigure>{one.amount.text}</RowFigure>
      </Row>
    </>
  );
});

/** Where it counts: a category, several, another account, or nowhere yet. */
function Where({ one }: { readonly one: TransactionView }) {
  const { transfer, lines, needs_category: needs } = one;
  const [line] = lines;
  const isSplit = lines.length > 1;
  if (needs) {
    return (
      <span className="transaction-category none">
        <span>{isSplit ? "Split, needs a category" : "Needs a category"}</span>
      </span>
    );
  }
  if (transfer || isSplit) {
    const categories = new Set(lines.map(({ category }) => category?.id)).size;
    return (
      <span className="transaction-category other">
        <Icon name={transfer ? "swap" : "split"} size={14} />
        <span>
          {transfer
            ? `Transfer ${one.amount.milli < 0 ? "to" : "from"} ${transfer.name}`
            : `Split, ${categories} ${categories === 1 ? "category" : "categories"}`}
        </span>
      </span>
    );
  }
  return (
    <span className={classes("transaction-category", !line?.colour && "other")}>
      {line?.colour && <Square colour={line.colour} />}
      <span>{line?.category?.name}</span>
    </span>
  );
}
