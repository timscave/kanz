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
| `src/styles/` | the tokens, the font, the base styles |
| `src/mock/`, `src/gallery/` | the sample budget and the gallery, left out of a build for use |
| `scripts/` | the colour check and the comparison with the mocks |

The routes are in the hash and the paths of the files are relative, so one build works from the
server and under `kanz://`. Home is in the first file; the other screens are loaded when they are
opened.

| Address | Screen |
|---|---|
| `/` | Home |
| `/budget/:month?` | Budget, in a month written `2026-12` |
| `/spending`, `/goals`, `/reports`, `/history` | the screens of those names |
| `/accounts/:id` | an account, or a loan |
| `/settings/:section?` | Settings |

`frame/addresses.ts` is the one source for a link to them.

## The frame

`Frame` is around every screen. What it shows and what its buttons do comes from the context
`FrameData` (`useFrame`): the accounts, the count of things to do, what Undo and Redo are about, the
notice, and a callback for each button. The store gives it. In the mock mode `mock/MockApp.tsx` does.

A screen is a `Page` with a `PageHeader` in it. A `Band` goes in the `band` of the `Page`: it stays
at the bottom while the rest scrolls.

## Parts

Each part takes plain props and fetches nothing. `docs/design/DESIGN.md` says what each is for, and
the gallery shows every one in every state.

- **Colours.** Only `src/styles/tokens.css`, a copy of the design's, has colours in it: the lint
  fails on any other, and a test on a copy that differs. A group's colour comes with the budget: a
  part takes it as `colour` and its CSS reads it as `var(--h)`.
- **Rows.** `Row` is a line of any list. A button under the whole line opens it, so that a row can
  also hold a field or another button: say so with `holds`, or a screen reader will not find it.
  `RowName`, `RowWords` and `RowFigure` are its usual cells.
- **Lists.** `List` is for rows that are all drawn, headings among them. `VirtualList` is for long
  ones, and draws only the lines in view. In both, Tab stops once, and Up, Down, Home and End walk.
- **The band** takes the focus when it opens and gives it back when it closes. Give it the `key` of
  what is open.
- **Fields.** An `AmountField` holds the text as it was typed; `kanz-core` reads it. A `DateField`
  draws the text it is given and uses the browser's date field for typing and picking. `Select`
  finds an option by typing, and its list opens above the field when there is no room under it.

## Keys

`frame/keys.ts` has every key in one table. `useKeys({ assign: …, close: … })` answers to them while a
component is on the screen, and the newest one that answers is the one used: the band, then the
screen, then the frame. While a person types in a field only Esc, Enter and the Ctrl keys answer. A
key that a part has used, and every key under an open dialog, goes no further.

## Comparing with the mocks

`npm run compare -- <mock> …` in `ui/` builds the page with the sample budget, and draws it and the
mock at 1280x800 in Chromium (`KANZ_CHROMIUM`, or `/usr/bin/chromium`). It prints the share of pixels
that differ and leaves three pictures for each in `ui/compare/`: the page's, the mock's, and the
differences in red.

| Call | What is compared |
|---|---|
| `npm run compare -- budget` | the screen of the mock |
| `npm run compare -- --frame budget` | the sidebar alone |
| `npm run compare -- --scene budget-open` | the mock made of the shared parts, from the gallery |

A mock longer than the window has Settings lower than the page, which keeps it in view.

## Tests

- Beside each part: its keys, its focus and what a screen reader is told, in jsdom.
- `*.timing.test.tsx`: a keystroke in a select list and in a list of 30 000 lines takes less than
  16 ms. They run one at a time, with the loose bound unless `KANZ_REQUIRE_TIME_BUDGETS=1`.
- `scripts/bundle.test.mjs`: a build for use has no gallery, no sample and no address outside.
