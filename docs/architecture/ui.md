# The page

`ui/`: React, TypeScript and Vite (D2). The page draws the budget and passes on what a person does.
It never touches the disk or Electron for data (D1), and it works out no amount, balance or date:
those come from `kanz-core` (D13), as an `Amount` with its text already written.

## Folders

| Path | What it holds |
|---|---|
| `src/main.tsx`, `src/App.tsx`, `src/routes.tsx` | the start, the providers, the routes |
| `src/frame/` | the sidebar, the page area, the header with its data, the keys |
| `src/parts/` | the parts every screen shares |
| `src/screens/<name>/` | one folder a screen |
| `src/store/` | the budget in the page: reads, writes and previews. A screen imports `src/store` alone |
| `src/updates/` | [the updates of the app](updates.md): what the page asks of the window, and the button |
| `src/api/generated.ts` | the types and addresses of the operations, made from `docs/openapi.json` |
| `src/styles/` | the tokens, the fonts, the base styles |
| `src/mock/`, `src/gallery/` | the mock mode and the gallery, left out of a build for use |
| `src/test/` | the helpers of the tests |
| `scripts/` | the build of the rules, the types, the way to `kanz serve`, the colour check |
| `wasm/` | the rules, built by `scripts/wasm.mjs`. Not checked in |

The routes are in the hash and the paths of the files are relative, so one build works from the
server and under `kanz://`. Home is in the first file; the other screens are loaded when they are
opened.

| Address | Screen |
|---|---|
| `/` | Home |
| `/budget/:month?` | Budget, in a month written `2026-12` |
| `/spending`, `/goals`, `/reports`, `/history`, `/conflicts` | the screens of those names |
| `/accounts/:id` | an account, or a loan |
| `/settings/:section?` | Settings |

`frame/addresses.ts` is the one source for a link to them.

## The frame

`Frame` is around every screen. What it shows and what its buttons do comes from the context
`FrameData` (`useFrame`): the accounts, the count of things to do, what Undo and Redo are about, the
notice, and a callback for each button. `store/useFrameData.tsx` gives it, from the store.

Search, Add transaction and Add account open over any screen. Each is one component in `frame/over/`
that takes `onClose`; Esc closes it too. Before the budget is started, `screens/first-run/` is in the
place of the frame.

Below a window of 1080 px the sidebar is a strip of icons, and its button Accounts opens the whole of it
over the page. The elements are the same, so it is CSS but for being open. `main` is the container `page`,
and the layouts in it change at 1000, 840 and 700 px of **its** width: `@container page (max-width: 840px)`.
[DESIGN.md](../design/DESIGN.md#a-narrower-window) says what changes at each. The width is that of what is beside
a drawer: the drawer is in `main`, in its padding. In a screen a share of the
width is written in `cqi`. `styles/widths.test.ts` holds both.

A screen is a `Page` with a `PageHeader` in it. A [`Drawer`](#what-opens) goes in the `drawer` of the
`Page`, on the right of what scrolls. A `Modal` of a screen is drawn anywhere
in it. One that opens over any screen is the `over` of `FrameData`, as Search, Add transaction and Add account
are. It lies over all, and the drawer behind it stays as it is.

## The store

The page holds the whole budget but the transactions, and runs the same rules on it as the server
(D13). `crates/kanz-wasm` is `kanz-core` and `kanz-ops` built for the page: questions and answers in
JSON through three plain functions, and no unsafe code but the names of those three.

It holds the **confirmed** budget at its version, the writes that wait, and the **shown** budget,
which is the first with the second on top. Reads and previews are answered from the shown one.

| Read | Where it is answered |
|---|---|
| `find_transactions`, `list_changes`, `get_change`, `explain` | the server, over HTTP: they need the file. Asked again when the version, the day or the file changes. An answer is only shown when it is of the file that the page shows. The last answer stays until the next one is there, unless the history is another one |
| every other | the page, at once. The answer is kept until the budget changes, and an answer that is the same draws nothing |

A **write** is planned in the page and shown before anything is sent. Then it goes to the server with
a key of its own, one at a time, in the order they were made. Its answer has the patch of what really
changed, which takes the place of the plan. A refused write is taken away and the notice says why. A
lost connection sends it again with the same key, so nothing is done twice. A write that needs
transactions the page does not have is only shown when its answer is there.

Undo in a notice takes its place in that order when it is pressed, also when the write it takes back
has no answer yet. The number of the change is filled in when its turn comes. When that write was
refused, the undo is dropped and only the refusal is told. The same goes for an Undo or a Redo of the
frame that names no change because the write before it had no answer.

A write says with `Kanz-Opened` which file its form was opened on. The server may have changed to
another one (R49 to R53 in [Syncing](sync.md)):

- **No budget.** The server is there and answers `no_budget`: the budget of a copy has still to come, or
  somebody put another file in its place. `NoBudget` takes the place of the whole app then, with the words
  of the server, at the first load and later. The store goes on asking for the snapshot.
- **Another file of the same history.** The page loads the budget again and goes on. An answer of the
  file before, or of one that is not loaded yet, ends its write, and its version and patch are left
  out: the budget that is loaded has the change.
- **Another history**, such as a restored backup. A number may stand for another record. So every form
  closes, an address that names a record is left, and drafts and lists go. A write that was not sent is
  refused in the page, and one that was sent by the server.
  - The notice always says that the budget was replaced, and stays like a refusal. When a write was
    refused for it, or something was typed and not saved, it says that too. The sentences are in
    [the plan](../plan.md#the-words-of-syncing). A notice about something that was done goes, and one
    about a refusal stays before it.
  - A form that waits for its answer is never told one of the budget before. So it goes to no address
    with a number out of it.

While a write has no answer, what the event stream brings is kept and not yet taken in. It may be that
very write, and would show twice.

A record made in the page has a number below zero until the server gives it one. The store changes
the number in what is sent later and in what is asked, so a screen can use it at once.

### Following a main server

`store/Syncing.ts` holds what the server says of it, a `SyncView`. Its `text` and `next` are the words
on the screen, and the page adds only those of Settings, which are in
[the plan](../plan.md#the-words-of-syncing).

- The stream brings it as `event: sync`. A main server says nothing there, unless another one took its place
  or it has conflicts, so `get_sync` is asked once when Settings shows it. It is asked again when the page has its server back, when the budget was loaded again, and on a new
  day.
- Another state is shown once it has lasted a second. The words of the same state, another role and
  the answer to Sync now are shown at once.
- The number of conflicts is shown at once. `list_conflicts` is an answer of the server: it is asked again
  with each change, and with each `event: sync`, since a conflict can leave the list without a change.
- `settle()` of the store keeps one side of a conflict. It sends the `version` of the list and the file that
  were seen, one choice at a time, and is over once the new list is shown. So no button is pressed on a
  list that is not true any more. The notice of it has `settles`. While that is there, Undo and Ctrl Z do what
  its button does: Undo of all the `changes`, the last one first, or "Keep mine after all". Without a button
  they do nothing. The notice comes with the end of the choice, so its button works at once.
- An answer that is lost may be of a choice that was made. The list is read again: when the conflict has left
  it, the notice says that the choice may have been made, and "Keep mine after all" is there after theirs.
  It stays when its own answer is lost. When mine was kept by then, the server refuses it a second time.
- What was settled in this page is remembered until the list has it again. One that was kept while the main
  server was away can come back under its number (R25, R31), and is a conflict like any other then.
- `ConnectForm` is the form in Settings and on the first screen, so a refusal is told the same way in
  both. On the first screen it stays as "Connecting" until the budget is loaded, and the app takes its
  place then. Nothing there starts a budget meanwhile.
- A connect goes on when its form is closed, and is in the store until it ends: `Joining`. The form
  tells a refusal while it is open, and the notice does when it is not. What was asked goes with the
  form. A refused disconnect is told the same way.
- What is asked before a budget is replaced comes from the server, so its counts are right also when the
  page has not heard of them. The page shows `message`, and of `next` only how to keep what is here: the
  rest is for a terminal. When the file of the budget is missing or damaged the form has other words,
  since only the list of what waits can be kept. When it is the same budget with another history, what waits
  stays in the list of conflicts, and the form does not say that it is kept beside the budget.
- An answer to one of these is left out when the stream said something newer meanwhile.
- A connect that ends with `internal`, or without an answer, may be done all the same. The server
  answers nothing while a budget that is decided is not in its place. So `get_sync` is asked until it
  answers, and that says how it ended. Nobody can connect again before.
- A connect may bring another history. The notice then says that this computer is connected and where
  the budget before is kept, and the list of what waited for it, in the place of "The budget was
  replaced by another one."
- A write that is only in the queue is answered with `queued` and without `change` or `record`. The
  budget here is without it until the stream brings it, so its notice has no Undo, and a form that opens
  what it made only closes. An Undo that was pressed before that answer is refused with words of its own.
  One with `queued` and a `change` was made on the budget here, and is like any other.

### The hooks

A read is typed by the name of the operation. So is a write, and its input.

```tsx
import { useAmount, useOpened, usePreview, useRead, useWrite } from "../../store";

const { data, problem } = useRead("get_month", { month: "2026-12" });
```

A form that says what it would do, then does it:

```tsx
const { amount, problem } = useAmount(typed); // "120+35.50", as it was typed
const { result } = usePreview("assign", amount && { category, amount: typed });
const opened = useOpened();
const run = useWrite();

const save = async () => {
  const sent = run("assign", { category, amount: typed }, { basedOn: opened });
  if (sent.predicted || (await sent).result) close();
};
```

| Hook | What it gives |
|---|---|
| `useRead(name, input)` | `data` or `problem`. Of the file, also `waiting`, and no `data` at first |
| `seen` of those that need the file | what the answer had seen, for the `basedOn` of an Undo in a list |
| `useLines(name, input)` | the `lines` of `find_transactions` or `list_changes`, and `more` for the `onEnd` of a `VirtualList` |
| `useWrite()` | `run(name, input, { basedOn, quiet })`. `quiet` leaves the notice out, or answers for a problem whether to |
| `usePreview(name, input)` | the `result` of a write that is not done, or its `problem`. Nothing without an input |
| `useOpened()` | what had been seen when the form opened: with it as `basedOn`, a change of the same thing by another since then refuses the write. The form can stay open: the next press is on what it shows by then |
| `useSeen()` | a function that gives the same at a moment of your choice, for a field that is typed in place |
| `useDraft(name)` | what is `typed` in a form, kept when it closes until `clear`, for as long as the budget is the same one. Only the fields a person touched, so the others follow the budget |
| `useUnsaved(is)` | nothing. It says that something is typed and not saved, so that the notice tells when it is lost with its budget. A form of the budget that is typed in and has no `useDraft` has it |
| `useAmount(text)` | the amount in a field, or what is wrong with it |
| `useDay(date)`, `useMonth(month)` | a date in words, `short` without the weekday; a month in words, with the ones around it |
| `useMonths(count, from)` | months in a row, for a calendar or a list to choose from |
| `useToday()`, `useSettings()` | today by the server's clock; the currency and the formats |
| `useStatus()` | the file, the connected apps, the limits, the last check and the backups. Asked each time it is shown |
| `useAdmin()` | `run(name, input)` for what is about the file and the connected apps, under `/v1/admin`. It is not in History. A refusal is in the notice |
| `useSync()` | how this computer follows its main server. Nothing until the server said so |
| `useConflicts()` | the `list` of what was set aside, `settle(conflict, keep)`, `settling` while a choice is on its way, and `wasSettledHere(id)`, which tells a choice of this page from one that somebody else made |
| `useMainServer()` | `syncNow`, `connectMain(file, replace)`, `disconnectMain(evenIfQueued)`, and `joining`: the connect that is under way or was refused. `chooseFile` is there only in the desktop window |
| `useConnection()` | whether the server is there, and how many writes wait for it |

A `result` has two sentences for a person: `did`, for the notice, and `leaves`, for a form: "Leaves
6 080.00 in Vacation and 0.00 in Eating out."

An answer keeps the objects of the parts that a write did not change. A row in `memo` that takes its
category as it came is only drawn when that category changed.

The notice says the `did` of each write, or why it was refused and what to do. A screen shows nothing
of its own for it. `get_category` and `get_loan` have no `transactions` in the page: ask
`find_transactions` for them.

### The types

`npm run types` writes `src/api/generated.ts` from `docs/openapi.json`, and the lint fails when it is
out of date. `Reads`, `Writes`, `Admin` and `Syncs` map the name of an operation to its input and result.

## Running it

| Command in `ui/` | Shows |
|---|---|
| `npm run dev` | the budget of the `kanz serve` that runs. `/v1` is passed on to it with the token of its `server.json`, looked for in `KANZ_DATA_DIR` or the usual place |
| `npm run dev:mock` | the sample budget, without a server. At `/?new`, a budget that was not started. At `/?sync=offline`, one that follows a main server |

Every script builds the rules first when they are missing or older than their sources. It needs cargo;
`rust-toolchain.toml` brings the target. The module is a file of its own, so it compiles while it
loads, beside the first snapshot. There is a second one for the mock mode and the tests, with a
stand-in for the server in it, and a build for use has only the first.

## The mock mode

The same store, with `mock/MockServer.ts` in the place of HTTP. Writes are planned and applied by the
rules, so they are real, and are gone when the page is loaded again. The answers that need the file
are recorded from the real operations on the sample budget, on 2026-12-15. A write changes one thing
in them: a change of History that is undone or redone says so. One transaction, asked by its number,
is found in any recorded list. While the sample is a copy with a queue, the last changes of History are
the queued ones.

`mock/syncing.ts` has every state and every reason of following a main server, with a name each. A test
holds their words to the table in the plan. `?sync=revoked&queued=3&conflicts=2` opens the sample in
one, and `&missing` leaves out the file of its budget. In the form, the name of the file says what comes of a connect: `/media/usb/laptop.kanz` works,
`other.kanz` is of another budget, `changed.kanz` of the same one without a change that was made here, `slow.kanz` takes 20 seconds, and `no-answer.kanz`, `revoked.kanz`
and the other names in `REFUSALS` are refused. `?new` opens a budget that was not started, and a connect there
brings the sample.

`mock/conflicts.ts` has the seven conflicts of the sample. `?sync=connected&conflicts=7` lists them, and a
larger number makes a long list. Keep mine makes the change with the rules, so its figures and its Undo
are real. With `&takes=9000` it takes nine seconds, and with `&elsewhere=14` somebody else settles that one
after a moment.

To record one more, add the call to a file of your screen in `mock/calls/`, then write the answers:

```json
[{ "name": "find_transactions", "input": { "show": "deleted" } },
 { "name": "find_transactions", "input": {}, "each": "account" }]
```

```sh
KANZ_WRITE=1 cargo test -p kanz-wasm --test recorded
```

`each` makes the call once for every `account`, `group`, `category` or `change`. A list is recorded
whole and the mock cuts the pages, so leave `limit` and `offset` out. Without `KANZ_WRITE` the test
fails when a recording is not what the server answers.

## Parts

Each part takes plain props and fetches nothing. `docs/design/DESIGN.md` says what each is for, and
the gallery shows every one in every state.

- **Colours.** Only `src/styles/tokens.css`, a copy of the design's, has colours in it: the lint
  fails on any other, and a test on a copy that differs. A group's colour comes with the budget: a
  part takes it as `colour` and its CSS reads it as `var(--h)`.
- **Blue.** `--blue` is Ready to assign, the field being typed in and the focus. `styles/look.test.ts` lists
  every rule that has it, so another use is decided there.
- **Two faces.** `body` is in Barlow (`--text`), and `h1` to `h3` in Barlow Semi Condensed (`--cond`). An amount
  with an element of its own asks for `--cond` beside its `tabular-nums`, and so does a title that is not a
  heading. An amount in a sentence, a date, a time and a count stay in Barlow. Barlow has the weights 400 to
  600, so a name that is current or selected is 600. The test holds the list of what has `tabular-nums`
  without the condensed face.
- **Fonts.** Both come from npm (`@fontsource/barlow` and `@fontsource/barlow-semi-condensed`) into the build:
  `styles/fonts.css` names each weight, and `main.tsx` waits for all of them before the first drawing.
- **Sizes, radii, motion.** A new rule takes `--size-…`, `--radius-…`, `--control` and `--motion-…` of the tokens.
  The motions are 0 when the system asks for less motion, so a part asks nothing itself. `styles/scale.test.ts`
  fails on a `font-size` or a `border-radius` that is no token (half is for a dot), and on a text under 15 px
  that is heavier than 500, in every stylesheet.
- **What is current.** `--current` is the ground of the current line of the sidebar, with ink on it. `--side` is the
  ground of a selected row and of what the pointer is on in a list to choose from. `--hover` is the ground of a
  row that opens, under the pointer. What is drawn over a row and hides it takes `--row-ground`.
- **Buttons.** `Button` has the looks `plain`, which is the default, `main`, `minor` and `danger`. The last two
  ask for an `icon`. `figure` is an amount after the words, and `why` the reason it cannot be used, which is
  beside it while it is `disabled`. `LinkButton` is a `minor` one that leads to another screen, and
  `WordButton` an underlined word at the end of a line. What deletes is in `<Actions apart>`, a line of its
  own. No stylesheet but `Button.css` gives a button a size: `look.test.ts` holds that, and the rest of this.
- **Chips.** `Chip` is the tinted ground of an overspent figure (`bad`) or of what is more needed (`need`).
  `RowFigure`, `TrackWords` and the figures of the header bring it with their tone.
- **Rows.** `Row` is a line of any list. A button under the whole line opens it, so that a row can
  also hold a field or another button: say so with `holds`, or a screen reader will not find it.
  `RowName`, `RowWords` and `RowFigure` are its usual cells. With `to` it is a link instead.
- **Lists.** `List` is for rows that are all drawn, headings among them. `VirtualList` is for long
  ones, and draws only the lines in view. In both, Tab stops once, and Up, Down, Home and End walk. `onWalk`
  is told the row a key went to: by its item in a `VirtualList`, by the `id` of the `Row` in a `List`.
- **What opens** is [a drawer, a modal or a popover](#what-opens).
- **Small parts.** `Details.tsx` has what stands in those three and on Home: `Facts`, `Lead`, `Hint`, `Actions` and
  `Lines`.
- **Fields.** `Fields.css` makes every field as high as `--control`, with ink for what is typed and `--empty` for
  a placeholder, so a screen sets neither. The look `big` of an `AmountField`, for a transaction, is the one that
  is higher, and it shows its label. Its `placeholder` is a zero that `useAmount("0")` writes. `FieldStates.tsx` in
  the gallery has each field empty, filled, in focus, refused and switched off.
  An `AmountField` holds the text as it was typed; `kanz-core` reads it. A `DateField`
  draws the text it is given and uses the browser's date field for typing and picking. `Select`
  finds an option by typing, and its list opens above the field when there is no room under it. One
  that takes new names keeps what was typed when the focus leaves it. `MonthField` is a month to come,
  and `LoanTerms` the terms of a loan, new or not.
- **Before saving.** `Says` is the line of a form with what a write would do, or why it would be
  refused: the `notes` of a preview, or its `problem`. Empty, it takes no room in a modal and a drawer. In a
  popover and on the first screen it keeps its line, as the buttons are right under it.
- **Words.** A screen has a sentence only when something is wrong, is blocked or cannot be taken back:
  [DESIGN.md](../design/DESIGN.md#when-a-sentence-is-on-the-screen) has the rule. A button that is off gets its
  `why`, which for a refused preview is `problem.message`.

## What opens

[DESIGN.md](../design/DESIGN.md#what-opens-where) says what opens in which. All three take a `title`, a
`label` when the title does not say enough to a screen reader, `onClose`, `onSubmit`, `foot` and what is in
them.

- **`onClose`** is what Esc does, and the cross of a drawer. The screen closes it. While a drawer shows a
  form, give it what goes back to the drawer: then Esc and Cancel close the form first, with no `useKeys` of
  your own.
- **`onSubmit`** makes a form of it, foot included. So the button that commits is a `type="submit"` in the
  `foot`, and Enter in a field does the same. Do not put a `<form>` in one.
- **`foot`** has the buttons, Cancel first and what commits last. They are on the right, and the `why` of a
  button that is `disabled` on the left, so nothing moves when it goes.
- **One way out.** A drawer has a cross, and with `onSubmit` it has none: Cancel in its foot is the way out. A
  modal and a popover never have one. `Gallery.test.tsx` holds it for every scene.
- **The focus** goes to the field with `autoFocus`, else to the part itself. So a question has the focus and
  none of its buttons, and Enter answers nothing. When it closes, the focus goes back to where it was, or to
  the open row of the list (`openRow` in `parts/focus.ts`) when that is gone. Nothing happens when it is
  elsewhere by then.
- **In it**, things are 14 px apart. A `<section>` is a part whose things are closer together. `Facts`, `Lead`,
  `Hint`, `Actions` and `Lines` are the same as on Home. Each one is a container named `page` of its own, so
  a layout in it follows **its** width: a drawer, a modal and a popover are always `small`.
- **A field** in it shows its list over it. That holds as long as no element around the field has a
  `transform`, a `filter` or a `contain`: the list is placed in the window and would go elsewhere. The motion
  of a part leaves none behind, and `styles/layers.test.ts` holds that.

### A drawer

```tsx
<Page
  drawer={
    open && (
      <Drawer key={open.id} title={name} words={group} figure={available.text} tone="bad"
        beside={open.beside} onClose={close}>…</Drawer>
    )
  }
>
```

- It takes the `key` of what is open. The place around it stays, so another one in it does not move.
- `words` and `figure` are under the title, which is read whole. `tone` gives the figure its ground.
- It is 380 px wide (`--drawer`) and is in `main`, whose container is the page beside it. So the page has its
  widths by what is left. From a window of 1260 px it is beside the page, which then has 640 px or more. Below
  that it lies over the page, with a line and a shadow. The notice stays in the middle of what is left, and
  over the foot of a drawer that lies over the page.
- **The arrows walk the list and the drawer follows.** While it is open, give the list an `onWalk` that opens
  the row with `beside`, which leaves the focus in the list. A click and Enter open it without, and the focus
  goes in, also when the drawer has that row already:

  ```tsx
  const [open, setOpen] = useState<{ id: number; beside: boolean }>();
  <VirtualList onWalk={open && (({ id }) => setOpen({ id, beside: true }))} … />
  <Row onOpen={() => setOpen({ id, beside: false })} … />
  ```

  Where `open` is in the address, `beside` is a state of the screen, and following replaces the entry, or Back
  goes through every row. Nothing in a drawer that follows has `autoFocus`.
- **The address is written once the arrows rest.** Chromium drops changes of the address after about 200 in a
  short time, and a held arrow gets there in seconds. `frame/addressAtRest.ts` stands between the router and
  the history of the browser: a change that an arrow made waits there until no other came for 150 ms. The
  router has it at once, so the screens and the drawer never wait and do nothing for this. Any other key and
  a press of the pointer write it first, so Esc, Enter, a click, the keys of Back and a reload find it right.
  The walk `address` of `desktop/scripts/` holds it, with the limit of Chromium on.

### A modal

```tsx
<Modal title="New goal" width={520} onClose={close} onSubmit={save}
  foot={<><Button onClick={close}>Cancel</Button><Button look="main" type="submit">Add</Button></>}>
  …
</Modal>
```

- `width` is 380 for one field or a question, 520 for a form, which it is without one, and 660 for fields
  beside each other. In a narrower window it is as wide as there is room.
- It is `Dialog` with a title and a foot. The browser's own dialog keeps the page behind from use, and
  `Dialog` keeps Tab inside. A click beside it does nothing, as what was typed would be gone.
- Draw it from anywhere: it goes to the end of the document. Its top stays where it is when a line comes.
- **The notice is behind it** and cannot be used or heard from there. So a form in a modal tells a refusal
  itself: `run(name, input, { quiet: true })` leaves it out of the notice, and the problem goes in `Says` or is
  the `error` of its field. What was done is still in the notice, which is there once the modal is closed.
  `useCommit` of the store does this, and closes the modal when the write is made.

### A popover

```tsx
<Popover title={`Assign to ${name}`} anchor={openRow} onClose={close} onSubmit={save}
  foot={<><Button onClick={close}>Cancel</Button><Button look="main" type="submit">Assign</Button></>}>
  <AmountField look="line" label="Amount to assign" … autoFocus />
</Popover>
```

- `anchor` is a function that finds the row or the button. It is asked each time the popover is placed, since a
  row can be drawn anew. `openRow` is the open row of the list. For a button, `() => button.current`.
- It is under its anchor, above it when only there is room, and always in the window. It follows when the
  list scrolls.
- A press outside closes it and does what it was for. A press on the button that opened it only closes it. It
  closes too when the focus goes elsewhere. Tab past its last button goes on from what opened it.
- The title says what the amount is for, so the field has the look `line`, whose label only a screen reader
  is told.
- Draw it from anywhere: it goes to the end of the document, or of the dialog that its anchor is in. One in a
  modal is drawn by what is in that modal, or its Esc would close the modal.

### What lies over what

| Over | What | `z-index` |
|---|---|---|
| | what is in the page | 1, 2 |
| the page | a drawer | 3 |
| a drawer | a popover, the whole sidebar in a narrow window | 4 |
| a popover | the notice | 5 |
| the notice | the options of a field in the page, the words of an icon in the strip | 6 |
| everything | a modal and Search, as the browser's dialog | none |

The options of a field in a drawer, a modal or a popover are over that part, and as high as it over the rest.

## Keys

`frame/keys.ts` has every key in one table. `useKeys({ assign: …, close: … })` answers to them while a
component is on the screen. What lies over the rest is asked first: a popover, then a modal, a drawer, the
screen, the frame. Of two at the same level the newest is asked first. So Esc closes one thing at a time,
also when a drawer is drawn anew under a popover.

- What is in a part answers at the level of that part, by a context. Nothing has to be said for it.
- A part that opens calls `useLevel("drawer")`, or `"popover"` or `"dialog"`, gives the level to its own
  `useKeys`, and to what is in it with `LevelContext`. `Drawer`, `Popover` and `Dialog` do.
- While a dialog is open, only what is in it answers. Its Esc comes from the browser.

While a person types in a field only Esc, Enter and the Ctrl keys answer. A key that a part has used goes no
further.

## The screens

What is open or chosen is in the address, so Back works and other screens can link to it. What is
typed is not.

### Home

`/?open=cover-18` is what there is to do, with one thing open: `sort-` and a transaction, `cover-` or
`fund-` and a category, `reconcile-` and an account, `conflict-` and a conflict.

- `things.ts` puts the lists of `get_overview` in one, and remembers the place of what is open. When it
  is settled, by a person or by another writer, what comes next takes its place.
- `ToSettle.tsx` has the forms, which are those of the other screens: Cover, Fund and Move money are
  Budget's, and the real balance is the one of an account.
- The focus goes to the part beside the list when the button that was pressed goes away.
- What comes in the place of a thing that was settled takes no click of the pointer in its first half second
  (`parts/useMeant.ts`), so a double click on Fund funds one target. One that was chosen in the list has no
  such wait. "Add an adjustment" has it too, as it comes where Check was.
- The conflicts come first. They are no part of the budget in the page, so `conflicts` of `to_do` is 0 there,
  and the page counts them by `get_sync`. The part beside the list waits for `list_conflicts` before it opens
  the first thing, on a main server too. Ten are in the list, and "All of them" leads to their own screen.
- A conflict that somebody else settled stays open and says so, as in the drawer of its screen. `ToChoose.tsx`
  draws both states with the parts of that screen.

### Budget

`screens/budget/`, at `/budget/2026-12?show=overspent&open=14`: the month, the filter and the category
in the drawer. The arrows take the place of the entry, so Back leaves the drawer in one step.

- `Budget.tsx` has the header, the strip, the bar of filters and the two columns. `columns.ts` cuts
  the groups where the columns are nearest to the same height.
- `Groups.tsx` draws a category as a bar or as three figures. The length of a bar is what was
  assigned, and goes on to what was spent when money of the months before paid for it. Red is what
  nothing paid for.
- `AssignedField.tsx` is the amount typed in place. The next field is found by its category, after
  the write: that can move the groups to other columns. Esc goes from an amount to its category,
  where the arrows, Enter, A and M are, and Shift Tab to the group.
- `CategoryDrawer.tsx` is the category that is open. The page asks `get_category` what covers it. Home shows the same Cover and Fund.
- `forms.tsx` has Assign, Move money and Cover, in a popover on the row of the category. A and M open it with
  nothing else open too. Which one is open is a state of the screen and not in the address. A popover whose
  category has no row, as its group is folded, is under the title of the drawer. `MoveForm` is the same as a
  part of the page, for Home.
- Once a form is done, or a button of the drawer went away with what it did, the focus is on the row, where
  the arrows go on. After Esc and Cancel it is where it was.
- `kept.ts` remembers the view and the folded groups on this computer, in `localStorage`. A test
  clears it first.

### Goals

`/goals?open=<category>` opens a goal in a drawer, with `&change=yes` its form there, and `?open=new` a new
one in a modal. `?show=needed` leaves what needs more this month.

- A line is as long as the months to its goal, of the thirteen from `useMonths`, and is filled by the
  share saved. The page works out those lengths and nothing else: how a goal gets there is the
  `outlook` of its target, which `outlook.ts` gives only when it is behind or paused, and what a change would ask for is a note of the preview of `set_goal`.
- What a line still needs is written after its dot, or before it where that leaves the share to be read.
  With no room for the words, the amount is there alone. The name of the row always says all of it.
- An overspent goal has Cover in its drawer, the popover of Budget on that button.
- Fund targets names the categories in the order they are due, so what there is goes to the soonest.
- With a goal open the arrows open the next one and take the place of its address. A loan opens on its own
  screen, so the last goal stays while they go past one. So does a goal whose form is open, with what is
  typed in it.

### A loan

`screens/loan/` is what `/accounts/:id` shows for a loan. `?open=payment` opens the form of a payment,
`?open=terms` and `?open=target` a modal, and `?all=yes` lists every payment.

- The curve is the `history` and the `plan` of `get_loan`, and the ink line its `what_if`. A table
  beside it has the start, each January, today and the end for a screen reader.
- A line of the plan that can be changed is a button over the whole line.
- A payment links to its `other_side`: the transaction of the budget account, which Spending lists.

### Reports

`/reports?group=` and `?category=` are the levels, `?show=income` the second tab, `?month=` the month
that is chosen and `?last=` the last month of the six. An address with none of them is this month at
the top. `spending_report` and `income_report` are computed in the page; only the transactions wait
for the server.

- The sentences under the figure are the `said` of the reports, one for each month, and the periods to
  choose from their `periods`. The page only draws heights from `milli`.
- The rows keep their order when another month is chosen, so that nothing moves under the pointer.
- The columns are buttons that lie over a drawing. What the chart and the small bars show is also a
  table for a screen reader. The chart of the second tab is one picture: its list has every figure.
- Another level takes away the row that was used. The focus goes to the name of the new level, and on
  the way up to the row one came from.

### History

`?show=`, `?text=` and `?month=` narrow the list, and `?open=` is the change in the drawer. What is typed
goes to the address a moment after the last key, in the same entry, so Back does not go through it
letter by letter.

- `get_change` has all the words of the drawer: `title` and `words` are the sentence in two, `taking_back`
  says why neither Undo nor Redo is there, and is shown only then, and `choices` what each choice does when later changes need this one.
- The column of the day is as wide as the widest day with its year, in every window. It does not follow
  the lines, so it stays where it is when more of them come.
- A change that came from another device on a later day has `made`, which says when it was made. Its
  line has it after the sentence.
- A change with `queued` has "Queued" at the end of its line, and its name for a screen reader ends with a
  sentence. The drawer has the words for as long as it is open: once the main server has the change they
  are hidden and keep their room, so nothing moves.
- A queued change gets another number once it is saved. `get_change` still finds it under the old one,
  which the address keeps. The drawer stays, and the list selects the number that came back. A line with
  the focus that is drawn anew under another number keeps it: `VirtualList` sees to that.
- Undo or Redo of the frame, right after a write of the page, waits for the answer to that write and then
  names its change. It is based on that write, and what somebody else did elsewhere just before does
  not refuse it. A second Undo in the same moment names no change, and may be refused for that.
- Undo in a line runs at once. When the answer is `needs_choice` there is no notice: the change opens,
  and the drawer has the choice.
- Undo or Redo is in the foot of the drawer, and the choices are in its body, each with its words. A long
  before and after goes under its name.
- `walked` is the change that the arrows brought to the drawer: the focus stays in the list then. Conflicts
  has the same. The arrows navigate with `flushSync`, which needs the `RouterProvider` of `react-router/dom`:
  without it the page draws a moment later, and a held arrow is ahead of the drawer and of the list.
- Undo in a line is out of the tab order, which would stop at thousands of them. From the keyboard,
  Enter opens the change, where the same button is.

### Conflicts

`?open=` is the conflict in the drawer. [DESIGN.md](../design/DESIGN.md#a-conflict) says what it shows.

- `useOpenConflict.ts` holds what the person has in front of them. It compares what they read: another
  sentence, figure or choice is a change, and "yesterday" in the place of "today" is none.
- The drawer has a `key` of the conflict and of each time it was not what it had been. It is drawn anew
  then, also while the arrows walk the list, so the focus is on the drawer and never on a button that
  says something else by now.
- One that was settled in this page gives its place to the next one. One that left by itself stays.
- The next conflict has its buttons where those of the one before were. So a click of the pointer counts only
  when it began once the button had been there for half a second: `parts/useMeant.ts`. On Home that holds for
  every thing that comes in the place of another, and every notice has it, as it can come down where the
  button was. The time is that of the press (`event.timeStamp`), since a busy page can get to it later. The
  keyboard has no such wait: the focus is on no button then, and a click that is not taken does not bring it.
- While the server answers `list_conflicts` with a problem, Home has its message in the place of the conflict
  that is open. The conflict comes back with the list.
- `Choice.tsx` has the two sides, for the drawer and for Home. A button that waits is `aria-disabled` and not
  `disabled`: it keeps the focus.
- In the drawer the sides and the later changes are under each other. On Home the sides are beside each
  other in a page of more than 1000 pixels. The scenes `conflict…` of the gallery have the states that no
  address reaches.

### Settings

`/settings/:section?`. General has "Where the budget lives" (`MainServer.tsx`). `#main-server` in the
address takes the focus there, as the status in the sidebar does.

- Each form is a modal. `?open=connect` is `Connect.tsx`, with what is asked before another budget is replaced:
  that comes in the same modal, which then has the focus. `?open=disconnect` is `Disconnect.tsx`. Closing either
  stops nothing that is under way, so its button says Close then.
- `ConnectForm.tsx` has the field and the button of the file. The first screen uses them too, in a form of its
  own.
- `Edit.tsx` is the modal of a group, a category and an account. Rename commits the name and closes it. What else
  is in it is done at once (`useAtOnce.ts`), and the modal tells how it went, as the notice is behind it. Once
  something was done, its Cancel says Done, as it takes nothing back. A new group or category stays open in
  the same way, for the next one.
- The page sends the path of the file and never reads it. "Choose the file" is there only in the desktop
  window, which can tell a path: see [Desktop](desktop.md#kanzapp). In a browser a line under the
  field asks for the whole path.
- `file_version` of `get_status` is 0 while a copy has no budget. Settings then promises nothing about
  changes that are kept.

### Transactions

`screens/transaction/` is shared by Spending and by an account: the list, the form, and the page
around them.

- `Transactions.tsx` is the page: the bar, the list and the drawer. `usePlace.ts` reads and changes the
  address, `/spending?open=&show=&text=&account=&month=&category=&group=`. Without `month` it
  is this month, or every month when a category or a group is given. Those two have no
  field of their own, so the bar says them, with a button that takes them off.
- `TransactionList.tsx` draws the lines in view. A date is written once for its day, and a screen
  reader is told it on every line. A line is chosen with the square before it, with Space, or with
  Shift and the arrows. `ChosenTransactions.tsx` is then the drawer, with what can be done with all of
  them, and the focus stays in the list. A split shows its parts under it with a click on "Split, 2
  categories" or with Right, and Left puts them away. `under` of `VirtualList` tells how much room they take.
- `OpenTransaction.tsx` is the drawer of the one that is open. It asks for it by its number when it is not
  among the lines that are loaded. The arrows walk the list and it follows, in the place of the same step of
  Back. A deleted one shows what it was, and Restore.
- `TransactionForm.tsx` adds in a modal and edits in the drawer, with the same fields in one column, in the
  order they are typed. A transfer asks for its two accounts before the category, as they decide whether it
  takes one. Its title is a `SuggestField`: what is typed is what it holds, and a title used before is only
  taken with the arrows or the pointer. One that was used before brings its category, until another is
  chosen. In the drawer no field has `autoFocus`, as the drawer follows the arrows. Once the drawer has the
  focus, the form gives it to the amount, or to the category when that is what is missing.
  `frame/over/AddTransaction.tsx` opens the modal on every screen.

### An account

`/accounts/:id` is the same list with the balance after each line, and `?open=reconcile` the modal
that compares it with the bank. The operations say the difference and what to do about it. When it differs
the field is gone and the modal has the focus, as with any question: the Enter that checked may come twice,
and the second one must not add an adjustment that nobody has read about. Home has the same check in its page,
with `useReconcile` and `ReconcileForm`. A loan is
`screens/loan/`.

## Tests

- Beside each part: its keys, its focus and what a screen reader is told, in jsdom.
- **A screen**: `renderOnSample(<Screen />)` of `src/test/page.tsx` draws it on the sample budget with
  the store of the mock mode, and `openApp("/budget/2026-12")` draws the whole app at an address. Both
  also give the `store`. A write shows in the same step; `await` what `run` gives for its answer.
- `store/store.property.test.ts`: writes, refusals, lost connections, reordered messages and another
  writer, in any order, end in the budget the server has, and never show a change twice.
- `crates/kanz-wasm/tests/predictions.rs`: every write of the sample budget, planned as the page does,
  says and changes what the server did.
- `*.timing.test.tsx`: a keystroke in a select list, in a list of 30 000 lines, in the search of
  History, in the transaction form and in a form with a preview takes less than 16 ms. So does a step
  of the scroll of 30 000 transactions, and showing a write on a budget of five years, on Budget too.
  Going to another screen, opening a category, an arrow that its drawer follows and a form on a row take
  less than 100 ms on the same budget, and so does opening a drawer, a modal and a popover in the gallery, and
  a transaction, the next one and a new one on Spending, on the sample. Of 2 000 conflicts only the lines in
  view are drawn, and one opens in less than 50 ms. A read of
  the page takes less than 5 ms. They run one at a time, with the loose bound unless
  `KANZ_REQUIRE_TIME_BUDGETS=1`.
- `scripts/bundle.test.mjs`: a build for use has no gallery, no sample, no stand-in for the server and
  no address outside, and it brings its seven font files.
- `styles/tokens.test.ts` and `styles/look.test.ts`: the tokens are the same in their four files, what is written on
  each ground has a contrast of 4.5 to 1, a placeholder too, and the stylesheets keep to the look.
- `styles/layers.test.ts`: what lies over what, the width of a drawer and of the page beside it, and that a
  part leaves nothing of its motion.
- `styles/scale.test.ts`: every size of type and every radius is on the scale of the tokens.
