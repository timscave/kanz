import { Link } from "react-router";
import { budgetAt, conflictsAt } from "../../frame/addresses";
import { GroupHeading } from "../../parts/GroupHeading";
import { Icon } from "../../parts/Icon";
import { List } from "../../parts/List";
import { Row, RowFigure, RowName } from "../../parts/Row";
import type { Overview } from "../../store";
import { CategoryTrack } from "../budget/Groups";
import type { Thing } from "./things";

const COLUMNS = "minmax(0, 1fr) auto 15px";
/** What was done says it all: a conflict has no figure. */
const WITHOUT_FIGURE = "minmax(0, 1fr) 15px";
/** A copy that was away for long can have very many. Their own screen has them all. */
const CONFLICTS = 10;
const PINNED = "minmax(0, 118px) minmax(0, 1fr) auto";

const SECTIONS = [
  { kind: "conflict", title: "Conflicts", one: "to settle", more: "to settle" },
  { kind: "sort", title: "Needs a category", one: "transaction", more: "transactions" },
  { kind: "cover", title: "Overspent", one: "category", more: "categories" },
  { kind: "fund", title: "Targets to fund", one: "category", more: "categories" },
  { kind: "reconcile", title: "Reconcile", one: "account", more: "accounts" },
] as const satisfies readonly { kind: Thing["kind"]; [words: string]: string }[];

function Figure({ thing }: { readonly thing: Thing }) {
  switch (thing.kind) {
    case "sort":
      return <RowFigure>{thing.transaction.amount.text}</RowFigure>;
    case "cover":
      return <RowFigure tone="bad">{thing.category.available.text}</RowFigure>;
    case "fund":
      return <RowFigure tone="need">{thing.category.to_fund.text}</RowFigure>;
    case "conflict":
      return null;
    case "reconcile":
      return <RowFigure />;
  }
}

interface ThingsToDoProps {
  readonly things: readonly Thing[];
  readonly chosen: Thing | undefined;
  readonly view: Overview;
  readonly onChoose: (thing: Thing) => void;
}

/** What waits for a person, by its kind, and the pinned categories under it. */
export function ThingsToDo({ things, chosen, view, onChoose }: ThingsToDoProps) {
  const { pinned, month } = view;
  return (
    <List label="To do" className="home-list">
      {SECTIONS.map(({ kind, title, one, more }) => {
        const own = things.filter((thing) => thing.kind === kind);
        if (own.length === 0) return null;
        const isConflict = kind === "conflict";
        const shown = isConflict ? own.slice(0, CONFLICTS) : own;
        return (
          <div key={kind}>
            <GroupHeading
              name={title}
              words={`${own.length} ${own.length === 1 ? one : more}`}
              action={shown.length < own.length && <Link to={conflictsAt()}>All of them</Link>}
            />
            <ul>
              {shown.map((thing) => (
                <li key={thing.key}>
                  <Row
                    columns={isConflict ? WITHOUT_FIGURE : COLUMNS}
                    gap={10}
                    selected={thing.key === chosen?.key}
                    onOpen={() => onChoose(thing)}
                  >
                    <RowName>
                      <span className="home-name">{thing.name}</span>
                    </RowName>
                    <Figure thing={thing} />
                    <Icon name="chevR" size={15} />
                  </Row>
                </li>
              ))}
            </ul>
          </div>
        );
      })}
      {pinned.length > 0 && (
        <div>
          <GroupHeading name="Pinned" />
          <ul>
            {pinned.map((category) => {
              const { id, name, colour, available } = category;
              const tone = available.milli < 0 ? "bad" : available.milli === 0 ? "zero" : undefined;
              return (
                <li key={id}>
                  <Row columns={PINNED} gap={10} colour={colour} to={budgetAt(month, id)}>
                    <RowName>
                      <span className="home-name">{name}</span>
                    </RowName>
                    <CategoryTrack category={category} />
                    <RowFigure tone={tone}>{available.text}</RowFigure>
                  </Row>
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </List>
  );
}
