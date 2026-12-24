import { Button, IconButton } from "../../parts/Button";
import { AmountField } from "../../parts/Fields";
import { Select, type SelectOption } from "../../parts/Select";
import type { Part } from "./fields";

const LEAST = 2;

/** Two empty lines, the first with the category that was chosen. */
export const splitFrom = (category: number | null): readonly Part[] =>
  [category, null].map((of, id) => ({ id, category: of, amount: "", memo: "" }));

interface SplitLinesProps {
  readonly parts: readonly Part[];
  readonly options: readonly SelectOption[];
  readonly onChange: (parts: readonly Part[]) => void;
}

/** What stands in place of the category: a category and an amount a line. */
export function SplitLines({ parts, options, onChange }: SplitLinesProps) {
  const change = (id: number, fields: Partial<Part>) =>
    onChange(parts.map((part) => (part.id === id ? { ...part, ...fields } : part)));
  const add = () => {
    const id = Math.max(...parts.map((part) => part.id)) + 1;
    onChange([...parts, { id, category: null, amount: "", memo: "" }]);
  };
  return (
    // biome-ignore lint/a11y/useSemanticElements: a fieldset cannot scroll in the band
    <div className="split" role="group" aria-label="Categories">
      <ul>
        {parts.map(({ id, category, amount, memo }, index) => (
          <li key={id}>
            <Select
              look="line"
              label={`Category ${index + 1}`}
              options={options}
              value={category}
              onChange={(chosen) => change(id, { category: Number(chosen) })}
              onClear={() => change(id, { category: null })}
            />
            <AmountField
              look="line"
              label={`Amount ${index + 1}`}
              value={amount}
              onChange={(typed) => change(id, { amount: typed })}
            />
            {parts.length > LEAST && (
              <IconButton
                icon="plus"
                turned
                size={14}
                label={`Remove line ${index + 1}`}
                onClick={() => onChange(parts.filter((part) => part.id !== id))}
              />
            )}
            {memo && <span className="split-memo">{memo}</span>}
          </li>
        ))}
      </ul>
      <Button look="quiet" icon="plus" onClick={add}>
        Add a line
      </Button>
    </div>
  );
}
