import { type FormEvent, type ReactNode, useEffect, useRef, useState } from "react";
import { Button } from "../../parts/Button";
import { Actions, Hint, Lead } from "../../parts/Details";
import { AmountField } from "../../parts/Fields";
import { Popover } from "../../parts/Popover";
import { Says } from "../../parts/Says";
import { Select, type SelectOption } from "../../parts/Select";
import {
  type CategoryView,
  type MonthView,
  type Preview,
  type Problem,
  type Sent,
  useAmount,
  useOpened,
  usePreview,
  useRead,
  useSettings,
  useUnsaved,
  useWrite,
} from "../../store";

/** `cover` moves money too, always to what is overspent. */
export type FormKind = "assign" | "move" | "cover";
/** The form that is open on the row of a category. */
export interface OpenForm {
  readonly kind: FormKind;
  readonly category: number;
  readonly month: string;
}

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

/**
 * Sends what a form writes, and is done when it is written. `refused` is why it was not. `quiet` is for a
 * form that shows that: once it is closed, the notice tells it.
 */
function useCommit(onDone: () => void) {
  const [refused, setRefused] = useState<Problem>();
  const isOpen = useRef(false);
  const isSending = useRef(false);
  useEffect(() => {
    isOpen.current = true;
    return () => {
      isOpen.current = false;
    };
  }, []);
  const commit = async (start: (quiet: () => boolean) => Sent) => {
    if (isSending.current) return;
    setRefused(undefined);
    const sent: Sent = start(() => sent.predicted === undefined && isOpen.current);
    if (sent.predicted) return onDone();
    isSending.current = true;
    const { problem } = await sent;
    isSending.current = false;
    if (!isOpen.current) return;
    if (problem) setRefused(problem);
    else onDone();
  };
  return { refused, commit, forget: () => setRefused(undefined) };
}

interface AmountPopoverProps {
  readonly category: CategoryView;
  readonly month: MonthView;
  /** What it lacks, as the amount to start from. */
  readonly lacks: string | undefined;
  /** The row of the category. */
  readonly anchor: () => Element | null;
  readonly onClose: () => void;
  /** It was written. */
  readonly onDone: () => void;
}

function AssignPopover({ category, month, lacks, anchor, onClose, onDone }: AmountPopoverProps) {
  const { id, name } = category;
  const { currency } = useSettings();
  const opened = useOpened();
  const run = useWrite();
  const [text, setText] = useState(lacks ?? "");
  const [tried, setTried] = useState<string>();
  const { amount, problem } = useAmount(text);
  const input = { category: id, add: text, month: month.month };
  const preview = usePreview("assign", amount && input);
  const { refused, commit, forget } = useCommit(onDone);
  useUnsaved(text.trim() !== "");
  return (
    <Popover
      title={`Assign to ${name}`}
      anchor={anchor}
      onClose={onClose}
      onSubmit={() => {
        setTried(text);
        if (preview.result) commit((quiet) => run("assign", input, { basedOn: opened, quiet }));
      }}
      foot={<Foot commit="Assign" onClose={onClose} />}
    >
      <AmountField
        look="line"
        label="Amount to assign"
        value={text}
        unit={currency}
        onChange={(next) => {
          setText(next);
          forget();
        }}
        error={tried === text ? said(problem) : undefined}
        autoFocus
      />
      <Says
        text={preview.result?.leaves ?? `${month.ready_to_assign.amount.text} is ready to assign.`}
        problem={refused ?? preview.problem}
      />
    </Popover>
  );
}

function Foot({ commit, onClose }: { readonly commit: string; readonly onClose: () => void }) {
  return (
    <>
      <Button onClick={onClose}>Cancel</Button>
      <Button look="main" type="submit">
        {commit}
      </Button>
    </>
  );
}

type MoveProps = Pick<AmountPopoverProps, "category" | "month" | "lacks">;

/** What is typed to move money to the category, or from it when it has some to give. */
function useMove({ category, month, lacks }: MoveProps) {
  const { id, available } = category;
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
  return {
    hasMoney,
    isTo,
    turn: () => setTo(!isTo),
    text,
    type: (next: string) => {
      setText(next);
      setTried(false);
    },
    places,
    other,
    choose: (chosen: SelectOption["id"]) => {
      setOther(Number(chosen));
      setTried(false);
    },
    input,
    preview: usePreview("move_money", input),
    /** To say what is missing once it was sent without it. */
    tryIt: () => setTried(true),
    wrongAmount: tried ? said(problem) : undefined,
    wrongPlace: tried && other === null ? "Choose a category." : undefined,
  };
}

function MovePopover(props: AmountPopoverProps & { readonly covers: boolean }) {
  const { category, lacks, covers, anchor, onClose, onDone } = props;
  const { name, available } = category;
  const { currency } = useSettings();
  const opened = useOpened();
  const run = useWrite();
  const move = useMove(props);
  const { isTo, input, preview } = move;
  const { refused, commit, forget } = useCommit(onDone);
  return (
    <Popover
      title={covers ? `Cover ${name}` : `Move money ${isTo ? "to" : "from"} ${name}`}
      anchor={anchor}
      onClose={onClose}
      onSubmit={() => {
        move.tryIt();
        if (input && preview.result) {
          commit((quiet) => run("move_money", input, { basedOn: opened, quiet }));
        }
      }}
      foot={<Foot commit={covers ? "Cover" : "Move"} onClose={onClose} />}
    >
      <AmountField
        label="Amount"
        value={move.text}
        unit={currency}
        onChange={(next) => {
          move.type(next);
          forget();
        }}
        error={move.wrongAmount}
        autoFocus={lacks === undefined}
      />
      <Select
        label={isTo ? "From" : "To"}
        options={move.places}
        value={move.other}
        onChange={(chosen) => {
          move.choose(chosen);
          forget();
        }}
        error={move.wrongPlace}
        autoFocus={lacks !== undefined}
      />
      <Says
        text={
          preview.result?.leaves ??
          (move.hasMoney ? `${available.text} is available in ${name}.` : undefined)
        }
        problem={refused ?? preview.problem}
      />
      {move.hasMoney && (
        <Actions>
          <Button
            look="minor"
            icon="swap"
            onClick={() => {
              move.turn();
              forget();
            }}
          >
            Move money {isTo ? "from" : "to"} it instead
          </Button>
        </Actions>
      )}
    </Popover>
  );
}

interface CategoryPopoverProps
  extends Pick<AmountPopoverProps, "month" | "anchor" | "onClose" | "onDone"> {
  readonly form: OpenForm;
}

/** Assign, Move money or Cover, on the row of the category. */
export function CategoryPopover({ form, ...props }: CategoryPopoverProps) {
  const { kind, category, month } = form;
  const { data } = useRead("get_category", { category, month });
  if (!data) return null;
  const { overspent, category: view } = data;
  const lacks = [overspent, view.to_fund].find((one) => one.milli > 0)?.text;
  const all = { ...props, category: view, lacks };
  if (kind === "assign") return <AssignPopover {...all} />;
  return <MovePopover {...all} covers={kind === "cover"} />;
}

interface MoveFormProps extends MoveProps {
  readonly onClose: () => void;
}

/** The same as a part of the page, for what is open on Home. */
export function MoveForm(props: MoveFormProps) {
  const { category, lacks, onClose } = props;
  const { currency } = useSettings();
  const opened = useOpened();
  const run = useWrite();
  const move = useMove(props);
  const { isTo, input, preview } = move;
  const { commit } = useCommit(onClose);
  const missing = move.wrongAmount ?? move.wrongPlace;
  return (
    <div>
      <Lead>
        Move money {isTo ? "to" : "from"} {category.name}
      </Lead>
      <FormLine
        commit="Move"
        onCancel={onClose}
        onSave={() => {
          move.tryIt();
          if (input && preview.result) commit(() => run("move_money", input, { basedOn: opened }));
        }}
      >
        <AmountField
          look="line"
          label="Amount to move"
          value={move.text}
          unit={currency}
          onChange={move.type}
          autoFocus={lacks === undefined}
        />
        <Lead>{isTo ? "from" : "to"}</Lead>
        <Select
          look="line"
          label={isTo ? "The category that gives" : "The category that gets it"}
          options={move.places}
          value={move.other}
          onChange={move.choose}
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
      {move.hasMoney && (
        <Actions>
          <Button look="minor" icon="swap" onClick={move.turn}>
            Move money {isTo ? "from" : "to"} it instead
          </Button>
        </Actions>
      )}
    </div>
  );
}

interface LineProps {
  readonly commit: string;
  readonly onSave: () => void;
  readonly onCancel: () => void;
  readonly children: ReactNode;
}

function FormLine({ onSave, onCancel, commit, children }: LineProps) {
  const submit = (event: FormEvent) => {
    event.preventDefault();
    onSave();
  };
  return (
    <form className="budget-form" onSubmit={submit}>
      <Actions>
        {children}
        <Button look="main" type="submit">
          {commit}
        </Button>
        <Button onClick={onCancel}>Cancel</Button>
      </Actions>
    </form>
  );
}
