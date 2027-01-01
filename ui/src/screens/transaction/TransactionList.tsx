import { type KeyboardEvent, memo, useCallback, useMemo, useRef, useState } from "react";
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
/** How high a part of a split is. In `transaction.css` too. */
const PART = 26;
const MONTH = "2026-12".length;
const monthOf = (one: TransactionView) => one.date.slice(0, MONTH);
const startsMonth = (one: TransactionView, before: TransactionView | undefined) =>
  !before || monthOf(one) !== monthOf(before);
const keyOf = (one: TransactionView) => one.id;
const isSplit = (one: TransactionView) => one.lines.length > 1;
const NOTHING: ReadonlySet<number> = new Set();
/** How high the parts under a line are. */
const partsOf = (one: TransactionView, isExpanded: boolean) =>
  isExpanded && isSplit(one) ? one.lines.length * PART : 0;

interface TransactionListProps {
  /** Newest first. */
  readonly lines: readonly TransactionView[];
  /** The months they are in, for the headings. */
  readonly months: readonly MonthCount[];
  /** Shows what the account held after each, in place of its account. */
  readonly balance?: boolean;
  /** The one open in the drawer. */
  readonly open?: number;
  readonly onOpen: (id: number) => void;
  /** The arrows went to another line. Given while one is open, for the drawer to follow. */
  readonly onWalk?: (id: number) => void;
  /** The ones to do something with together. */
  readonly chosen: ReadonlySet<number>;
  readonly onChoose: (chosen: ReadonlySet<number>) => void;
  readonly onEnd?: () => void;
}

/**
 * The lines of Spending and of an account. The square at the start of a line chooses it, and with
 * Shift the ones between; on the keyboard Space does, and Shift with Up or Down. A split shows its
 * parts under it with a click on its words, or with Right, and Left puts them away.
 */
export function TransactionList(props: TransactionListProps) {
  const { lines, months, balance = false, open, onOpen, chosen, onChoose } = props;
  const { onWalk, onEnd } = props;
  const today = useToday();
  /** Where a choice of several starts. */
  const anchor = useRef<number>(undefined);
  if (chosen.size === 0) anchor.current = undefined;

  /** The splits whose parts are shown. */
  const [expanded, setExpanded] = useState(NOTHING);
  const expand = useCallback((id: number, on: boolean) => {
    setExpanded((before) => {
      if (before.has(id) === on) return before;
      const next = new Set(before);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });
  }, []);
  const under = useCallback(
    (one: TransactionView) => partsOf(one, expanded.has(one.id)),
    [expanded],
  );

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
    } else if (!event.shiftKey && (event.key === "ArrowRight" || event.key === "ArrowLeft")) {
      const one = lines[index];
      if (!one || !isSplit(one)) return;
      event.preventDefault();
      expand(one.id, event.key === "ArrowRight");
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
          span={3}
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
        isExpanded={expanded.has(one.id)}
        balance={balance}
        onOpen={openLine}
        onChoose={choose}
        onExpand={expand}
      />
    ),
    [lines, chosen, expanded, open, today, balance, choose, expand, openLine],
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
        under={under}
        selected={open}
        onWalk={onWalk && ((one: TransactionView) => onWalk(one.id))}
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
  /** Its parts are shown, when it is split. */
  readonly isExpanded: boolean;
  readonly balance: boolean;
  readonly onOpen: (id: number) => void;
  readonly onChoose: (index: number, through: boolean) => void;
  readonly onExpand: (id: number, on: boolean) => void;
}

/** Kept while it stays in view, so that a scroll draws only the lines that come in. */
const TransactionRow = memo(function TransactionRow(props: TransactionRowProps) {
  const { one, index, isSameDay, isToday, isOpen, isChosen, balance, onOpen, onChoose } = props;
  const { isExpanded, onExpand } = props;
  const split = isSplit(one);
  return (
    <>
      {/* biome-ignore lint/a11y/useSemanticElements: a click with Shift chooses several */}
      <button
        type="button"
        role="checkbox"
        className="transaction-choose"
        // Beside the line itself, above its parts.
        style={{ bottom: partsOf(one, isExpanded) }}
        tabIndex={-1}
        aria-checked={isChosen}
        aria-label={`Choose ${one.title}, ${one.date_text}, ${one.amount.text}`}
        onClick={(event) => onChoose(index, event.shiftKey)}
      >
        <i>{isChosen && <Icon name="check" size={11} stroke={3} />}</i>
      </button>
      <Row
        columns={COLUMNS}
        same={isSameDay}
        selected={isOpen}
        holds={split}
        expanded={split ? isExpanded : undefined}
        onOpen={() => onOpen(one.id)}
      >
        <span className={classes("transaction-day", isToday && "today")}>
          <span className="unseen">
            {isChosen && "Chosen, "}
            {one.date_text}
          </span>
          {!isSameDay && <span aria-hidden="true">{one.day_text}</span>}
        </span>
        <RowName>
          <span className="transaction-name">{one.title}</span>
        </RowName>
        {split ? (
          <Split one={one} isExpanded={isExpanded} onExpand={onExpand} />
        ) : (
          <Where one={one} />
        )}
        {balance ? (
          <span className="transaction-balance">{one.balance?.text}</span>
        ) : (
          <span className="transaction-account">{one.account.name}</span>
        )}
        <RowFigure>{one.amount.text}</RowFigure>
      </Row>
      {split && isExpanded && <Parts one={one} />}
    </>
  );
});

interface SplitProps {
  readonly one: TransactionView;
  readonly isExpanded: boolean;
  readonly onExpand: (id: number, on: boolean) => void;
}

/** In place of its category, what shows the parts of a split and puts them away. */
function Split({ one, isExpanded, onExpand }: SplitProps) {
  const categories = new Set(one.lines.map(({ category }) => category?.id)).size;
  return (
    <button
      type="button"
      className={classes("transaction-category", one.needs_category ? "none" : "other")}
      tabIndex={-1}
      aria-expanded={isExpanded}
      // The focus stays in the list, where Right and Left do the same.
      onMouseDown={(event) => event.preventDefault()}
      onClick={() => onExpand(one.id, !isExpanded)}
    >
      <Icon name={isExpanded ? "chevD" : "chevR"} size={14} />
      <span>
        {one.needs_category
          ? "Split, needs a category"
          : `Split, ${categories} ${categories === 1 ? "category" : "categories"}`}
      </span>
    </button>
  );
}

/** What went to each category of a split. */
function Parts({ one }: { readonly one: TransactionView }) {
  return (
    <ul className="transaction-parts" aria-label={`Parts of ${one.title}`}>
      {one.lines.map((line, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: the parts have no number of their own
        <li key={index} style={{ gridTemplateColumns: COLUMNS }}>
          <RowWords>{line.memo}</RowWords>
          <Category line={line} />
          <span className="transaction-part">{line.amount.text}</span>
        </li>
      ))}
    </ul>
  );
}

/** Where it counts: a category, another account, or nowhere yet. */
function Where({ one }: { readonly one: TransactionView }) {
  const { transfer, lines, needs_category: needs } = one;
  const [line] = lines;
  if (transfer && !needs) {
    return (
      <span className="transaction-category other">
        <Icon name="swap" size={14} />
        <span>
          Transfer {one.amount.milli < 0 ? "to" : "from"} {transfer.name}
        </span>
      </span>
    );
  }
  return (needs || line) && <Category line={line} />;
}

function Category({ line }: { readonly line?: TransactionView["lines"][number] }) {
  if (!line?.category) {
    return (
      <span className="transaction-category none">
        <span>Needs a category</span>
      </span>
    );
  }
  return (
    <span className={classes("transaction-category", !line.colour && "other")}>
      {line.colour && <Square colour={line.colour} />}
      <span>{line.category.name}</span>
    </span>
  );
}
