import { memo } from "react";
import { Chip } from "../../parts/Chip";
import { classes } from "../../parts/classes";
import { GroupHeading } from "../../parts/GroupHeading";
import { Row, RowFigure, RowName } from "../../parts/Row";
import { GoalTrack, Track, TrackWords } from "../../parts/Track";
import type { Amount, CategoryView, GroupView } from "../../store";
import { AssignedField } from "./AssignedField";

export type Look = "bars" | "figures";

const FIGURES = "var(--budget-figures)";

/**
 * How long a bar is. It is what was assigned, and goes as far as what was spent when money left from
 * the months before paid for it. Red is only what nothing paid for.
 */
function lengths(of: { assigned: Amount; activity: Amount; available: Amount }) {
  const spent = -of.activity.milli;
  const paid = spent + Math.min(0, of.available.milli);
  return { had: { milli: Math.max(of.assigned.milli, paid) }, spent: { milli: spent } };
}

export function CategoryTrack({ category }: { readonly category: CategoryView }) {
  const { target, available, to_fund } = category;
  const goal = target?.kind === "by_date" && available.milli >= 0 ? target.amount : undefined;
  const words =
    to_fund.milli > 0 ? (
      <TrackWords need>{`${to_fund.text} more\u00a0needed`}</TrackWords>
    ) : (
      goal && <TrackWords>{`of\u00a0${goal.text}`}</TrackWords>
    );
  return goal ? (
    <GoalTrack saved={available} wanted={goal}>
      {words}
    </GoalTrack>
  ) : (
    <Track {...lengths(category)}>{words}</Track>
  );
}

/** A change of one category draws one row. */
const CategoryRow = memo(function CategoryRow(props: CategoryProps) {
  const { category, look, month, selected, onOpen } = props;
  const { id, name, colour, activity, available } = category;
  const tone = available.milli < 0 ? "bad" : available.milli === 0 ? "zero" : undefined;
  const cut = <span className="category-name">{name}</span>;
  if (look === "bars") {
    return (
      <Row id={id} colour={colour} selected={selected} onOpen={() => onOpen(id)}>
        <RowName>{cut}</RowName>
        <CategoryTrack category={category} />
        <RowFigure tone={tone}>{available.text}</RowFigure>
      </Row>
    );
  }
  return (
    <Row id={id} columns={FIGURES} gap={8} selected={selected} holds onOpen={() => onOpen(id)}>
      <RowName>{cut}</RowName>
      <AssignedField category={category} month={month} />
      <span className={classes("figure", activity.milli === 0 && "zero")}>{activity.text}</span>
      <span className={classes("figure", "available", tone)}>
        {tone === "bad" ? <Chip tone="bad">{available.text}</Chip> : available.text}
      </span>
    </Row>
  );
});

interface CategoryProps {
  readonly category: CategoryView;
  readonly look: Look;
  readonly month: string;
  readonly selected: boolean;
  readonly onOpen: (category: number) => void;
}

interface GroupProps extends Omit<CategoryProps, "category" | "selected"> {
  /** With the categories that the filter shows. */
  readonly group: GroupView;
  readonly open: number | undefined;
  readonly folded: boolean;
  /** Without it the group cannot be folded. */
  readonly onFold?: (group: number) => void;
}

/** A group: its heading, and a row for each category. A change draws the groups it is in. */
export const Group = memo(function Group(props: GroupProps) {
  const { group, look, month, open, folded, onOpen, onFold } = props;
  const { id, name, colour, assigned, activity, available, categories } = group;
  const isBars = look === "bars";
  return (
    <div data-group={id}>
      <GroupHeading
        name={name}
        colour={colour}
        figure={isBars ? available.text : undefined}
        figures={isBars ? undefined : [assigned.text, activity.text, available.text]}
        columns={isBars ? undefined : FIGURES}
        track={isBars && <Track {...lengths(group)} />}
        folded={folded}
        onFold={onFold && (() => onFold(id))}
      />
      {!folded && (
        <ul>
          {categories.map((category) => (
            <li key={category.id} data-category={category.id}>
              <CategoryRow
                category={category}
                look={look}
                month={month}
                selected={category.id === open}
                onOpen={onOpen}
              />
            </li>
          ))}
        </ul>
      )}
    </div>
  );
});

/** The names of the three columns, over the first group of a column. */
export function FigureHeads() {
  return (
    <div className="figure-heads" style={{ gridTemplateColumns: FIGURES }}>
      <span />
      <span>Assigned</span>
      <span>Activity</span>
      <span>Available</span>
    </div>
  );
}
