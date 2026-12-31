import { type KeyboardEvent, useId, useLayoutEffect, useRef, useState } from "react";
import { classes } from "./classes";
import { Dialog } from "./Dialog";
import { Icon } from "./Icon";
import { Square } from "./Square";
import type { Amount } from "./types";
import "./SearchDialog.css";

export interface Hit {
  readonly id: string;
  readonly name: string;
  /** Its group, or what it is. */
  readonly words: string;
  readonly colour?: string;
  readonly figure?: Amount;
}

export interface HitSection<Found extends Hit = Hit> {
  readonly title: string;
  readonly hits: readonly Found[];
}

interface SearchDialogProps<Found extends Hit> {
  readonly text: string;
  readonly onText: (text: string) => void;
  /** What was found, in sections. One with no hits is not drawn. */
  readonly sections: readonly HitSection<Found>[];
  readonly onOpen: (hit: Found) => void;
  /** Ctrl Enter. */
  readonly onTransactions: (hit: Found) => void;
  readonly onClose: () => void;
}

/** Ctrl K: categories and accounts as you type, with their figure. */
export function SearchDialog<Found extends Hit>(props: SearchDialogProps<Found>) {
  const { text, onText, sections, onOpen, onTransactions, onClose } = props;
  const id = useId();
  const list = useRef<HTMLDivElement>(null);
  const [lit, setLit] = useState(0);
  const hits = sections.flatMap((section) => section.hits);
  const at = Math.min(lit, Math.max(0, hits.length - 1));

  // biome-ignore lint/correctness/useExhaustiveDependencies: `at` decides what is in view
  useLayoutEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView?.({ block: "nearest" });
  }, [at]);

  const onKeyDown = (event: KeyboardEvent) => {
    const hit = hits[at];
    if (event.key === "ArrowDown") setLit(Math.min(at + 1, hits.length - 1));
    else if (event.key === "ArrowUp") setLit(Math.max(at - 1, 0));
    else if (event.key === "Enter" && hit) (event.ctrlKey ? onTransactions : onOpen)(hit);
    else return;
    event.preventDefault();
  };

  let index = -1;
  return (
    <Dialog label="Search" onClose={onClose}>
      <div className="search-line">
        <Icon name="search" size={20} />
        <input
          role="combobox"
          aria-label="Search"
          aria-expanded={hits.length > 0}
          aria-controls={`${id}-list`}
          aria-activedescendant={hits.length > 0 ? `${id}-${at}` : undefined}
          aria-autocomplete="list"
          placeholder="A category or an account"
          value={text}
          autoFocus
          autoComplete="off"
          spellCheck={false}
          onKeyDown={onKeyDown}
          onChange={(event) => {
            setLit(0);
            onText(event.target.value);
          }}
        />
        <kbd>Esc</kbd>
      </div>
      <div ref={list} id={`${id}-list`} role="listbox" aria-label="Found" className="hits">
        {sections
          .filter((section) => section.hits.length > 0)
          .map((section) => (
            // biome-ignore lint/a11y/useSemanticElements: a group of options has no element
            <div key={section.title} role="group" aria-label={section.title}>
              <p className="hits-title" aria-hidden="true">
                {section.title}
              </p>
              {section.hits.map((hit) => {
                index += 1;
                const own = index;
                return (
                  // biome-ignore lint/a11y/useKeyWithClickEvents: the keys are the field's
                  // biome-ignore lint/a11y/useFocusableInteractive: as above
                  <div
                    key={hit.id}
                    id={`${id}-${own}`}
                    role="option"
                    aria-selected={own === at}
                    className="hit"
                    onClick={(event) => (event.ctrlKey ? onTransactions : onOpen)(hit)}
                  >
                    <b>
                      {hit.colour && <Square colour={hit.colour} />}
                      {hit.name}
                    </b>
                    <span>{hit.words}</span>
                    <span
                      className={classes(
                        "hit-figure",
                        hit.figure && hit.figure.milli < 0 && "debt",
                      )}
                    >
                      {hit.figure?.text}
                    </span>
                  </div>
                );
              })}
            </div>
          ))}
        {hits.length === 0 && text.trim() !== "" && (
          <p className="hits-none">Nothing has this name.</p>
        )}
      </div>
      <div className="search-keys">
        <span>
          <b>↑ ↓</b> move
        </span>
        <span>
          <b>Enter</b> open
        </span>
        <span>
          <b>Ctrl Enter</b> see its transactions
        </span>
      </div>
    </Dialog>
  );
}
