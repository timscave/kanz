# The design

The look, the shared parts, the screens, the keyboard and the words. The mocks are the specification;
this file says how to read them.

| Here | What |
|---|---|
| [`tokens.css`](tokens.css), [`tokens.json`](tokens.json) | the colours, the type, the sizes and the rules for bars |
| [`logo.svg`](logo.svg) | the mark |
| [`icons/`](icons) | 25 icons, one SVG each |
| [`sample.json`](sample.json) | the invented budget every mock shows |
| [`mocks/`](mocks) | 34 screens as plain HTML |
| [`screens/`](screens) | a picture of each mock at 1280x800, and the whole page for the long ones |

Desktop only: one layout, built for 1280x800 and wider, that does not break down to about 1100 px.
Light only.

## How to read the mocks

Each file in [`mocks/`](mocks) is a finished screen as static HTML with its CSS inline. Open one in a
browser at 1280x800. They are the specification for layout, sizes, colours and wording. Take the
values from them (and from `tokens.css`), do not copy their code: the CSS class names are short
because a generator wrote them. `screens/` has a picture of each, and of the whole page for the long
ones.

[`sample.json`](sample.json) is the budget they show: 18 groups, 50 categories, 13 goals, 3 loans, December
2026, today is Tuesday 15 December. Use it as the seed for demos and for screenshot tests, so a
picture of the app can be laid over the mock.

## The look

- **Layout.** A 240 px sidebar in pale blue (`--side`) on a white page. The sidebar holds the mark and
  the name, the search field, six screens with icons, the accounts with their balances, and Settings
  at the bottom. The page has 20 px above, 28 px on the left and 36 px on the right.
- **Type.** Barlow Semi Condensed, weights 400 to 700. Figures always tabular. Sizes in
  `tokens.json`.
- **Colour.** Ink, slate, one blue, one red, one brown, and a hue per group. Blue means money not yet
  given a job, the one main button and the field being typed in. Red means overspent and nothing
  else. Brown (`--needs`) means "more needed" and "needs a category".
- **Group colours.** Twelve hues; with more than twelve groups, hues repeat. A group keeps its colour
  on every screen: the square before its name, its bars, its part of the strip, its goals' lines,
  its columns in Reports.
- **Lines over boxes.** Rows are 31 px high with a 1 px line between them. A section starts with a
  small bold capital heading and ends where the next begins. There are no cards, no shadows on the
  page, no coloured stripes, no badges except the count beside Home.
- **Numbers.** `1 234.56`: a narrow no-break space (U+202F) for thousands, two decimals, a real minus
  sign (U+2212). No currency symbol beside every amount. The format comes from Settings and from one
  formatter in `kanz-core`, used by the server's results and the page alike.
- **The mark.** `logo.svg`: a tilted bar with a blue dot above and an ink dot below.
- **Icons.** `icons/`: round strokes and one dot. In the sidebar the dot turns blue on the current
  screen. No icons beside the accounts.

## The parts every screen shares

| Part | What it is | Where to see it |
|---|---|---|
| Header | The title at 32 px (the month with arrows on Budget, the date on Home, the account's name on an account), then Undo, Redo and the blue **Add transaction** on the right. Under it one line of figures. | every mock |
| Bar | A line under the header: filters as words with a count on the left (the current one bold and underlined), fields and buttons on the right. | `budget.html`, `spending.html` |
| Row | Name, a visual or a few words, a figure on the right. The selected row sits on a pale blue ground with round corners. | everywhere |
| Track | A bar to scale: on Budget 150 px is 4 500.00, the full width is what the category had, the dark part what was spent. A goal has an outlined track of its own: the outline is the whole amount, the fill the share saved. | `budget.html` |
| Strip | The month as one bar under the header: the groups that hold at least a twentieth of the month get a part, biggest first, six at most; the rest share one grey part; Ready to assign is the hatched part at the end. | `home.html`, `budget.html` |
| Band | **Where things open.** Selecting a row opens a band about 164 px high across the bottom of the page, under a dark line, with three columns: what it is, what you can do, what is behind it. The list above stays in place and scrolls. Esc or the cross closes it. | `budget-open.html`, `goals-open.html`, `spending-open.html`, `history-open.html` |
| Form in the band | Forms open in the band too: Assign, Move money, Change the goal, New goal, a transaction, Reconcile. The field being typed in has a blue outline; the button that commits is dark. | `budget-assign.html`, `budget-move.html`, `spending-add.html`, `account-reconcile.html` |
| Notice | After a change, a dark pill at the bottom centre of the page says what was done, in the words of the server's result, with Undo. It goes after a few seconds. | `spending.html` |
| Dialog | Only for search. | `search.html` |

## Screens

Settled first:

| Screen | Mocks | What it does |
|---|---|---|
| Home | `home` | The date, Ready to assign and the count of things to do; the strip; then the list of things to do on the left (needs a category, overspent, targets to fund, reconcile) and the selected one on the right with everything needed to settle it there. Pinned categories under the list, the latest changes with Undo under the detail. Nothing else. |
| Budget | `budget`, `budget-open`, `budget-assign`, `budget-move`, `budget-folded`, `budget-overspent`, `budget-figures` | Two columns of groups, each category a row with its track and what is available. Filters: All, Overspent, Underfunded, Money available (groups stay as headings). Fund targets and Cover overspending act on the whole month. A group folds on a click of its name and then shows one bar for the group. A category opens in the band: Assign, Move money, Cover from the categories that can afford it, this month's transactions, Pin to Home. The Bars and Figures switch turns the tracks into three columns (assigned, activity, available) where Assigned is typed in place. Arrows beside the title change month. |

Drawn after them, in the same spirit:

| Screen | Mocks | What it does |
|---|---|---|
| Goals | `goals`, `goals-open`, `goals-change`, `goals-new` | A calendar of the next thirteen months. Each goal is a line that ends in a dot at the month it is due and is filled by the share saved; a goal further away fades out with its month written. Columns for the monthly amount and what is saved. Loans sit below under "Paying off" and "Owed to you". A goal opens in the band: Fund this month, Change the goal (the new monthly amount shows before saving), Pause, what went in month by month. |
| A loan | `loan`, `loan-pay`, `loan-flexible`, `loan-lent` | A loan is an account, so it is opened from the sidebar. With interest: the balance drawn month by month from the day it was borrowed to the last payment, the plan as a dotted line, and a blue line for "what if I paid more", which can become the payment. Then the plan in figures and the payments. Record a payment is a transfer from a budget account taken from the loan's category. A loan without interest and money lent to someone show a strip of paid and owed instead of the curve. |
| Spending | `spending`, `spending-open`, `spending-add`, `spending-uncat` | Every transaction, newest first: the day (written once per day), title, category with its group's colour, account, amount. A split opens in place on a line for each category, with its note and amount. Search and filters in the bar. A transaction opens in the band as the same form that adds one: Spending, Income or Transfer, an amount that takes a sum (`120+35.50`), title with those used before and their usual category, category, date, account; Split over categories; Delete. |
| An account | `account`, `account-reconcile`, `account-differs` | The same list for one account, with a running balance in place of the account column, and Reconcile in the bar. Reconcile happens in the band: type the real balance; if it matches, that is noted; if it differs, the band says by how much and offers an adjustment, which goes to Ready to assign or comes out of it. |
| Reports | `reports`, `reports-group`, `reports-cat`, `reports-income` | One explorer. On the left the list for the level you are at (groups, then a group's categories, then a category's transactions), each row with a six-month sparkline, its average and the chosen month. On the right, always in the same place, the figure for the chosen month and the six months as columns with the average as a dotted line. The top level stacks the columns by the strip's rule. A click on a row goes down a level, the crumbs go back up, a click on a column chooses the month. A second tab sets income against spending. |
| History | `history`, `history-open` | Every change, newest first, in the sentence of its result, with the time and Undo. An undone change stays, greyed, with Redo. A change the app made itself (interest on the 1st) has no Undo. A change opens in the band with what it changed, before and after. Filters by kind. |
| Settings | `settings`, `settings-cats`, `settings-apps` | Sections along the bar. General: formats, where the budget lives (this computer or another server, other devices), export, checking the books, backups. Groups and categories: two columns as on Budget, drag to reorder, the group's colour, each category's target. Accounts is a list of the same kind (not drawn: rename, close, reopen, and one line for net worth). Connected apps: what is connected, Revoke, and the limits of scripts, which are shown and cannot be changed from the app. The assistant has none, and a line says so; when the owner set some, they are shown above those of scripts. |
| Search | `search` | Ctrl K. Categories and accounts as you type, with their figure. Enter opens, Ctrl Enter shows its transactions. |
| First run | `first-run` | Currency, number format, date format, the first account and what is in it. |

Not drawn, to build from the parts above: an empty state for each list (one plain sentence and the
action that fills it, no illustration), the list of accounts in Settings, the split
form (the category field becomes a short list of category and amount lines whose sum must match), and
"Add account" from the sidebar (a form in the band: name, kind, balance today; a loan asks for its
terms).

## Keyboard

A first map, to adjust in use:

| Key | Does |
|---|---|
| Ctrl K | Search |
| N | Add transaction, from any screen |
| Ctrl Z, Ctrl Shift Z | Undo, Redo |
| G then H, B, S, G, R, Y | Home, Budget, Spending, Goals, Reports, History |
| Up, Down, Enter, Esc | Move in a list, open in the band, close the band |
| A, M | Assign and Move money, with a category selected |
| Left, Right | Previous and next month on Budget |
| Tab, Enter | Through a form, and commit it |

## Words

One word per thing, in the interface, the API, MCP and the CLI. The table is in
[`../plan.md`](../plan.md#words): Ready to assign, Available, Assign, Move money (Cover when it fixes overspending),
Fund targets, Add transaction, Transfer, Target, Goal, Record a payment, Change, Undo and Redo,
Connected app. The notice after a change is the result's `did` text. Errors read the same
everywhere: one code, one message, what to do next.

## Decisions made while building

Where the mocks leave a question open, or a mock cannot be right, the answer is an issue labelled
`area: design`. The ones that change what a screen shows are listed here.

| Issue | Decision |
|---|---|
| [#57](https://github.com/timscave/kanz/issues/57) | Savings holds 35 043.00 in the sample, so that the budget adds up, and December has more transactions than the mocks list. |
| [#58](https://github.com/timscave/kanz/issues/58) | Which categories Cover suggests, moving more than a category has, the average month, what waits to be reconciled, and what a new budget starts with. |
| [#66](https://github.com/timscave/kanz/issues/66) | What each screen does where the mocks say nothing. |
| [#92](https://github.com/timscave/kanz/issues/92) | No cleared marks, no filter and no totals for them, and nothing locked by a reconcile. The mocks of Spending and of an account still draw them. |
| [#93](https://github.com/timscave/kanz/issues/93) | A split shows its parts under it in the list, by a click on its words or with Right and Left. |
| [#95](https://github.com/timscave/kanz/issues/95) | A transaction has one title in place of a payee and a memo. There is no list of payees in Settings or in Search. The mocks still draw them. |
