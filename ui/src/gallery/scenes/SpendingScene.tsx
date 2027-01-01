import { type ReactNode, useState } from "react";
import { Page, PageHeader } from "../../frame/Page";
import { Bar, Filters } from "../../parts/Bar";
import { Button } from "../../parts/Button";
import { classes } from "../../parts/classes";
import { Actions, Hint } from "../../parts/Details";
import { Drawer } from "../../parts/Drawer";
import { AmountField, DateField, SearchField, Segmented } from "../../parts/Fields";
import { ColumnHeading } from "../../parts/GroupHeading";
import { Icon } from "../../parts/Icon";
import { Modal } from "../../parts/Modal";
import { Notice } from "../../parts/Notice";
import { Row, RowFigure, RowName } from "../../parts/Row";
import { Select } from "../../parts/Select";
import { Square } from "../../parts/Square";
import { SuggestField } from "../../parts/SuggestField";
import { VirtualList } from "../../parts/VirtualList";
import { SplitLines } from "../../screens/transaction/SplitLines";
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
  /** What is open over the page, such as a `Modal`. */
  readonly over?: (onClose: () => void) => ReactNode;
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
  const { notice, over, drawer, items = transactions } = props;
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
    <Page drawer={one && drawer?.({ one, beside, onClose: close })}>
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
      {open && over?.(() => setOpen(false))}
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

interface ClosesProps {
  readonly onClose: () => void;
}

/** Cancel, then what commits. */
const foot = (commit: string, onClose: () => void) => (
  <>
    <Button onClick={onClose}>Cancel</Button>
    <Button look="main" type="submit">
      {commit}
    </Button>
  </>
);

/** The fields of a transaction in the order they are typed. With `parts` it is split over as many lines. */
function Fields({ one, parts = 0 }: { readonly one?: MockTransaction; readonly parts?: number }) {
  const [kind, setKind] = useState<"spending" | "income" | "transfer">("spending");
  const [sum, setSum] = useState(one?.amount.text.replace("\u2212", "") ?? "");
  const [title, setTitle] = useState(one?.title ?? "");
  const [category, setCategory] = useState<string | number | null>(one?.category?.name ?? null);
  const [date, setDate] = useState("2026-12-15");
  const [account, setAccount] = useState<string | number>(one?.account ?? "Cash");
  const options = categories.map(({ name, colour, available }) => ({
    id: name,
    name,
    colour,
    words: available.text,
  }));
  return (
    <>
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
      <AmountField
        look="big"
        label="Amount"
        placeholder="0.00"
        value={sum}
        unit="MAD"
        onChange={setSum}
        autoFocus={!one}
      />
      <SuggestField
        label="Title"
        placeholder="Optional"
        options={TITLES}
        value={title}
        onChange={setTitle}
      />
      <section>
        {parts > 0 ? (
          <SplitLines
            parts={categories.slice(0, parts).map(({ assigned }, id) => ({
              id,
              category: id,
              amount: assigned.text,
              memo: "",
            }))}
            options={options.map((option, id) => ({ ...option, id }))}
            onChange={() => {}}
          />
        ) : (
          <Select label="Category" options={options} value={category} onChange={setCategory} />
        )}
        <Actions>
          {parts > 0 && (
            <Button look="minor" icon="plus">
              Add a line
            </Button>
          )}
          <Button look="minor" icon="split">
            {parts > 0 ? "Use one category" : "Split over categories"}
          </Button>
        </Actions>
      </section>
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
        onChange={setAccount}
      />
    </>
  );
}

export function NewTransaction({ parts, onClose }: ClosesProps & { readonly parts?: number }) {
  return (
    <Modal title="New transaction" onClose={onClose} onSubmit={onClose} foot={foot("Add", onClose)}>
      <Fields parts={parts} />
      <Hint>
        The amount takes a sum too, like 120+35.50. A title used before brings its category.
      </Hint>
    </Modal>
  );
}

/** The transaction that is open. The arrows walk the list and it follows. */
export function TransactionDrawer({ one, beside, onClose }: OpenTransaction) {
  return (
    <Drawer
      title={one.title}
      beside={beside}
      onClose={onClose}
      onSubmit={onClose}
      foot={foot("Save", onClose)}
    >
      <Fields one={one} />
      <Actions apart>
        <Button look="danger" icon="trash">
          Delete
        </Button>
      </Actions>
    </Drawer>
  );
}

export function ReconcileModal({ onClose }: ClosesProps) {
  const [balance, setBalance] = useState("1\u202f920.00");
  return (
    <Modal
      title="Reconcile Cash"
      onClose={onClose}
      onSubmit={onClose}
      foot={foot("Check", onClose)}
    >
      <Hint>
        Count what is really in Cash. The budget has <b>1{"\u202f"}750.00</b>.
      </Hint>
      <AmountField
        label="Real balance"
        value={balance}
        unit="MAD"
        onChange={setBalance}
        autoFocus
      />
    </Modal>
  );
}
