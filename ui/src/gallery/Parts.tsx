import { type ReactNode, useState } from "react";
import { Link } from "react-router";
import { Page, PageHeader } from "../frame/Page";
import { SyncStatus } from "../frame/SyncStatus";
import { SYNCS } from "../mock/syncing";
import { Actions, Band, BandTitle, Facts, Hint, Lead, Lines } from "../parts/Band";
import { Bar, Filters } from "../parts/Bar";
import { Button, IconButton, WordButton } from "../parts/Button";
import { EmptyState } from "../parts/EmptyState";
import {
  AmountField,
  Checkbox,
  DateField,
  SearchField,
  Segmented,
  Switch,
  TextField,
} from "../parts/Fields";
import { ColumnHeading, GroupHeading } from "../parts/GroupHeading";
import { ICONS, Icon } from "../parts/Icon";
import { List } from "../parts/List";
import { LoanTerms, NO_TERMS } from "../parts/LoanTerms";
import { Mark } from "../parts/Mark";
import { MonthField } from "../parts/MonthField";
import { Notice } from "../parts/Notice";
import { Row, RowFigure, RowName, RowWords } from "../parts/Row";
import { Says } from "../parts/Says";
import { Select } from "../parts/Select";
import { Square } from "../parts/Square";
import { Strip } from "../parts/Strip";
import { SuggestField } from "../parts/SuggestField";
import { GoalTrack, Track, TrackWords } from "../parts/Track";
import { HUES } from "../parts/types";
import { Words } from "../parts/Words";
import type { SyncView } from "../store";
import { type UpdateState, UpdatesContext, type UpdatesShell } from "../updates/shell";
import { UpdateButton } from "../updates/UpdateButton";
import { amount, categories, stripParts, totals, transactions } from "./sample";
import { SearchScene } from "./scenes/SearchScene";
import "./Parts.css";

const TEAL = HUES[2] ?? "";
const MONTHS = [
  { month: "2027-06", text: "Jun 2027" },
  { month: "2027-07", text: "Jul 2027" },
];
const OPTIONS = categories.map(({ name, colour, available }) => ({
  id: name,
  name,
  colour,
  words: available.text,
}));

const RELEASE = {
  version: "0.5.0",
  notes:
    "- **One button updates Kanz.** It is beside Settings.\n- `kanz status` says which version runs.",
  publishedAt: "2026-12-15T09:00:00Z",
  size: 118_000_000,
  page: "https://github.com/timscave/kanz/releases/tag/v0.5.0",
};
const UPDATES: readonly UpdateState[] = [
  { kind: "available", ...RELEASE },
  { kind: "downloading", ...RELEASE, percent: 41, transferred: 48_000_000, total: 118_000_000 },
  { kind: "ready", ...RELEASE },
  { kind: "installing", ...RELEASE },
  { kind: "error", ...RELEASE, stage: "download", message: "The download failed: No network" },
];

/** The desktop window, in one state for good. */
function standIn(state: UpdateState): UpdatesShell {
  const settings = { enabled: true, forcedOff: false };
  return {
    read: async () => ({ version: "0.4.0", settings }),
    onState: (listener) => {
      listener(state);
      return () => {};
    },
    check: async () => ({ ok: true, state }),
    download: async () => {},
    retry: async () => {},
    restart: async () => ({ ok: false, message: "Update cancelled" }),
    setEnabled: async () => settings,
  };
}

function Section({ name, children }: { readonly name: string; readonly children: ReactNode }) {
  return (
    <section>
      <GroupHeading name={name} />
      <div className="gallery-section">{children}</div>
    </section>
  );
}

/** The line in the sidebar for a state, and what Settings says under it. */
function SyncLines({ view }: { readonly view: SyncView }) {
  const state = view.state ?? (view.reason && "needs_attention");
  return (
    <div className="gallery-sync">
      {state ? (
        <SyncStatus sync={{ state, text: view.text }} conflicts={0} />
      ) : (
        <p className="hint">{view.text}</p>
      )}
      {view.next && (
        <p className="hint">
          <Words text={view.next} />
        </p>
      )}
    </div>
  );
}

export function Parts({ scenes }: { readonly scenes: readonly string[] }) {
  const [filter, setFilter] = useState("all");
  const [look, setLook] = useState("bars");
  const [text, setText] = useState("");
  const [sum, setSum] = useState("120+35.50");
  const [date, setDate] = useState("2026-12-15");
  const [on, setOn] = useState(true);
  const [folded, setFolded] = useState(false);
  const [category, setCategory] = useState<string | number>("Groceries");
  const [title, setTitle] = useState("");
  const [month, setMonth] = useState<string>();
  const [terms, setTerms] = useState(NO_TERMS);
  const [selected, setSelected] = useState("Eating out");
  const [band, setBand] = useState(false);
  const [notice, setNotice] = useState(0);
  const [search, setSearch] = useState(false);
  const opened = categories.find((one) => one.name === selected);
  const everyday = categories.filter((one) => one.group === "Everyday");

  return (
    <Page
      band={
        band &&
        opened && (
          <Band key={opened.name} label={opened.name} onClose={() => setBand(false)}>
            <div>
              <BandTitle
                title={opened.name}
                words={opened.group}
                figure={opened.available.text}
                bad={opened.available.milli < 0}
              />
              <Facts
                facts={[
                  ["Assigned", opened.assigned.text],
                  ["Activity", opened.activity.text],
                ]}
              />
            </div>
            <div>
              <Lead>Cover 120.00 from</Lead>
              <Actions>
                <AmountField look="line" label="Amount" value={sum} unit="MAD" onChange={setSum} />
                <Select
                  look="line"
                  label="From"
                  options={OPTIONS}
                  value={category}
                  onChange={setCategory}
                />
                <Button look="dark">Move</Button>
              </Actions>
              <Hint>Left as it is, it comes out of January’s Ready to assign.</Hint>
            </div>
            <Lines
              title="This month"
              words="3 transactions"
              lines={transactions.slice(0, 3).map((one) => ({
                id: one.id,
                name: one.title,
                words: one.account,
                figure: one.amount.text,
              }))}
            />
          </Band>
        )
      }
    >
      <PageHeader
        title="Parts"
        figures={[
          { value: "1\u202f250.00", words: "ready to assign", tone: "ready" },
          { value: "25\u202f289.00", words: "assigned" },
          { value: "186.00", words: "overspent", tone: "bad" },
          { value: "1\u202f041.00", words: "more needed", tone: "need" },
          { words: "Last reconciled 3 Dec" },
        ]}
      />
      <Strip parts={stripParts} readyToAssign={totals.ready} />
      <Bar
        actions={
          <>
            <SearchField label="Search title, note or category" value={text} onChange={setText} />
            <Select
              look="bar"
              label="Category"
              options={OPTIONS.map(({ id, name }) => ({ id, name }))}
              value={category}
              onChange={setCategory}
            />
          </>
        }
      >
        <Filters
          label="Show"
          options={[
            { id: "all", name: "All" },
            { id: "overspent", name: "Overspent", count: 2 },
            { id: "none", name: "Nothing in it", count: 0 },
          ]}
          value={filter}
          onChange={setFilter}
        />
      </Bar>
      <Section name="Scenes">
        {scenes.map((scene) => (
          <Link key={scene} to={`/gallery/${scene}`} className="gallery-link">
            {scene}
          </Link>
        ))}
      </Section>
      <Section name="Mark and icons">
        <Mark />
        <Mark size={48} />
        {ICONS.map((name) => (
          <span key={name} title={name}>
            <Icon name={name} />
          </span>
        ))}
        <Icon name="plus" turned />
      </Section>
      <Section name="Buttons">
        <Button look="main" icon="plus">
          Add transaction
        </Button>
        <Button>Assign</Button>
        <Button figure={"6\u202f200.00"}>Vacation</Button>
        <Button icon="plus">New goal</Button>
        <Button look="dark">Save changes</Button>
        <Button look="quiet">Cancel</Button>
        <Button look="red">Delete</Button>
        <WordButton>Undo</WordButton>
        <IconButton icon="undo" size={17} stroke={1.8} label="Undo" />
      </Section>
      <Section name="Buttons that cannot be used">
        <Button look="main" icon="plus" disabled>
          Add transaction
        </Button>
        <Button disabled>Assign</Button>
        <Button look="dark" disabled>
          Save changes
        </Button>
        <Button look="quiet" disabled>
          Cancel
        </Button>
        <IconButton icon="redo" size={17} stroke={1.8} label="Redo" disabled />
      </Section>
      <Section name="Fields">
        <div className="gallery-fields">
          <TextField label="Note" value={text} placeholder="Optional" onChange={setText} />
          <TextField label="Name" value="" error="Give it a name." onChange={() => {}} />
          <TextField label="Not now" value="Cash" disabled onChange={() => {}} />
          <AmountField label="Amount" value={sum} unit="MAD" onChange={setSum} />
          <DateField label="Date" value={date} text={date} onChange={setDate} />
          <Select label="Category" options={OPTIONS} value={category} onChange={setCategory} />
          <Select label="Nothing yet" options={OPTIONS} value={null} onChange={setCategory} />
          <SuggestField
            label="Title"
            options={[{ id: "Taxi", name: "Taxi", words: "usually Taxi and bus" }]}
            value={title}
            placeholder="Optional"
            onChange={setTitle}
          />
        </div>
        <AmountField look="big" label="Amount" value={sum} unit="MAD" onChange={setSum} />
        <AmountField look="line" label="Amount" value={sum} unit="MAD" onChange={setSum} />
        <Select
          look="line"
          label="From"
          options={OPTIONS}
          value={category}
          onChange={setCategory}
        />
        <MonthField label="Due" months={MONTHS} value={month} onChange={setMonth} />
        <Says text="429.00 a month from now to Jun 2027." />
        <Says problem={{ message: "That is more than you owe.", next: "Enter less." }} />
      </Section>
      <Section name="Terms of a loan">
        <LoanTerms value={terms} onChange={setTerms} currency="MAD" />
      </Section>
      <Section name="Choices">
        <Segmented
          label="Look"
          options={[
            { id: "bars", name: "Bars" },
            { id: "figures", name: "Figures" },
          ]}
          value={look}
          onChange={setLook}
        />
        <Switch label="On" checked={on} onChange={setOn} />
        <Switch label="Off" checked={!on} onChange={(next) => setOn(!next)} />
        <Switch label="Fixed" checked disabled onChange={() => {}} />
        <Checkbox label="Every year" checked={on} onChange={setOn} />
        <Checkbox label="Paused" checked={!on} onChange={(next) => setOn(!next)} />
        <Checkbox label="Fixed" checked disabled onChange={() => {}} />
      </Section>
      <Section name="Following a main server">
        {Object.entries(SYNCS).map(([name, view]) => (
          <SyncLines key={name} view={view} />
        ))}
      </Section>
      <Section name="An update of the app">
        {UPDATES.map((state) => (
          <UpdatesContext key={state.kind} value={standIn(state)}>
            <UpdateButton />
          </UpdatesContext>
        ))}
      </Section>
      <Section name="Colours of groups">
        {HUES.map((colour) => (
          <Square key={colour} colour={colour} size={18} />
        ))}
      </Section>
      <List label="Rows">
        <GroupHeading
          name="Everyday"
          colour={TEAL}
          figure="480.00"
          folded={folded}
          track={<Track had={amount(4650)} spent={amount(4170)} />}
          onFold={() => setFolded(!folded)}
        />
        {!folded &&
          everyday.map((one) => (
            <Row
              key={one.name}
              colour={one.colour}
              selected={one.name === selected}
              onOpen={() => {
                setSelected(one.name);
                setBand(true);
              }}
            >
              <RowName>{one.name}</RowName>
              <Track had={one.assigned} spent={one.spent} />
              <RowFigure tone={one.available.milli < 0 ? "bad" : undefined}>
                {one.available.text}
              </RowFigure>
            </Row>
          ))}
        <GroupHeading name="Every state" words="6 rows" action={<Button>Fund all</Button>} />
        <Row colour={TEAL} onOpen={() => {}}>
          <RowName>Spent in full</RowName>
          <Track had={amount(4500)} spent={amount(4500)} />
          <RowFigure tone="zero">0.00</RowFigure>
        </Row>
        <Row colour={TEAL} onOpen={() => {}}>
          <RowName>Nothing assigned, spent</RowName>
          <Track had={amount(0)} spent={amount(80)} />
          <RowFigure tone="bad">{"\u2212"}80.00</RowFigure>
        </Row>
        <Row colour={TEAL} onOpen={() => {}}>
          <RowName>A goal</RowName>
          <GoalTrack saved={amount(480)} wanted={amount(1440)}>
            <TrackWords>of 1{"\u202f"}440.00</TrackWords>
          </GoalTrack>
          <RowFigure>480.00</RowFigure>
        </Row>
        <Row colour={TEAL} onOpen={() => {}}>
          <RowName>A goal behind</RowName>
          <GoalTrack saved={amount(2450)} wanted={amount(4200)}>
            <TrackWords need>175.00 more needed</TrackWords>
          </GoalTrack>
          <RowFigure tone="need">175.00</RowFigure>
        </Row>
        <Row same>
          <RowName>Without a line, not to open</RowName>
          <RowWords>A few words</RowWords>
          <RowFigure tone="debt">{"\u2212"}48 500.00</RowFigure>
        </Row>
        <Row>
          <RowName>With a button in it</RowName>
          <RowWords tone="need">Needs a category</RowWords>
          <WordButton>Undo</WordButton>
        </Row>
      </List>
      <ColumnHeading
        name="December"
        words="23 transactions"
        columns="minmax(0, 1fr) 124px 92px"
        span={1}
        heads={[{ name: "Account" }, { name: "Amount", end: true }]}
      />
      <Section name="Things that open">
        <Button onClick={() => setBand(true)}>Open the band</Button>
        <Button onClick={() => setNotice(notice + 1)}>Show a notice</Button>
        <Button onClick={() => setSearch(true)}>Open the dialog</Button>
      </Section>
      <GroupHeading name="A list with nothing in it" />
      <EmptyState
        sentence="There are no goals yet."
        action={{ name: "New goal", onClick: () => {} }}
      />
      {notice > 0 && (
        <Notice
          key={notice}
          did="Assigned 500.00 to Groceries"
          onUndo={() => setNotice(0)}
          onDismiss={() => setNotice(0)}
        />
      )}
      {search && <SearchScene />}
    </Page>
  );
}
