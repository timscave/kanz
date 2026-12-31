import { type ReactNode, useState } from "react";
import { Page, PageHeader } from "../../frame/Page";
import { Actions, Band, BandTitle, Hint } from "../../parts/Band";
import { Bar, Filters } from "../../parts/Bar";
import { Button } from "../../parts/Button";
import { classes } from "../../parts/classes";
import { AmountField, DateField, SearchField, Segmented } from "../../parts/Fields";
import { ColumnHeading } from "../../parts/GroupHeading";
import { Icon } from "../../parts/Icon";
import { Notice } from "../../parts/Notice";
import { Row, RowFigure, RowName } from "../../parts/Row";
import { Select } from "../../parts/Select";
import { Square } from "../../parts/Square";
import { SuggestField } from "../../parts/SuggestField";
import { VirtualList } from "../../parts/VirtualList";
import { accounts, categories, dayText, type MockTransaction, transactions } from "../sample";
import "../../screens/transaction/transaction.css";
import "./scenes.css";

/** In `transaction.css`, by the width of the page. */
const COLUMNS = "var(--transaction-columns)";
const ALL = "All accounts";
const MONTHS = ["December", "November"].map((name) => ({ id: name, name }));

export function TransactionRow({
  one,
  before,
  selected,
  onOpen,
}: {
  readonly one: MockTransaction;
  readonly before?: MockTransaction;
  readonly selected?: boolean;
  readonly onOpen: () => void;
}) {
  const same = before?.day === one.day;
  const income = one.amount.milli > 0;
  return (
    <Row columns={COLUMNS} same={same} selected={selected} onOpen={onOpen}>
      <span className={classes("transaction-day", one.day === 15 && "today")}>
        {!same && dayText(one.day)}
      </span>
      <RowName>{one.title}</RowName>
      {one.category ? (
        <span className="transaction-category">
          <Square colour={one.category.colour} />
          {one.category.name}
        </span>
      ) : one.between ? (
        <span className="transaction-category other">
          <Icon name={one.between.icon} size={14} />
          {one.between.words}
        </span>
      ) : (
        <span className={classes("transaction-category", income ? "other" : "none")}>
          {income ? "Ready to assign" : "Needs a category"}
        </span>
      )}
      <span className="transaction-account">{one.account}</span>
      <RowFigure>{one.amount.text}</RowFigure>
    </Row>
  );
}

interface SpendingSceneProps {
  readonly notice?: boolean;
  readonly items?: readonly MockTransaction[];
  readonly band?: (onClose: () => void) => ReactNode;
  /** Draws the transaction that is open as a `Drawer`. */
  readonly drawer?: (open: OpenTransaction) => ReactNode;
}

export interface OpenTransaction {
  readonly one: MockTransaction;
  /** The arrows opened it, and go on in the list. */
  readonly beside: boolean;
  readonly onClose: () => void;
}

/** The sample's transactions over and over, as many as five years have. */
export const MANY: readonly MockTransaction[] = Array.from({ length: 30_000 }, (_, id) => ({
  ...(transactions[id % transactions.length] as MockTransaction),
  id,
}));

/** The Spending mocks, made of the parts. */
export function SpendingScene(props: SpendingSceneProps) {
  const { notice, band, drawer, items = transactions } = props;
  const [show, setShow] = useState<"all" | "none">("all");
  const [text, setText] = useState("");
  const [account, setAccount] = useState(ALL);
  const [month, setMonth] = useState("December");
  const [told, setTold] = useState(notice);
  const [open, setOpen] = useState(true);
  const [selected, setSelected] = useState(drawer && items[2]?.id);
  const [beside, setBeside] = useState(false);
  const one = items.find(({ id }) => id === selected);
  const close = () => setSelected(undefined);
  return (
    <Page
      band={open && band?.(() => setOpen(false))}
      drawer={one && drawer?.({ one, beside, onClose: close })}
    >
      <PageHeader
        title="Spending"
        figures={[{ value: "48\u202f070.00", words: "in the budget accounts" }]}
      />
      <Bar
        actions={
          <>
            <SearchField label="Search title, note or category" value={text} onChange={setText} />
            <Select
              look="bar"
              label="Account"
              options={[ALL, ...accounts.map(({ name }) => name)].map((name) => ({
                id: name,
                name,
              }))}
              value={account}
              onChange={(id) => setAccount(String(id))}
            />
            <Select
              look="bar"
              label="Month"
              options={MONTHS}
              value={month}
              onChange={(id) => setMonth(String(id))}
            />
          </>
        }
      >
        <Filters
          label="Show"
          options={[
            { id: "all", name: "All" },
            { id: "none", name: "Needs a category", count: 1 },
          ]}
          value={show}
          onChange={setShow}
        />
      </Bar>
      <div className="transactions">
        <VirtualList
          label="Transactions"
          items={items}
          keyOf={(one) => one.id}
          selected={selected}
          startsGroup={startsMonth}
          heading={() => (
            <ColumnHeading
              name="December"
              words="23 transactions"
              columns={COLUMNS}
              span={3}
              heads={[{ name: "Account" }, { name: "Amount", end: true }]}
            />
          )}
          row={(one, index) => (
            <TransactionRow
              one={one}
              before={items[index - 1]}
              selected={one.id === selected}
              onOpen={() => {
                setSelected(one.id);
                setBeside(false);
              }}
            />
          )}
          onWalk={
            drawer &&
            one &&
            ((next) => {
              setSelected(next.id);
              setBeside(true);
            })
          }
        />
      </div>
      {told && (
        <Notice
          did={"Added \u2212120.00 for Marché central in Groceries"}
          stays={600_000}
          onUndo={() => setTold(false)}
          onDismiss={() => setTold(false)}
        />
      )}
    </Page>
  );
}

const startsMonth = (_: MockTransaction, before: MockTransaction | undefined) => !before;

export const TITLES = [
  "Café du coin",
  "Café de la gare",
  "Cafétéria",
  "Marché central",
  "Taxi",
].map((name) => ({
  id: name,
  name,
  words: name.startsWith("Caf") ? "usually Eating out" : undefined,
}));

export function TransactionForm({ onClose }: { readonly onClose: () => void }) {
  const [kind, setKind] = useState<"spending" | "income" | "transfer">("spending");
  const [sum, setSum] = useState("45.00");
  const [title, setTitle] = useState("");
  const [category, setCategory] = useState<string>();
  const [date, setDate] = useState("2026-12-15");
  const [account, setAccount] = useState("Cash");
  return (
    <Band
      label="New transaction"
      columns="clamp(224px, 22.7cqi, 236px) minmax(0, 1fr) clamp(150px, 18.86cqi, 196px)"
      onClose={onClose}
    >
      <div>
        <BandTitle title="New transaction" />
        <Segmented
          label="Kind"
          options={[
            { id: "spending", name: "Spending" },
            { id: "income", name: "Income" },
            { id: "transfer", name: "Transfer" },
          ]}
          value={kind}
          onChange={setKind}
        />
        <AmountField look="big" label="Amount" value={sum} unit="MAD" onChange={setSum} autoFocus />
      </div>
      <div>
        <div className="transaction-form">
          <SuggestField
            label="Title"
            placeholder="Optional"
            options={TITLES}
            value={title}
            onChange={setTitle}
          />
          <Select
            label="Category"
            options={categories.map(({ name, colour, available }) => ({
              id: name,
              name,
              colour,
              words: available.text,
            }))}
            value={category ?? null}
            onChange={(id) => setCategory(String(id))}
          />
          <DateField
            label="Date"
            value={date}
            text={date === "2026-12-15" ? "Today, 15 Dec" : date}
            onChange={setDate}
          />
          <Select
            label="Account"
            options={accounts.map(({ name, balance }) => ({ id: name, name, words: balance.text }))}
            value={account}
            onChange={(id) => setAccount(String(id))}
          />
        </div>
        <Hint>
          The amount takes a sum too, like 120+35.50. A title used before brings its category.
        </Hint>
      </div>
      <div>
        <Actions>
          <Button look="main">Add</Button>
          <Button onClick={onClose}>Cancel</Button>
        </Actions>
        <Actions>
          <Button look="minor" icon="split">
            Split over categories
          </Button>
        </Actions>
      </div>
    </Band>
  );
}

export function ReconcileForm({ onClose }: { readonly onClose: () => void }) {
  const [balance, setBalance] = useState("1\u202f920.00");
  return (
    <Band
      label="Reconcile Cash"
      columns="clamp(224px, 33.3cqi, 340px) minmax(0, 1fr)"
      onClose={onClose}
    >
      <div>
        <BandTitle title="Reconcile Cash" />
        <Hint>
          Count what is really in Cash. The budget has <b>1{"\u202f"}750.00</b>.
        </Hint>
      </div>
      <form onSubmit={(event) => event.preventDefault()}>
        <Hint>Real balance</Hint>
        <Actions>
          <AmountField
            look="line"
            label="Real balance"
            value={balance}
            unit="MAD"
            onChange={setBalance}
            autoFocus
          />
          <Button look="main" type="submit">
            Check
          </Button>
          <Button onClick={onClose}>Cancel</Button>
        </Actions>
      </form>
    </Band>
  );
}
