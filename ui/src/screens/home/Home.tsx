import { useCallback, useLayoutEffect, useRef } from "react";
import { flushSync } from "react-dom";
import { useNavigate, useSearchParams } from "react-router";
import { homeAt } from "../../frame/addresses";
import { useFrame } from "../../frame/FrameData";
import { Page, PageHeader } from "../../frame/Page";
import { EmptyState } from "../../parts/EmptyState";
import { useMeant } from "../../parts/useMeant";
import { type Overview, useConflicts, useRead } from "../../store";
import { MonthStrip } from "../budget/MonthStrip";
import { wordsOf } from "../conflicts/Choice";
import { nextTo, useOpenConflict } from "../conflicts/useOpenConflict";
import { LatestChanges } from "./LatestChanges";
import { ThingsToDo } from "./ThingsToDo";
import { ToChoose } from "./ToChoose";
import { ToSettle } from "./ToSettle";
import { conflictKey, type Thing, thingsOf, useChosen } from "./things";
import "./Home.css";

/** Today: what the month has, what waits for a person, and the place to settle it. */
export function Home() {
  const { data } = useRead("get_overview", {});
  return data ? <Today view={data} /> : null;
}

function Today({ view }: { readonly view: Overview }) {
  const { title, month, ready_to_assign, to_do } = view;
  const strip = useRead("get_month", { month }).data;
  const navigate = useNavigate();
  const { toDo } = useFrame();
  const conflicts = useConflicts();
  const { list, problem, wasSettledHere } = conflicts;
  const things = thingsOf(to_do, list ?? []);
  // They are the first ones, so what opens by itself waits for them. Every server has the list, also a
  // main server that says nothing of how it syncs.
  const isWhole = list !== undefined || problem !== undefined;
  const { chosen, leave } = useChosen(
    isWhole ? things : undefined,
    (thing) => thing.kind === "conflict" && !wasSettledHere(thing.conflict.conflict),
  );
  const conflict = chosen?.kind === "conflict" ? chosen.conflict.conflict : undefined;
  const held = useOpenConflict(conflict, conflicts);
  // Nothing can be chosen while the list is not known. The conflict is here again once it is.
  const unknown = held && !list ? problem : undefined;
  const open = unknown ? undefined : held;
  const pane = useRef<HTMLDivElement>(null);
  const onChoose = useCallback(({ key }: Thing) => navigate(homeAt(key)), [navigate]);

  // What comes in the place of what was settled has its buttons there too.
  const { begins, guard } = useMeant();
  /** Settles what is open. The next one takes its place, and the focus stays beside the list. */
  const settle = (write: () => void) => {
    flushSync(write);
    begins();
    if (document.activeElement === document.body) pane.current?.focus({ preventScroll: true });
  };

  // What came of a choice, or of what somebody else did, comes later than the key that was pressed.
  const shown = open && `${conflict} ${open.turn}`;
  const before = useRef(shown);
  useLayoutEffect(() => {
    if (before.current !== undefined && before.current !== shown) {
      if (document.activeElement === document.body) pane.current?.focus({ preventScroll: true });
    }
    before.current = shown;
  }, [shown]);

  // Another thing can also come later than the press, or by what somebody else did. Not so one that was
  // chosen in the list, which has another address.
  const asked = useSearchParams()[0].get("open");
  const key = chosen?.key;
  const last = useRef({ asked, key });
  useLayoutEffect(() => {
    const { current: had } = last;
    if (had.key !== undefined && had.key !== key && had.asked === asked) begins();
    last.current = { asked, key };
  }, [asked, key, begins]);
  const next = open && nextTo(open, list ?? []);

  return (
    <Page>
      <PageHeader
        title={title}
        figures={[
          {
            value: ready_to_assign.text,
            words: "ready to assign",
            tone: ready_to_assign.milli < 0 ? "need" : "ready",
          },
          { value: String(toDo), words: "to do" },
        ]}
      />
      {strip && <MonthStrip month={strip} />}
      <div className="home">
        <ThingsToDo things={things} chosen={chosen} view={view} onChoose={onChoose} />
        <div className="home-pane">
          <section
            ref={pane}
            tabIndex={-1}
            {...guard}
            aria-label={
              open ? wordsOf(open) : (unknown?.message ?? chosen?.name ?? "Nothing to do")
            }
          >
            {open && (
              <ToChoose
                key={shown}
                open={open}
                settling={conflicts.settling}
                onKeep={(keep) => conflicts.settle(open.conflict, keep)}
                onNext={next && (() => navigate(homeAt(conflictKey(next.conflict))))}
                onClose={leave}
              />
            )}
            {unknown && <EmptyState sentence={unknown.message} />}
            {chosen && chosen.kind !== "conflict" && (
              <ToSettle key={chosen.key} thing={chosen} month={month} settle={settle} />
            )}
            {!chosen && isWhole && <EmptyState sentence="Nothing waits for you." />}
          </section>
          <LatestChanges />
        </div>
      </div>
    </Page>
  );
}
