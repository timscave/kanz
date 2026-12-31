import { Fragment, type ReactNode, useState } from "react";
import { AmountField, DateField, TextField } from "../parts/Fields";
import { Select } from "../parts/Select";
import { SuggestField } from "../parts/SuggestField";
import { categories } from "./sample";

const STATES = ["Empty", "Filled", "In focus", "Refused", "Switched off"] as const;
type State = (typeof STATES)[number];

const OPTIONS = categories.map(({ name, colour }) => ({ id: name, name, colour }));
const TITLES = [{ id: "Taxi", name: "Taxi", words: "usually Taxi and bus" }];

interface Held {
  readonly value: string;
  readonly onChange: (value: string) => void;
  readonly disabled: boolean;
  readonly error: string | undefined;
}

interface Kind {
  readonly name: string;
  /** What it holds in every state but the empty one. */
  readonly filled: string;
  readonly refusal: string;
  readonly draw: (held: Held) => ReactNode;
}

const KINDS: readonly Kind[] = [
  {
    name: "A text",
    filled: "Cash",
    refusal: "There is one called Cash already.",
    draw: (held) => <TextField label="Name" placeholder="Optional" {...held} />,
  },
  {
    name: "An amount",
    filled: "120.00",
    refusal: "That is more than you owe.",
    draw: (held) => <AmountField label="Amount" unit="MAD" {...held} />,
  },
  {
    name: "The amount of a transaction",
    filled: "120.00",
    refusal: "Type an amount.",
    draw: (held) => (
      <AmountField look="big" label="Amount" placeholder="0.00" unit="MAD" {...held} />
    ),
  },
  {
    name: "An amount in a row",
    filled: "120.00",
    refusal: "Type an amount.",
    draw: (held) => <AmountField look="line" label="Amount in a row" unit="MAD" {...held} />,
  },
  {
    name: "A date",
    filled: "2026-12-15",
    refusal: "Choose a day up to today.",
    draw: (held) => <DateField label="Date" text="Today, 15 Dec" {...held} />,
  },
  {
    name: "One of a list",
    filled: "Groceries",
    refusal: "Choose another category.",
    draw: ({ value, onChange, ...held }) => (
      <Select
        label="Category"
        options={OPTIONS}
        value={value || null}
        onChange={(id) => onChange(String(id))}
        {...held}
      />
    ),
  },
  {
    name: "A text used before",
    filled: "Taxi",
    refusal: "Give it a title.",
    draw: (held) => (
      <SuggestField label="Title" placeholder="Optional" options={TITLES} {...held} />
    ),
  },
];

function Field({ kind, state }: { readonly kind: Kind; readonly state: State }) {
  const [value, setValue] = useState(state === "Empty" ? "" : kind.filled);
  return (
    <div className={state === "In focus" ? "in-focus" : undefined}>
      {kind.draw({
        value,
        onChange: setValue,
        disabled: state === "Switched off",
        error: state === "Refused" ? kind.refusal : undefined,
      })}
    </div>
  );
}

/** Each field in each state, a kind a line. */
export function FieldStates() {
  return (
    <div className="gallery-states">
      <span />
      {STATES.map((state) => (
        <b key={state}>{state}</b>
      ))}
      {KINDS.map((kind) => (
        <Fragment key={kind.name}>
          <span>{kind.name}</span>
          {STATES.map((state) => (
            <Field key={state} kind={kind} state={state} />
          ))}
        </Fragment>
      ))}
    </div>
  );
}
