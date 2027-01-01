import { type ReactNode, useState } from "react";
import { Link } from "react-router";
import { accountAt, spendingAt } from "../../frame/addresses";
import { LinkButton } from "../../parts/Button";
import { Chip } from "../../parts/Chip";
import { Actions, Hint, Lead } from "../../parts/Details";
import { GroupHeading } from "../../parts/GroupHeading";
import { Row, RowFigure, RowName, RowWords } from "../../parts/Row";
import { Select } from "../../parts/Select";
import {
  type AccountView,
  type Amount,
  type CategoryView,
  type TransactionView,
  useDay,
  useRead,
  useWrite,
} from "../../store";
import { ReconcileForm, ReconcileWords, useReconcile } from "../account/Reconcile";
import { Cover, Fund, useMonthLines } from "../budget/CategoryDrawer";
import { MoveForm } from "../budget/forms";
import { unsigned } from "../transaction/fields";
import { useCategoryOptions } from "../transaction/useOptions";
import type { Thing } from "./things";

type Settle = (write: () => void) => void;

interface ToSettleProps {
  /** A conflict has a component of its own: it can leave by itself. */
  readonly thing: Exclude<Thing, { readonly kind: "conflict" }>;
  readonly month: string;
  /** Does what a button says: the thing may go with it, and the next one open. */
  readonly settle: Settle;
}

/** What is open on Home, with everything it takes to settle it. */
export function ToSettle({ thing, month, settle }: ToSettleProps) {
  switch (thing.kind) {
    case "sort":
      return <Sort one={thing.transaction} settle={settle} />;
    case "cover":
      return <Overspent category={thing.category} month={month} settle={settle} />;
    case "fund":
      return <Underfunded category={thing.category} month={month} settle={settle} />;
    case "reconcile":
      return <ToReconcile account={thing.account} settle={settle} />;
  }
}

interface AboutProps {
  readonly kind: string;
  readonly name: string;
  readonly figure: Amount;
  readonly tone?: "bad" | "need";
  /** The line under the name. */
  readonly children: ReactNode;
}

function About({ kind, name, figure, tone, children }: AboutProps) {
  return (
    <>
      <p className="home-kind">{kind}</p>
      <h2 className="home-title">
        <span>{name}</span>
        <b>{tone ? <Chip tone={tone}>{figure.text}</Chip> : figure.text}</b>
      </h2>
      <div className="home-fact">{children}</div>
    </>
  );
}

/** A bar as wide as the pane allows: it is of one thing, and compared with nothing. */
function BigBar({ colour, over }: { readonly colour: string; readonly over: number }) {
  return (
    <div className="home-bar" style={{ background: colour }}>
      <u style={{ width: `${over * 100}%` }} />
    </div>
  );
}

interface CategoryProps {
  readonly category: CategoryView;
  readonly month: string;
  readonly settle: Settle;
}

function Overspent({ category, month, settle }: CategoryProps) {
  const { id, name, available, activity, colour } = category;
  const [moving, setMoving] = useState(false);
  const detail = useRead("get_category", { category: id, month }).data;
  const view = useRead("get_month", { month }).data;
  if (!detail || !view) return null;
  return (
    <>
      <About kind="Overspent" name={name} figure={available} tone="bad">
        <BigBar colour={colour} over={Math.min(1, available.milli / activity.milli)} />
        {detail.spent_text}
      </About>
      <div className="home-do">
        {moving ? (
          <MoveForm
            category={category}
            month={view}
            lacks={detail.overspent.text}
            onClose={() => settle(() => setMoving(false))}
          />
        ) : (
          <Cover detail={detail} act={settle} onOther={() => setMoving(true)} />
        )}
      </div>
      <ThisMonth category={category} month={month} />
    </>
  );
}

function Underfunded({ category, month, settle }: CategoryProps) {
  const { id, name, to_fund, target } = category;
  const detail = useRead("get_category", { category: id, month }).data;
  if (!detail) return null;
  return (
    <>
      <About kind="Target to fund" name={name} figure={to_fund} tone="need">
        Target: {target?.text}
      </About>
      <div className="home-do">
        <Fund detail={detail} act={settle} />
      </div>
      <ThisMonth category={category} month={month} />
    </>
  );
}

/** What counted in the category this month. The first ones: Spending has them all. */
const SHOWN = 4;

function ThisMonth({ category, month }: Omit<CategoryProps, "settle">) {
  const { id, name } = category;
  const { words, lines, problem } = useMonthLines(id, month);
  return (
    <>
      <GroupHeading
        name={`This month in ${name}`}
        words={words}
        action={
          lines.length > SHOWN && <Link to={spendingAt({ category: id, month })}>All of them</Link>
        }
      />
      <ul>
        {lines.slice(0, SHOWN).map((line) => (
          <li key={line.id}>
            <Row columns="auto minmax(0, 1fr) auto" gap={10} to={line.to}>
              <RowName>
                <span className="home-name">{line.name}</span>
              </RowName>
              <RowWords>{line.words}</RowWords>
              <RowFigure>{line.figure}</RowFigure>
            </Row>
          </li>
        ))}
      </ul>
      {problem && <Hint>{problem.message}</Hint>}
    </>
  );
}

/** A transaction that needs a category. Choosing one settles it. */
function Sort({ one, settle }: { readonly one: TransactionView; readonly settle: Settle }) {
  const { id, title, amount, account, lines, transfer } = one;
  const day = useDay(one.date)?.short;
  const run = useWrite();
  const options = useCategoryOptions(!transfer, one);
  const isSplit = lines.length > 1;
  return (
    <>
      <About kind="Needs a category" name={title} figure={amount}>
        {`${day} · ${account.name}`}
      </About>
      <div className="home-do">
        <div>
          <Lead>
            {isSplit ? "It is split, and a part of it has no category." : "Put it in a category"}
          </Lead>
          <Actions>
            {!isSplit && (
              <Select
                look="line"
                label="Category"
                placeholder="Choose one"
                minWidth={220}
                options={options}
                value={null}
                onChange={(category) =>
                  settle(() => run("edit_transaction", { transaction: id, category }))
                }
              />
            )}
            <LinkButton icon="receipt" to={spendingAt({ open: id })}>
              Open it in Spending
            </LinkButton>
          </Actions>
        </div>
      </div>
    </>
  );
}

interface ToReconcileProps {
  readonly account: AccountView;
  readonly settle: Settle;
}

function ToReconcile({ account, settle }: ToReconcileProps) {
  const check = useReconcile(account, () => settle(() => {}));
  return (
    <>
      <About kind="Reconcile" name={account.name} figure={account.balance}>
        {account.reconciled_text}
      </About>
      <div className="home-do">
        <div role={check.differs ? "alert" : undefined}>
          {check.differs && <Lead need>It differs by {unsigned(check.differs.by.text)}</Lead>}
          <ReconcileWords check={check} />
        </div>
        <ReconcileForm check={check} />
        <Actions>
          <LinkButton icon="arrow" to={accountAt(account.id)}>
            Open the account
          </LinkButton>
        </Actions>
      </div>
    </>
  );
}
