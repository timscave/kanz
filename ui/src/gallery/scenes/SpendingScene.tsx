import { type ReactNode, useState } from "react";
import { Page, PageHeader } from "../../frame/Page";
import { Actions, Band, BandTitle, Hint, Lines } from "../../parts/Band";
import { Bar, Filters } from "../../parts/Bar";
import { Button } from "../../parts/Button";
import { ClearedMark } from "../../parts/ClearedMark";
import { classes } from "../../parts/classes";
import { AmountField, DateField, SearchField, Segmented, TextField } from "../../parts/Fields";
import { ColumnHeading } from "../../parts/GroupHeading";
import { Icon } from "../../parts/Icon";
import { Notice } from "../../parts/Notice";
import { Row, RowFigure, RowName, RowWords } from "../../parts/Row";
import { Select } from "../../parts/Select";
import { Square } from "../../parts/Square";
import { VirtualList } from "../../parts/VirtualList";
import { accounts, categories, dayText, type MockTransaction, transactions } from "../sample";
import "../../screens/transaction/transaction.css";
import "./scenes.css";

const COLUMNS = "64px 12px 186px 210px minmax(0, 1fr) 124px 92px";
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
      <ClearedMark cleared={one.cleared} />
      <RowName>{one.payee}</RowName>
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
      <RowWords>{one.memo}</RowWords>
      <span className="transaction-account">{one.account}</span>
      <RowFigure>{one.amount.text}</RowFigure>
    </Row>
  );
}

interface SpendingSceneProps {
  readonly notice?: boolean;
  readonly items?: readonly MockTransaction[];
  readonly band?: (onClose: () => void) => ReactNode;
}

/** The sample's transactions over and over, as many as five years have. */
export const MANY: readonly MockTransaction[] = Array.from({ length: 30_000 }, (_, id) => ({
  ...(transactions[id % transactions.length] as MockTransaction),
  id,
}));

/** The Spending mocks, made of the parts. */
export function SpendingScene({ notice, band, items = transactions }: SpendingSceneProps) {
  const [show, setShow] = useState<"all" | "none" | "open">("all");
  const [text, setText] = useState("");
  const [account, setAccount] = useState(ALL);
  const [month, setMonth] = useState("December");
  const [told, setTold] = useState(notice);
  const [open, setOpen] = useState(true);
  const [selected, setSelected] = useState<number>();
  return (
    <Page band={open && band?.(() => setOpen(false))}>
      <PageHeader
        title="Spending"
        figures={[
          { value: "48\u202f070.00", words: "in the budget accounts" },
          { value: "48\u202f275.00", words: "cleared" },
          { value: "\u2212205.00", words: "not cleared yet" },
        ]}
      />
      <Bar
        actions={
          <>
            <SearchField label="Search payee, memo or category" value={text} onChange={setText} />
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
            { id: "open", name: "Not cleared", count: 2 },
          ]}
          value={show}
          onChange={setShow}
        />
      </Bar>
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
            span={5}
            heads={[{ name: "Account" }, { name: "Amount", end: true }]}
          />
        )}
        row={(one, index) => (
          <TransactionRow
            one={one}
            before={items[index - 1]}
            selected={one.id === selected}
            onOpen={() => setSelected(one.id)}
          />
        )}
      />
      {told && (
        <Notice
          did={"Added \u2212120.00 at Marché central in Groceries"}
          stays={600_000}
          onUndo={() => setTold(false)}
          onDismiss={() => setTold(false)}
        />
      )}
    </Page>
  );
}

const startsMonth = (_: MockTransaction, before: MockTransaction | undefined) => !before;

const PAYEES = ["Café du coin", "Café de la gare", "Cafétéria", "Marché central", "Taxi"].map(
  (name) => ({
    id: name,
    name,
    words: name.startsWith("Caf") ? "usually Eating out" : undefined,
  }),
);
const CLEARED = ["Not yet", "Yes"].map((name) => ({ id: name, name }));

export function TransactionForm({ onClose }: { readonly onClose: () => void }) {
  const [kind, setKind] = useState<"spending" | "income" | "transfer">("spending");
  const [sum, setSum] = useState("45.00");
  const [payee, setPayee] = useState<string>();
  const [category, setCategory] = useState<string>();
  const [date, setDate] = useState("2026-12-15");
  const [account, setAccount] = useState("Cash");
  const [memo, setMemo] = useState("");
  const [cleared, setCleared] = useState("Not yet");
  return (
    <Band
      label="New transaction"
      columns="clamp(224px, 18.44vw, 236px) minmax(0, 1fr) clamp(150px, 15.32vw, 196px)"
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
          <Select
            label="Payee"
            placeholder=""
            options={PAYEES}
            value={payee ?? null}
            newName={payee}
            onChange={(id) => setPayee(String(id))}
            onNew={setPayee}
            newWords={(typed) => `Add “${typed}” as a new payee`}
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
          <TextField label="Memo" placeholder="Optional" value={memo} onChange={setMemo} />
          <Select
            label="Cleared"
            options={CLEARED}
            value={cleared}
            onChange={(id) => setCleared(String(id))}
          />
        </div>
        <Hint>
          The amount takes a sum too, like 120+35.50. A known payee brings its usual category.
        </Hint>
      </div>
      <div>
        <Actions>
          <Button look="dark">Add</Button>
          <Button look="quiet" onClick={onClose}>
            Cancel
          </Button>
        </Actions>
        <Actions>
          <Button look="quiet">Split over categories</Button>
        </Actions>
      </div>
    </Band>
  );
}

export function ReconcileForm({ onClose }: { readonly onClose: () => void }) {
  const [balance, setBalance] = useState("1\u202f920.00");
  const open = transactions.filter((one) => one.cleared === "no");
  return (
    <Band label="Reconcile Cash" columns="270px minmax(0, 1fr) 236px" onClose={onClose}>
      <div>
        <BandTitle title="Reconcile Cash" />
        <Hint>
          Count what is really in Cash. The app has <b>1{"\u202f"}955.00</b> cleared.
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
          <Button look="dark" type="submit">
            Check
          </Button>
          <Button look="quiet" onClick={onClose}>
            Cancel
          </Button>
        </Actions>
        <Hint>When it matches, the cleared transactions are locked.</Hint>
      </form>
      <Lines
        title="Not cleared yet"
        words={`${open.length} transactions`}
        lines={open.map((one) => ({
          id: one.id,
          name: one.payee,
          words: `${one.day} Dec`,
          figure: one.amount.text,
        }))}
      />
    </Band>
  );
}
