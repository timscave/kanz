import { type ReactNode, useState } from "react";
import { Page, PageHeader } from "../../frame/Page";
import { Actions, Band, BandTitle, Facts, Hint, Lead, Lines } from "../../parts/Band";
import { Bar, Filters } from "../../parts/Bar";
import { Button } from "../../parts/Button";
import { Segmented } from "../../parts/Fields";
import { GroupHeading } from "../../parts/GroupHeading";
import { List } from "../../parts/List";
import { Row, RowFigure, RowName } from "../../parts/Row";
import { Strip } from "../../parts/Strip";
import { GoalTrack, Track, TrackWords } from "../../parts/Track";
import { categories, groups, type MockCategory, stripParts, totals, transactions } from "../sample";
import "./scenes.css";

type Show = "all" | "overspent" | "underfunded" | "available";

const FILTERS = [
  { id: "all", name: "All" },
  { id: "overspent", name: "Overspent", count: 2 },
  { id: "underfunded", name: "Underfunded", count: 4 },
  { id: "available", name: "Money available", count: 34 },
] as const;

const shows: Readonly<Record<Show, (category: MockCategory) => boolean>> = {
  all: () => true,
  overspent: ({ available }) => available.milli < 0,
  underfunded: ({ moreNeeded }) => moreNeeded !== undefined,
  available: ({ available }) => available.milli > 0,
};

function CategoryTrack({ category }: { readonly category: MockCategory }) {
  const { assigned, spent, available, goal, moreNeeded } = category;
  const words = moreNeeded ? (
    <TrackWords need>{moreNeeded.text} more needed</TrackWords>
  ) : (
    goal && <TrackWords>of {goal.text}</TrackWords>
  );
  return goal ? (
    <GoalTrack saved={available} wanted={goal}>
      {words}
    </GoalTrack>
  ) : (
    <Track had={assigned} spent={spent}>
      {words}
    </Track>
  );
}

const tone = (milli: number) => (milli < 0 ? "bad" : milli === 0 ? "zero" : undefined);

export interface OpenCategory {
  readonly category: MockCategory;
  /** The arrows opened it, and go on in the list. */
  readonly beside: boolean;
  readonly onClose: () => void;
}

interface BudgetSceneProps {
  /** Draws the category that is open as a `Drawer`, in place of the band. */
  readonly drawer?: (open: OpenCategory) => ReactNode;
  /** The category that is open at the start. */
  readonly open?: string;
  readonly folded?: readonly string[];
  /** The group the second column starts at. */
  readonly split?: number;
  readonly over?: ReactNode;
}

/** The Budget mocks, made of the parts. */
export function BudgetScene({ open, folded = [], split = 8, ...props }: BudgetSceneProps) {
  const { drawer, over } = props;
  const [show, setShow] = useState<Show>("all");
  const [look, setLook] = useState<"bars" | "figures">("bars");
  const [selected, setSelected] = useState(open);
  const [beside, setBeside] = useState(false);
  const [closed, setClosed] = useState(folded);
  const category = categories.find(({ name }) => name === selected);
  const openIt = (name: string, whileWalking: boolean) => {
    setSelected(name);
    setBeside(whileWalking);
  };

  const column = (part: typeof groups) => (
    <div>
      {part.map((group) => {
        const rows = group.categories.filter(shows[show]);
        if (rows.length === 0) return null;
        const isClosed = closed.includes(group.name);
        return (
          <div key={group.name}>
            <GroupHeading
              name={group.name}
              colour={group.colour}
              figure={group.available.text}
              folded={isClosed}
              track={<Track had={group.assigned} spent={group.spent} />}
              onFold={() =>
                setClosed(
                  isClosed ? closed.filter((name) => name !== group.name) : [...closed, group.name],
                )
              }
            />
            {!isClosed &&
              rows.map((one) => (
                <Row
                  key={one.name}
                  id={one.name}
                  colour={one.colour}
                  selected={one.name === selected}
                  onOpen={() => openIt(one.name, false)}
                >
                  <RowName>{one.name}</RowName>
                  <CategoryTrack category={one} />
                  <RowFigure tone={tone(one.available.milli)}>{one.available.text}</RowFigure>
                </Row>
              ))}
          </div>
        );
      })}
    </div>
  );

  const close = () => setSelected(undefined);
  return (
    <Page
      drawer={category && drawer?.({ category, beside, onClose: close })}
      band={
        category &&
        !drawer && <CategoryBand key={category.name} category={category} onClose={close} />
      }
    >
      <PageHeader
        title="December 2026"
        onPrevious={() => {}}
        onNext={() => {}}
        figures={[
          { value: totals.ready.text, words: "ready to assign", tone: "ready" },
          { value: totals.assigned.text, words: "assigned" },
          { value: totals.spent.text, words: "spent" },
          { value: totals.overspent.text, words: "overspent", tone: "bad" },
        ]}
      />
      <Strip parts={stripParts} readyToAssign={totals.ready} />
      <Bar
        actions={
          <>
            <Segmented
              label="Look"
              options={[
                { id: "bars", name: "Bars" },
                { id: "figures", name: "Figures" },
              ]}
              value={look}
              onChange={setLook}
            />
            <Button figure={"1\u202f041.00"}>Fund targets</Button>
            <Button>Cover overspending</Button>
          </>
        }
      >
        <Filters label="Show" options={FILTERS} value={show} onChange={setShow} />
      </Bar>
      <List
        label="Categories"
        className="two-columns"
        onWalk={drawer && category && ((name) => openIt(name, true))}
      >
        {column(groups.slice(0, split))}
        {column(groups.slice(split))}
      </List>
      {over}
    </Page>
  );
}

export const COVER = ["Emergency fund", "Vacation", "Car insurance"];

function CategoryBand({
  category,
  onClose,
}: {
  readonly category: MockCategory;
  readonly onClose: () => void;
}) {
  const { name, group, assigned, activity, available } = category;
  const lines = transactions.filter((one) => one.category?.name === name);
  return (
    <Band label={name} columns="292px minmax(0, 1fr) 256px" onClose={onClose}>
      <div>
        <BandTitle title={name} words={group} figure={available.text} bad={available.milli < 0} />
        <Facts
          facts={[
            ["Assigned", assigned.text],
            ["Activity", activity.text],
          ]}
        />
        <Hint>Target: 600.00 every month</Hint>
        <Actions>
          <Button>Assign</Button>
          <Button>Move money</Button>
          <Button look="minor" icon="home">
            Pin to Home
          </Button>
        </Actions>
      </div>
      <div>
        <Lead>Cover 120.00 from</Lead>
        <Actions>
          {COVER.map((from) => (
            <Button key={from} figure={categories.find((one) => one.name === from)?.available.text}>
              {from}
            </Button>
          ))}
          <Button>Another category</Button>
        </Actions>
        <Hint>Left as it is, it comes out of January’s Ready to assign.</Hint>
      </div>
      <Lines
        title="This month"
        words={`${lines.length} transactions`}
        lines={lines.map((one) => ({
          id: one.id,
          name: one.title,
          words: `${one.day} Dec · ${one.account}`,
          figure: one.amount.text,
        }))}
      />
    </Band>
  );
}
