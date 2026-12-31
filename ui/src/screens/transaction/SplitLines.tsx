import { useLayoutEffect, useRef } from "react";
import { IconButton } from "../../parts/Button";
import { AmountField } from "../../parts/Fields";
import { Select, type SelectOption } from "../../parts/Select";
import type { Part } from "./fields";

const LEAST = 2;

/** Two empty lines, the first with the category that was chosen. */
export const splitFrom = (category: number | null): readonly Part[] =>
  [category, null].map((of, id) => ({ id, category: of, amount: "", memo: "" }));

/** The same lines and an empty one. */
export const withLine = (parts: readonly Part[]): readonly Part[] => {
  const id = Math.max(...parts.map((part) => part.id)) + 1;
  return [...parts, { id, category: null, amount: "", memo: "" }];
};

interface SplitLinesProps {
  readonly parts: readonly Part[];
  readonly options: readonly SelectOption[];
  readonly onChange: (parts: readonly Part[]) => void;
}

/** What stands in place of the category: a category and an amount a line. */
export function SplitLines({ parts, options, onChange }: SplitLinesProps) {
  const change = (id: number, fields: Partial<Part>) =>
    onChange(parts.map((part) => (part.id === id ? { ...part, ...fields } : part)));
  // One that is added comes into view, with the button that adds the next.
  const lines = useRef<HTMLUListElement>(null);
  const count = useRef(parts.length);
  useLayoutEffect(() => {
    if (parts.length > count.current) {
      lines.current?.lastElementChild?.scrollIntoView?.({ block: "nearest" });
    }
    count.current = parts.length;
  }, [parts.length]);
  return (
    // biome-ignore lint/a11y/useSemanticElements: the heads over the columns are no legend
    <div className="split" role="group" aria-label="Categories">
      <p className="split-heads" aria-hidden="true">
        <span>Category</span>
        <span>Amount</span>
      </p>
      <ul ref={lines}>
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
    </div>
  );
}
