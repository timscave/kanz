import { type ReactNode, useState } from "react";
import { Actions, Facts, Hint, Lead, Lines } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { Drawer } from "../../parts/Drawer";
import { AmountField, DateField, Segmented, TextField } from "../../parts/Fields";
import { openRow } from "../../parts/focus";
import { LoanTerms } from "../../parts/LoanTerms";
import { Modal } from "../../parts/Modal";
import { MonthField } from "../../parts/MonthField";
import { Popover } from "../../parts/Popover";
import { Says } from "../../parts/Says";
import { Select } from "../../parts/Select";
import { SuggestField } from "../../parts/SuggestField";
import { accounts, categories, dayText, type MockCategory, transactions } from "../sample";
import { BudgetScene, COVER } from "./BudgetScene";
import { SpendingScene, TITLES } from "./SpendingScene";

/** What is open in the scene when it starts. */
type Starts = "goal" | "assign" | "move" | "refused" | ModalName;
type ModalName = "question" | "transaction" | "terms" | "split" | "unready";

const OPTIONS = categories.map(({ name, colour, available }) => ({
  id: name,
  name,
  colour,
  words: available.text,
}));
const ACCOUNTS = accounts.map(({ name, balance }) => ({ id: name, name, words: balance.text }));
const MONTHS = [
  { month: "2027-06", text: "Jun 2027" },
  { month: "2027-07", text: "Jul 2027" },
];

interface Closes {
  readonly onClose: () => void;
}

interface CategoryDrawerProps extends Closes {
  readonly category: MockCategory;
  readonly beside: boolean;
  readonly onOpen: (what: Starts) => void;
}

function CategoryDrawer({ category, beside, onOpen, onClose }: CategoryDrawerProps) {
  const { name, group, assigned, activity, available } = category;
  const lines = transactions.filter((one) => one.category?.name === name);
  const isBad = available.milli < 0;
  return (
    <Drawer
      title={name}
      words={group}
      figure={available.text}
      tone={isBad ? "bad" : undefined}
      beside={beside}
      onClose={onClose}
    >
      <section>
        <Facts
          facts={[
            ["Assigned", assigned.text],
            ["Activity", activity.text],
          ]}
        />
        <Hint>Target: 600.00 every month</Hint>
        <Actions>
          <Button onClick={() => onOpen("assign")}>Assign</Button>
          <Button onClick={() => onOpen("move")}>Move money</Button>
          <Button look="minor" icon="home">
            Pin to Home
          </Button>
        </Actions>
      </section>
      {isBad && (
        <section>
          <Lead>Cover 120.00 from</Lead>
          <Actions>
            {COVER.map((from) => (
              <Button
                key={from}
                figure={categories.find((one) => one.name === from)?.available.text}
              >
                {from}
              </Button>
            ))}
            <Button onClick={() => onOpen("move")}>Another category</Button>
          </Actions>
          <Hint>Left as it is, it comes out of January’s Ready to assign.</Hint>
        </section>
      )}
      <Lines
        title="This month"
        words={`${lines.length} transactions`}
        lines={lines.map((one) => ({
          id: one.id,
          name: one.title,
          words: `${one.day} Dec · ${one.account}`,
          figure: one.amount.text,
        }))}
      />
      <Actions>
        <Button onClick={() => onOpen("goal")}>Change the goal</Button>
        <Button onClick={() => onOpen("transaction")}>Add a transaction</Button>
      </Actions>
    </Drawer>
  );
}

/** A form in the drawer of what it changes. Esc and Cancel go back to it. */
function GoalDrawer({ category, onClose }: Closes & { readonly category: MockCategory }) {
  const [amount, setAmount] = useState("7\u202f000.00");
  const [month, setMonth] = useState<string | undefined>("2027-06");
  const [from, setFrom] = useState<string | number>("Emergency fund");
  return (
    <Drawer
      title={`Change ${category.name}`}
      words={category.group}
      onClose={onClose}
      onSubmit={onClose}
      foot={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button look="main" type="submit">
            Save changes
          </Button>
        </>
      }
    >
      <AmountField label="Amount" value={amount} unit="MAD" onChange={setAmount} autoFocus />
      <MonthField label="Due" months={MONTHS} value={month} onChange={setMonth} />
      <Select label="Covered from" options={OPTIONS} value={from} onChange={setFrom} />
      <Says text="429.00 a month from now to Jun 2027." />
      <Actions apart>
        <Button look="danger" icon="trash">
          Remove the goal
        </Button>
      </Actions>
    </Drawer>
  );
}

interface AmountPopoverProps extends Closes {
  readonly name: string;
  readonly wrong?: boolean;
}

function AssignPopover({ name, wrong, onClose }: AmountPopoverProps) {
  const [amount, setAmount] = useState(wrong ? "12o" : "120.00");
  return (
    <Popover
      title={`Assign to ${name}`}
      anchor={openRow}
      onClose={onClose}
      onSubmit={onClose}
      foot={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button look="main" type="submit">
            Assign
          </Button>
        </>
      }
    >
      <AmountField
        look="line"
        label="Amount to assign"
        value={amount}
        unit="MAD"
        onChange={setAmount}
        error={wrong && amount === "12o" ? "Type an amount, such as 120.50." : undefined}
        autoFocus
      />
      <Says text={"1\u202f130.00 is left in Ready to assign."} />
    </Popover>
  );
}

function MovePopover({ name, onClose }: AmountPopoverProps) {
  const [amount, setAmount] = useState("120.00");
  const [from, setFrom] = useState<string | number>("Vacation");
  return (
    <Popover
      title={`Move money to ${name}`}
      anchor={openRow}
      onClose={onClose}
      onSubmit={onClose}
      foot={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button look="main" type="submit">
            Move
          </Button>
        </>
      }
    >
      <AmountField label="Amount" value={amount} unit="MAD" onChange={setAmount} autoFocus />
      <Select label="From" options={OPTIONS} value={from} onChange={setFrom} />
    </Popover>
  );
}

/** The foot of a form: the way out, then what commits it. */
function Foot({ commit, why, onClose }: Closes & { readonly commit: string; why?: string }) {
  return (
    <>
      <Button onClick={onClose}>Cancel</Button>
      <Button look="main" type="submit" disabled={why !== undefined} why={why}>
        {commit}
      </Button>
    </>
  );
}

function TransactionModal({ parts = 0, onClose }: Closes & { readonly parts?: number }) {
  const [kind, setKind] = useState<"spending" | "income" | "transfer">("spending");
  const [amount, setAmount] = useState("");
  const [title, setTitle] = useState("");
  const [category, setCategory] = useState<string | number | null>(null);
  const [date, setDate] = useState("2026-12-15");
  const [account, setAccount] = useState<string | number>("Cash");
  return (
    <Modal
      title="New transaction"
      onClose={onClose}
      onSubmit={onClose}
      foot={<Foot commit="Add" onClose={onClose} />}
    >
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
        value={amount}
        unit="MAD"
        onChange={setAmount}
        autoFocus
      />
      <SuggestField
        label="Title"
        placeholder="Optional"
        options={TITLES}
        value={title}
        onChange={setTitle}
      />
      <Select label="Category" options={OPTIONS} value={category} onChange={setCategory} />
      {categories.slice(0, parts).map((one) => (
        <AmountField
          key={one.name}
          label={one.name}
          value={one.assigned.text}
          onChange={() => {}}
        />
      ))}
      <DateField
        label="Date"
        value={date}
        text={date === "2026-12-15" ? "Today, 15 Dec" : date}
        onChange={setDate}
      />
      <Select label="Account" options={ACCOUNTS} value={account} onChange={setAccount} />
    </Modal>
  );
}

function TermsModal({ onClose }: Closes) {
  const [terms, setTerms] = useState({
    kind: "interest" as const,
    rate: "6.5",
    payment: "1450",
    day: "5",
    who: "Bank",
  });
  return (
    <Modal
      title="The terms of Car loan"
      width={660}
      onClose={onClose}
      onSubmit={onClose}
      foot={<Foot commit="Save changes" onClose={onClose} />}
    >
      <LoanTerms
        value={terms}
        onChange={(next) => setTerms({ ...terms, ...next, kind: "interest" })}
        currency="MAD"
        keepsKind
        startAt="payment"
      />
      <Says text="The last payment is in Mar 2030." />
    </Modal>
  );
}

function UnreadyModal({ onClose }: Closes) {
  const [name, setName] = useState("");
  return (
    <Modal
      title="Add account"
      width={380}
      onClose={onClose}
      onSubmit={onClose}
      foot={
        <Foot
          commit="Add account"
          why={name.trim() === "" ? "It needs a name" : undefined}
          onClose={onClose}
        />
      }
    >
      <TextField label="Name" value={name} onChange={setName} autoFocus />
    </Modal>
  );
}

/** A question has no field, so the modal has the focus and Enter answers nothing. */
function QuestionModal({ onClose }: Closes) {
  return (
    <Modal
      title="Disconnect from the main server?"
      width={380}
      onClose={onClose}
      foot={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button look="main" onClick={onClose}>
            Disconnect
          </Button>
        </>
      }
    >
      <p>The budget stays on this computer, and what is changed here goes nowhere else.</p>
    </Modal>
  );
}

const MODALS: Readonly<Record<ModalName, (onClose: () => void) => ReactNode>> = {
  question: (onClose) => <QuestionModal onClose={onClose} />,
  transaction: (onClose) => <TransactionModal onClose={onClose} />,
  split: (onClose) => <TransactionModal parts={12} onClose={onClose} />,
  terms: (onClose) => <TermsModal onClose={onClose} />,
  unready: (onClose) => <UnreadyModal onClose={onClose} />,
};
const isModal = (what: Starts | undefined): what is ModalName =>
  what !== undefined && what in MODALS;

interface OpenSceneProps {
  /** The category that is open. */
  readonly open?: string;
  readonly starts?: Starts;
}

/** Budget with a drawer, and what opens over it. */
export function OpenScene({ open, starts }: OpenSceneProps) {
  const [what, setWhat] = useState(starts);
  const [name, setName] = useState(open ?? "");
  const close = () => setWhat(undefined);
  return (
    <BudgetScene
      open={open}
      drawer={({ category, beside, onClose }) =>
        what === "goal" ? (
          <GoalDrawer key={`${category.name} goal`} category={category} onClose={close} />
        ) : (
          <CategoryDrawer
            key={category.name}
            category={category}
            beside={beside}
            onOpen={(next) => {
              setName(category.name);
              setWhat(next);
            }}
            onClose={onClose}
          />
        )
      }
      over={
        <>
          {(what === "assign" || what === "refused") && (
            <AssignPopover name={name} wrong={what === "refused"} onClose={close} />
          )}
          {what === "move" && <MovePopover name={name} onClose={close} />}
          {isModal(what) && MODALS[what](close)}
        </>
      }
    />
  );
}

/** A long list that the arrows walk, with a drawer that follows and has a foot. */
export function TransactionDrawerScene({ notice }: { readonly notice?: boolean }) {
  return (
    <SpendingScene
      notice={notice}
      drawer={({ one, beside, onClose }) => (
        <Drawer
          key={one.id}
          title={one.title}
          words={`${dayText(one.day)}, ${one.account}`}
          figure={one.amount.text}
          beside={beside}
          onClose={onClose}
          foot={<Button look="main">Change it</Button>}
        >
          <Facts facts={[["Category", one.category?.name ?? "None"]]} />
          <Lines
            title="The same title before"
            lines={transactions.map((other) => ({
              id: other.id,
              name: other.title,
              words: dayText(other.day),
              figure: other.amount.text,
            }))}
          />
          <Actions apart>
            <Button look="danger" icon="trash">
              Delete
            </Button>
          </Actions>
        </Drawer>
      )}
    />
  );
}
