import { useCallback, useLayoutEffect, useRef } from "react";
import { useNavigate, useSearchParams } from "react-router";
import { conflictsAt } from "../../frame/addresses";
import { Page, PageHeader } from "../../frame/Page";
import { Actions, Band } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { EmptyState } from "../../parts/EmptyState";
import { capital } from "../../parts/formats";
import { Row } from "../../parts/Row";
import { VirtualList } from "../../parts/VirtualList";
import { type Conflict, useConflicts } from "../../store";
import { AboutConflict, Sides, wordsOf } from "./Choice";
import { nextTo, useOpenConflict } from "./useOpenConflict";
import "./Conflicts.css";

const WAIT = "These changes are not in the budget. They wait for your choice.";
const NONE = "There are no conflicts. A change that waits for your choice comes here.";
const COLUMNS = "var(--conflict-columns)";

/** The changes that are not in the budget, and in the band the two sides of the one that is open. */
export function Conflicts() {
  const open = Number(useSearchParams()[0].get("open")) || undefined;
  const conflicts = useConflicts();
  const { list, problem, settling, settle, wasSettledHere } = conflicts;
  const held = useOpenConflict(open, conflicts);
  const navigate = useNavigate();
  const place = useRef<HTMLDivElement>(null);

  // Another one takes the place of the open one, so that Back closes the band at once.
  const isOpen = held !== undefined;
  const onOpen = useCallback(
    (id: number | undefined) => navigate(conflictsAt(id), { replace: isOpen }),
    [navigate, isOpen],
  );

  // One that was settled here gives its place to the next one. One that left by itself stays, so that
  // nobody chooses about a conflict that they have not opened.
  const isSettled =
    held !== undefined &&
    held.is !== "gone" &&
    settling === undefined &&
    list !== undefined &&
    wasSettledHere(held.conflict.conflict) &&
    !list.some(({ conflict }) => conflict === held.conflict.conflict);
  const next = held && list && nextTo(held, list)?.conflict;
  useLayoutEffect(() => {
    if (isSettled) onOpen(next);
  }, [isSettled, next, onOpen]);

  // The line that opened the band can be gone by now.
  const wasOpen = useRef(false);
  useLayoutEffect(() => {
    if (wasOpen.current && !isOpen && document.activeElement === document.body) {
      const line = place.current?.querySelector<HTMLElement>('[data-row][tabindex="0"]');
      (line ?? document.querySelector<HTMLElement>("main h1"))?.focus({ preventScroll: true });
    }
    wasOpen.current = isOpen;
  }, [isOpen]);

  const row = useCallback(
    (one: Conflict) => (
      <ConflictRow one={one} selected={one.conflict === open} onOpen={() => onOpen(one.conflict)} />
    ),
    [open, onOpen],
  );

  const count = list?.length ?? 0;
  return (
    <Page
      band={
        held && (
          <Band
            // Drawn anew when it is another one or not what was read, so that no button has the focus.
            key={`${held.conflict.conflict} ${held.turn}`}
            label={wordsOf(held)}
            onClose={() => onOpen(undefined)}
          >
            <AboutConflict open={held} settling={settling} />
            {held.is !== "gone" ? (
              <Sides
                conflict={held.conflict}
                settling={settling}
                onKeep={(keep) => settle(held.conflict, keep)}
              />
            ) : (
              next !== undefined && (
                <div>
                  <Actions>
                    <Button onClick={() => onOpen(next)}>Next conflict</Button>
                  </Actions>
                </div>
              )
            )}
          </Band>
        )
      }
    >
      <PageHeader
        title="Conflicts"
        figures={
          list &&
          (count > 0
            ? [{ value: String(count), words: "to settle" }, { words: WAIT }]
            : [{ words: "Nothing to settle" }])
        }
      />
      <div className="conflicts" ref={place}>
        {problem && <EmptyState sentence={problem.message} />}
        {list && count === 0 && <EmptyState sentence={NONE} />}
        {list && count > 0 && (
          <VirtualList
            label="Conflicts"
            items={list}
            keyOf={idOf}
            row={row}
            selected={held && open}
          />
        )}
      </div>
    </Page>
  );
}

const idOf = (one: Conflict) => one.conflict;

interface ConflictRowProps {
  readonly one: Conflict;
  readonly selected: boolean;
  readonly onOpen: () => void;
}

function ConflictRow({ one, selected, onOpen }: ConflictRowProps) {
  const { mine, short, with: later } = one;
  const more = `${later.length} later ${later.length === 1 ? "change" : "changes"}`;
  return (
    <Row columns={COLUMNS} selected={selected} onOpen={onOpen}>
      <span className="conflict-name">{mine.did}</span>
      <span className="conflict-words conflict-later-count">{later.length > 0 && more}</span>
      <span className="conflict-words">{short}</span>
      <span className="conflict-words conflict-when">{capital(mine.when.text)}</span>
    </Row>
  );
}
