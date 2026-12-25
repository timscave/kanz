import { type FormEvent, type ReactNode, useState } from "react";
import { Actions, Hint, Lead } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { AmountField } from "../../parts/Fields";
import { Select, type SelectOption } from "../../parts/Select";
import {
  type CategoryView,
  type MonthView,
  type Outcome,
  type Preview,
  type Problem,
  type Sent,
  useAmount,
  useOpened,
  usePreview,
  useSettings,
  useUnsaved,
  useWrite,
} from "../../store";

/** The number Ready to assign has where a category can be named. */
const READY = 0;

const said = (problem: Problem | undefined): string | undefined =>
  problem && [problem.message, problem.next].filter(Boolean).join(" ");

/** What a write would leave where it gives and where it takes. */
export function Leaves({ of }: { readonly of: Preview }) {
  const text = of.result?.leaves ?? said(of.problem);
  return (
    <div role="status" className="leaves">
      {text && <Hint>{text}</Hint>}
    </div>
  );
}

function useCommit(send: () => Sent, onDone: () => void) {
  return async () => {
    const sent = send();
    const outcome: Outcome | undefined = sent.predicted ? undefined : await sent;
    if (!outcome?.problem) onDone();
  };
}

interface LineProps {
  readonly onSave: () => void;
  readonly onCancel: () => void;
  readonly children: ReactNode;
}

function FormLine({ onSave, onCancel, commit, children }: LineProps & { commit: string }) {
  const submit = (event: FormEvent) => {
    event.preventDefault();
    onSave();
  };
  return (
    <form className="budget-form" onSubmit={submit}>
      <Actions>
        {children}
        <Button look="dark" type="submit">
          {commit}
        </Button>
        <Button look="quiet" onClick={onCancel}>
          Cancel
        </Button>
      </Actions>
    </form>
  );
}

/** What assigning `text` more to a category would do, for the form and for what is said beside it. */
export const useAssignPreview = (category: number, month: string, text: string): Preview => {
  const { amount } = useAmount(text);
  return usePreview("assign", amount && { category, add: text, month });
};

interface AssignFormProps {
  readonly category: CategoryView;
  readonly month: MonthView;
  /** The amount as it is typed. The band has it, as it says what it leaves. */
  readonly text: string;
  readonly onText: (text: string) => void;
  readonly onClose: () => void;
}

export function AssignForm({ category, month, text, onText, onClose }: AssignFormProps) {
  const { currency } = useSettings();
  const opened = useOpened();
  const run = useWrite();
  const { problem } = useAmount(text);
  const preview = useAssignPreview(category.id, month.month, text);
  const [tried, setTried] = useState<string>();
  useUnsaved(text.trim() !== "");
  const send = () =>
    run("assign", { category: category.id, add: text, month: month.month }, { basedOn: opened });
  const commit = useCommit(send, onClose);
  return (
    <>
      <Lead>
        Assign to {category.name}, from {month.ready_to_assign.amount.text} ready to assign
      </Lead>
      <FormLine
        commit="Assign"
        onCancel={onClose}
        onSave={() => {
          setTried(text);
          if (preview.result) commit();
        }}
      >
        <AmountField
          look="line"
          label="Amount to assign"
          value={text}
          unit={currency}
          onChange={onText}
          error={tried === text ? said(problem) : undefined}
          autoFocus
        />
      </FormLine>
    </>
  );
}

interface MoveFormProps {
  readonly category: CategoryView;
  readonly month: MonthView;
  /** What it lacks, as the amount to start from. */
  readonly lacks: string | undefined;
  readonly onClose: () => void;
}

/** Moves money to the category, or from it when it has some to give. */
export function MoveForm({ category, month, lacks, onClose }: MoveFormProps) {
  const { currency } = useSettings();
  const opened = useOpened();
  const run = useWrite();
  const { id, name, available } = category;
  const hasMoney = available.milli > 0;
  const [isTo, setTo] = useState(lacks !== undefined || !hasMoney);
  const [text, setText] = useState(lacks ?? "");
  const [other, setOther] = useState<number | null>(null);
  const [tried, setTried] = useState(false);
  useUnsaved(text !== (lacks ?? "") || other !== null);
  const { amount, problem } = useAmount(text);
  const input =
    amount && other !== null
      ? {
          from: isTo ? other : id,
          to: isTo ? id : other,
          amount: text,
          month: month.month,
        }
      : undefined;
  const preview = usePreview("move_money", input);
  const commit = useCommit(() => {
    if (!input) throw new Error("There is nothing to move.");
    return run("move_money", input, { basedOn: opened });
  }, onClose);

  const places: SelectOption[] = [
    { id: READY, name: "Ready to assign", words: month.ready_to_assign.amount.text },
    ...month.groups
      .flatMap((group) => group.categories)
      .filter((one) => one.id !== id && !one.hidden)
      .map((one) => ({
        id: one.id,
        name: one.name,
        words: one.available.text,
      })),
  ];
  const missing = tried
    ? (said(problem) ?? (other === null ? "Choose a category." : undefined))
    : undefined;
  return (
    <div>
      <Lead>
        Move money {isTo ? "to" : "from"} {name}
      </Lead>
      <FormLine
        commit="Move"
        onCancel={onClose}
        onSave={() => {
          setTried(true);
          if (preview.result) commit();
        }}
      >
        <AmountField
          look="line"
          label="Amount to move"
          value={text}
          unit={currency}
          onChange={(next) => {
            setText(next);
            setTried(false);
          }}
          autoFocus={lacks === undefined}
        />
        <Lead>{isTo ? "from" : "to"}</Lead>
        <Select
          look="line"
          label={isTo ? "The category that gives" : "The category that gets it"}
          options={places}
          value={other}
          onChange={(chosen) => {
            setOther(Number(chosen));
            setTried(false);
          }}
          placeholder="Choose one"
          autoFocus={lacks !== undefined}
        />
      </FormLine>
      {missing === undefined ? (
        <Leaves of={preview} />
      ) : (
        <div role="alert">
          <Hint>{missing}</Hint>
        </div>
      )}
      {hasMoney && (
        <Actions>
          <Button look="quiet" icon="swap" onClick={() => setTo(!isTo)}>
            Move money {isTo ? "from" : "to"} it instead
          </Button>
        </Actions>
      )}
    </div>
  );
}
