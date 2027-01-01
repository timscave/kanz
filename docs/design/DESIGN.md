# The design

The look, the shared parts, the screens, the keyboard and the words.

**This file, the tokens and the pictures are the specification.** The pictures are of the app as it is. Where
one of them differs from this file, this file is right.

| Here | What |
|---|---|
| [`tokens.css`](tokens.css), [`tokens.json`](tokens.json) | the colours, the type, the sizes, the radii, the motion and the rules for bars |
| [`logo.svg`](logo.svg) | the mark |
| [`icons/`](icons) | 30 icons, one SVG each |
| [`sample.json`](sample.json) | the invented budget that every picture shows |
| [`dark.css`](dark.css) | dark values of the tokens, which the app does not use yet |
| [`screens/`](screens) | [the pictures](#the-pictures) |

Desktop only: made for 1280x800 and wider, and it fits in [a narrower window](#a-narrower-window) down
to 640 px. Light only: a dark side is [#139](https://github.com/timscave/kanz/issues/139).

## The pictures

[`screens/`](screens) has each screen at 1280x800, in the states that the tables of [the screens](#screens) and of
[syncing](#syncing) name. They are taken from the page in its mock mode, which runs the real rules on the
sample. `-full` is the whole page of a long one. `-640`, `-800` and `-960` are windows of that width.
`sync-states` and `sync-refusals` are the same part of the page in every state, under each other. A change that
is seen on a screen brings its new picture with it.

[`sample.json`](sample.json) is the budget they show: 18 groups, 50 categories, 13 goals, 3 loans, December
2026, today is Tuesday 15 December. Use it for demos and for every picture. Nothing of a real budget is in one.

## The look

- **Layout.** A 240 px sidebar on a neutral ground (`--side`), with a line at its right (`--sideline`), beside
  a white page. Below 1080 px it is [a strip](#a-narrower-window). The sidebar holds the mark and the name,
  the search field, six screens with icons, the accounts with their balances, and Settings at the bottom.
  The page has 20 px above, 28 px on the left and 36 px on the right.
- **Two faces.** Names, labels and sentences are in Barlow (`--text`), weights 400 to 600. Figures, titles
  and headings are in Barlow Semi Condensed (`--cond`), weights 400 to 700. An amount inside a sentence
  goes with the sentence, and so do dates, times and counts. Figures are always tabular. Both faces come
  with the page.
- **Headings.** The heading of a list or a group is in sentence case, bold from 15 px, with no wider spacing
  between its letters. Nothing is in capitals.
- **Colour.** Ink, slate, one blue, one red, one brown, and a hue per group. Blue means money that is ready to
  assign, the field being typed in and the focus, and nothing else. Only the mark has a blue dot of its own.
  Red means overspent, and the button that deletes. Brown (`--needs`) means "more needed" and "needs a category".
- **Buttons.** Nothing that can be pressed is bare words: it has a fill, an outline or an underline, or it is a
  line of a list, of the sidebar or of a bar of filters. Every button is 32 px high.

  | Look | How it is drawn | For |
  |---|---|---|
  | main | filled with ink, one to a surface | what commits a form, Add transaction |
  | plain | the fill `--fill`, no outline | every other action, Cancel among them |
  | minor | the outline `--edge` and an icon | what leads elsewhere or matters less: Open in Budget, Pin to Home, Split |
  | danger | red words, the outline `--rededge` and an icon | deleting. It is under the others, with a line between |

  One that cannot be used has the fill and pale words, whatever its look, and no outline: a field has one.
  Where the reason is known it stands beside the button in a few words, such as "All covered". A reason of
  the server is its `message`, without what to do `next`. A figure in a button is after its
  words in lighter type, with no comma: "Fund targets 1 041.00".
- **Fields.** What is typed or chosen is ink. What stands in an empty field is paler (`--empty`) and has a
  contrast of 4.5 to 1 at least, as every text that is read. The amount of a transaction has its label in
  view, and a zero in the format of Settings until something is typed. It is higher than the other fields, as
  its figure is large. A refused field has a brown outline with the reason under it. One that is switched off
  is slate on `--side`.
- **Trouble has a ground.** On Budget, Home and Goals an overspent figure is a chip on `--redfill`, and "more
  needed" one on `--needsfill`.
- **Under the pointer.** A row that opens gets the ground `--hover`, as wide as a selected one and paler, and
  nothing in it moves. The selected row keeps its own.
- **What is current.** The current screen or account in the sidebar is bold, on `--current`. Its icon keeps its
  shape and its colours. What is written on `--current` is ink. The current filter of a bar is white on ink. The
  selected row of a list is bold, on `--side`, where red and brown can still be read.
- **Sizes.** Eight sizes of type, three radii and one height for a control:

  | Token | px | For |
  |---|---|---|
  | `--size-caption` | 13 | a label over a field, the heading of a column |
  | `--size-small` | 14 | second words of a row, a hint |
  | `--size-text` | 15 | sentences, names, buttons, fields |
  | `--size-row` | 16 | figures of a row, the heading of a list, the screens in the sidebar |
  | `--size-lead` | 19 | the first figure of a screen, the search field |
  | `--size-panel` | 22 | the title of a drawer, a modal or a popover |
  | `--size-figure` | 26 | a large figure, the amount of a transaction |
  | `--size-title` | 32 | the title of a screen |
  | `--radius-bar` | 2 | bars, squares |
  | `--radius-control` | 6 | controls, rows, chips |
  | `--radius-panel` | 10 | panels |
  | `--control` | 32 | the height of a button, a field, one of a few in view, and a line of a list to choose from |

  A dot is round: half its width. Under 15 px nothing is heavier than 500, a heading and a chosen month
  included: in a bolder letter of that size the dot of an i closes onto its stem, and "Activity" reads as
  "Actlvity". There the colour, ink beside slate, says what is bold elsewhere.

- **Motion.** Hover and press change over 120 ms (`--motion-press`), a panel opens over 160 ms (`--motion-open`).
  Both are 0 when the system asks for less motion.
- **Group colours.** Twelve hues; with more than twelve groups, hues repeat. A group keeps its colour
  on every screen: the square before its name, its bars, its part of the strip, its goals' lines,
  its columns in Reports.
- **Lines over boxes.** Rows are 31 px high with a 1 px line between them. A section starts with a
  small bold heading and ends where the next begins. There are no cards, no shadows on the page but under
  what lies over it, no coloured stripes, no badges except the count beside Home.
- **Numbers.** `1 234.56`: a narrow no-break space (U+202F) for thousands, two decimals, a real minus
  sign (U+2212). No currency symbol beside every amount. The format comes from Settings and from one
  formatter in `kanz-core`, used by the server's results and the page alike.
- **The mark.** `logo.svg`: a tilted bar with a blue dot above and an ink dot below.
- **Icons.** `icons/`: round strokes and one dot, all in the colour of the words beside them. No icons
  beside the accounts.

## A narrower window

A window beside another one is often about 930 px wide. From 640 px nothing is cut off, nothing scrolls
sideways and everything is still there, also while the window is made smaller. The
pictures of `home`, `home-sidebar`, `budget-open`, `spending-open`, `settings` and `conflicts-open` show it at
640, 800 and 960 px.

**The sidebar gives up its room first.** Below a window of 1080 px it is a strip of 56 px: the search, the
six screens, the conflicts, the status and Settings as icons, each with its word beside it while the
pointer or the focus is on it. The count of Home and of the conflicts stays on the icon. The accounts are
behind one more icon, which opens the whole sidebar over the page, with a line and no shadow. It closes
with Esc, with a press outside of it, when the focus leaves, and once something is chosen.

- Why not smaller screens first: the page has the money. With the strip it has 874 px in a window of
  930, as much as it had in one of 1114 before.
- Why at 1080: the page beside the whole sidebar then has 840 px or more, and never becomes narrower and
  then wider again while a window is made smaller.
- Why icons and not a menu behind one button: a screen stays one click away, and the count in view.

**A drawer is beside the page from a window of 1260 px**: 240 for the sidebar, 640 for the page, 380 for the
drawer. Below that it lies over the page, and it stays so beside the strip, where the last four pixels would
have room for it: a page that becomes wider again while the window is made smaller helps nobody.

**What is in the page follows the width of the page**, not of the window: beside a strip there is more room
than beside the sidebar. There are three widths, and a new screen uses these. They are container
queries on `main`, and a test holds that there are no others.

| The page is at most | Its name | What changes |
|---|---|---|
| 1000 px | close | Shorter bars, by one share for all. Less room between columns. The figures of Budget in one column. The sides of a conflict under each other on Home |
| 840 px | narrow | One column of groups on Budget and in Settings, with the bars as long as before. The payments of a loan under its plan |
| 700 px | small | Add transaction is a plus. What a setting is now goes under its name. The figure and the chart of a report over its list. Smaller columns in the lists of transactions |

- An amount is never shortened and never under something else. A title, a category or a sentence may end
  in three dots, and is read whole once it is open.
- **Home keeps its two columns.** Under the list, the thing that was chosen would open below the edge of the
  window, and a click would seem to do nothing. The bars of the pinned categories are left out below 700 px,
  as they would be too short to compare.
- In a list of conflicts the count of later changes goes first, then the time. Both are in the open one.
- The app opens with 640x480 at least. The window manager is told of no minimum: one that tiles goes
  below it all the same, and the page then kept the minimum and had its right side outside of the window.

## The parts every screen shares

| Part | What it is | Where to see it |
|---|---|---|
| Header | The title at 32 px (the month with arrows on Budget, the date on Home, the account's name on an account), then Undo, Redo and the main button **Add transaction** on the right. Under it one line of figures. | every picture |
| Bar | A line under the header: filters as words with a count on the left (the current one white on ink), fields and buttons on the right. | `budget`, `spending` |
| Row | Name, a visual or a few words, a figure on the right. The selected row is bold, on the ground of the sidebar with round corners. | everywhere |
| Track | A bar to scale: on Budget 150 px is 4 500.00, the full width is what the category had, the dark part what was spent. A goal has an outlined track of its own: the outline is the whole amount, the fill the share saved. | `budget` |
| Strip | The month as one bar under the header: the groups that hold at least a twentieth of the month get a part, biggest first, six at most; the rest share one grey part; Ready to assign is the hatched part at the end. | `home`, `budget` |
| Drawer | On the right, 380 px wide, as high as the page, for one thing of a list: what it is, what can be done, what is behind it. The page beside it gets narrower and [its three widths](#a-narrower-window) do the rest. When the page would have less than 640 px, the drawer lies over it, with a line and a shadow. The list stays in use: the arrows walk it and the drawer follows. A change to the thing that is open happens inside it, with Cancel and the button that commits in its foot in place of the cross. Esc or the cross closes it. | `budget-open`, `goals-open`, and the gallery: `drawer`, `drawer-form`, `drawer-long` |
| Modal | In the middle, over a page that cannot be used meanwhile: a form for something new, or one that has to be finished or left. A title, the fields, and a foot with Cancel and the button that commits. It is 380 px wide for one field or a question, 520 for a form and 660 for fields beside each other. Its top stays where it is while it grows. Esc closes it, and a click beside it does not. | `goals-new`, `settings-connect`, and the gallery: `modal-…` |
| Popover | On the row or the button it belongs to, for one amount: what it is for, a field and its buttons. It is 320 px wide, under its row, or above it when only there is room. Enter commits. Esc and a press outside of it close it. | `budget-assign`, `budget-move`, and the gallery: `popover…` |
| Notice | After a change, a dark pill at the bottom centre of the page says what was done, in the words of the server's result, with Undo. It goes after a few seconds. | `conflicts-empty` |
| Dialog | Search, and what a modal is built on. | `search` |

### What opens where

| What | Opens in |
|---|---|
| A category on Budget, a goal, a transaction, the chosen transactions, a change in History, a conflict | a drawer |
| A new transaction, a new goal, Add account, Reconcile, the terms and the target of a loan, Connect an app, Connect to a main server, Disconnect, the edits of groups, categories and accounts in Settings | a modal |
| Assign, Move money, Cover | a popover on the row |

A change to the thing that is open, such as Change the goal or an edit of the open transaction, happens inside
its drawer. In every form the field being typed in has a blue outline, and the button that commits is the
main one.

## Screens

| Screen | Pictures | What it does |
|---|---|---|
| Home | `home` | The date, Ready to assign and the count of things to do; the strip; then the list of things to do on the left (needs a category, overspent, targets to fund, reconcile) and the selected one on the right with everything needed to settle it there. Pinned categories under the list, the latest changes with Undo under the detail. Nothing else. |
| Budget | `budget`, `budget-open`, `budget-assign`, `budget-move`, `budget-folded`, `budget-overspent`, `budget-figures` | Two columns of groups, each category a row with its track and what is available. Filters: All, Overspent, Underfunded, Money available (groups stay as headings). Fund targets and Cover overspending act on the whole month. A group folds on a click of its name and then shows one bar for the group. A category opens in a drawer: Assign, Move money, Cover from the categories that can afford it, this month's transactions, Pin to Home. Assign, Move money and Cover each open in a popover on its row. The Bars and Figures switch turns the tracks into three columns (assigned, activity, available) where Assigned is typed in place. Arrows beside the title change month. |
| Goals | `goals`, `goals-open`, `goals-change`, `goals-new` | A calendar of the next thirteen months. Each goal is a line that ends in a dot at the month it is due and is filled by the share saved; a goal further away fades out with its month written. Columns for the monthly amount and what is saved. Loans sit below under "Paying off" and "Owed to you". A goal opens in a drawer with its amount, what is left to save, the month it is due and the monthly amount as facts. How it gets there is a sentence only when it is behind or paused. Then Cover when it is overspent, Fund this month, Change the goal (the new monthly amount shows before saving), Pause, what went in month by month. New goal opens in a modal. |
| A loan | `loan`, `loan-pay`, `loan-flexible`, `loan-lent` | A loan is an account, so it is opened from the sidebar. With interest: the balance drawn month by month from the day it was borrowed to the last payment, the plan as a dotted line, and an ink line for "what if I paid more", which can become the payment. Then the plan in figures and the payments. Its terms and its target open in a modal. Record a payment is a transfer from a budget account taken from the loan's category. A loan without interest and money lent to someone show a strip of paid and owed instead of the curve. |
| Spending | `spending`, `spending-open`, `spending-add`, `spending-uncat` | Every transaction, newest first: the day (written once per day), title, category with its group's colour, account, amount. A split opens in place on a line for each category, with its note and amount. Search and filters in the bar. A transaction opens in a drawer, and a new one in a modal, with the same form: Spending, Income or Transfer, an amount that takes a sum (`120+35.50`), title with those used before and their usual category, category, date, account; Split over categories; Delete. |
| An account | `account`, `account-reconcile`, `account-differs` | The same list for one account, with a running balance in place of the account column, and Reconcile in the bar. Reconcile happens in a modal: its balance is there, and the real one is typed; if it matches, that is noted; if it differs, the modal says by how much and offers an adjustment, which goes to Ready to assign or comes out of it. |
| Reports | `reports`, `reports-group`, `reports-cat`, `reports-income` | One explorer. On the left the list for the level you are at (groups, then a group's categories, then a category's transactions), each row with a six-month sparkline, its average and the chosen month. On the right, always in the same place, the figure for the chosen month and the six months as columns with the average as a dotted line. The top level stacks the columns by the strip's rule. A click on a row goes down a level, the crumbs go back up, a click on a column chooses the month. A second tab sets income against spending. |
| History | `history`, `history-open` | Every change, newest first, in the sentence of its result, with the time and Undo. An undone change stays, greyed, with Redo. A change the app made itself (interest on the 1st) has no Undo. A change opens in a drawer with what it changed, before and after, and Undo or Redo in its foot. The choices of one that later changes need are under those changes, each with what it would do. Filters by kind. |
| Settings | `settings`, `settings-cats`, `settings-apps` | Sections along the bar. General: formats, where the budget lives (this computer or another server, other devices), export, checking the books, backups. Groups and categories: two columns as on Budget, drag to reorder, the group's colour, each category's target. Accounts is a list of the same kind, with one line for net worth: rename, "Close the account" and "Reopen the account", so that nobody takes it for the button that closes the modal. Connected apps: what is connected, Revoke, and the limits of scripts, which are shown and cannot be changed from the app. The assistant has none, and a line says so and where limits are set; when the owner set some, they are shown above those of scripts. |
| Search | `search` | Ctrl K. Categories and accounts as you type, with their figure. Enter opens, Ctrl Enter shows its transactions. |
| First run | `first-run` | Currency, number format, date format, the first account and what is in it. |

Without a picture: an empty state for each list (one plain sentence and the action that fills it, no
illustration), the list of accounts in Settings, the split form (the category field becomes a short list of
category and amount lines whose sum must match), and "Add account" from the sidebar (a form in a modal: name,
kind, balance today; a loan asks for its terms).

## Syncing

Two computers with one budget: [`../architecture/sync.md`](../architecture/sync.md) says how it works,
and [the words of syncing](../plan.md#the-words-of-syncing) has every sentence. These screens are made
of the parts above and add none.

| Picture | What it shows |
|---|---|
| `sync-states` | The end of the sidebar and the lines in Settings, for each state and each reason |
| `settings-alone`, `settings-copy`, `settings-offline`, `settings-attention` | Settings on a computer without a main server, and on a copy: up to date, offline with a queue, and when something is asked |
| `settings-connect`, `settings-connecting`, `settings-connect-refused`, `settings-connect-replace`, `settings-connect-replace-queue` | Connecting: the form, the wait, a refusal, and another budget on this computer, without and with a queue |
| `sync-refusals` | What the form says for each refusal |
| `settings-disconnect` | Disconnecting while changes are queued |
| `first-run-connect`, `sync-no-budget` | A new computer that gets its budget from a main server, and a copy whose budget is not there |
| `history-queued` | Queued changes in History, one of them open |
| `home-conflict` | A conflict among the things to do |
| `conflicts` | The list, with every kind |
| `conflicts-open`, `conflicts-several`, `conflicts-only-here`, `conflicts-needs-both` | One conflict: with a later change, with several changes on the other side, with none, and with a later change that needs another conflict too |
| `conflicts-only-here-both` | One that only this computer has, where the other side changed the same thing |
| `conflicts-later` | A later change with a reason of its own |
| `conflicts-refused`, `conflicts-deleted`, `conflicts-unreadable` | Without Keep mine: a name that is taken, changed here and deleted there, and one that can never be kept |
| `conflicts-settled-elsewhere` | The open conflict was settled by an assistant, on the command line or by the log |
| `conflicts-theirs`, `conflicts-empty` | After Keep theirs, and after Keep mine on the last one |

### The status

- It is one line above Settings in the sidebar, on a copy, and it opens Settings at "Where the budget
  lives". A main server has none, unless it was replaced.
- The mark is a dot: pale when up to date, dark while syncing, a ring when offline, brown when
  something is asked. The words always say the same, so nothing depends on the colour.
- Offline is normal: no colour, no notice, no question. Only "Needs attention" is brown. A budget file
  here that is damaged is told in the same line with more words, since nobody has to do anything.
- Above it is "2 conflicts" while there are some, on a main server too. It opens the list. Home counts
  them among the things to do.
- The three lines stay at the bottom of the sidebar, and the accounts scroll behind them. So going
  offline moves nothing: one line changes its words.
- A state is shown once it has lasted a second, so a short one does not flicker. Before the first one
  is known the place is empty.
- A screen reader is told of offline, of a budget file that is lost meanwhile, of needs attention, of a
  conflict, and of up to date after one of these. It is not told of syncing.
- The notice after a change is the same when the change is queued. Only one that has no number yet says
  "Queued until the main server answers", without Undo. History has the mark "Queued"
  after its sentence, where "Undone" is, and Undo works. Its drawer says "The main server has not
  confirmed it yet", which is true in every state, also when the change arrived and the answer was
  lost.

### A conflict

- What to do is a line of its own under the title. Keep mine makes the change **on top of** the budget
  as it is, and takes nothing of theirs back: an amount changed here and a title changed there both
  stand. So no sentence says that one of the two is kept and the other is gone.
- **Mine** is the change that waits, and it is not in the budget. Its caption says "made on this
  computer, not in the budget", and only "not in the budget" when `mine.here` is false. **Theirs** is
  what the budget has now. It can have been made on this computer too, so its caption says only "in
  the budget now".
- Each side has what was done, when, and what it leaves. In the drawer they are under each other, with the
  later changes after them, and both buttons are on one line in its foot, always in view. On Home each
  side has its button under it. The two look the same, since neither side is the better one.
- Where the other side did nothing, "The budget as it is, without this change." is in its place.
- "Later changes that need it" names each one, with its `then` under it: what becomes of it after
  each choice.
- Keep mine asks the main server and can take 10 seconds. The button says "Keeping mine" meanwhile, and no
  button takes a second press. After a moment the line under the title says "Waiting for the main server.
  This can take a few seconds."
- When `choices` has no `mine`, `cannot_keep` is in the place of the button, and the title and the
  line under it say why and what to do. The page never leaves a button out without that sentence.
- After a choice the conflict that takes its place in the list opens, as on Home. When it was the
  last, the drawer closes and the list says that it is empty.
- After Keep mine the usual notice has Undo, unless `changes` is empty. After Keep theirs it has
  "Keep mine after all" in the place of Undo. That notice stays until it is closed or something else
  is done, because no list has a change that was dropped. It has no such button for one that cannot
  be kept.
- **While that notice is there, Ctrl Z and Undo at the top do "Keep mine after all".** They do
  nothing while a notice of settling has no button. So Ctrl Z never undoes an older change by
  surprise, and never takes the notice away.
- A double click settles one conflict. A button takes no click in the first half second after it came,
  and does not look different meanwhile: the second click was meant for the conflict before. It does not
  take the focus either. The buttons of every notice are the same, since a notice can come down there.
- When the answer is lost and the conflict has left the list, the notice says "Kanz did not answer.
  Theirs may have been kept." or "Your change may have been kept, and History has it then." It does
  not say that somebody else settled it. "Keep mine after all" stays in the notice when its own answer is
  lost.
- While the conflicts cannot be read, Home says why in the place of the open one, and has no button there.
- Keep mine can be refused after all. The conflict then stays, with the refusal as its title, and
  the notice says the same.
- **A conflict can leave by itself:** an assistant, the command line or the log settled it. The drawer
  stays, says "This conflict was settled elsewhere." and has Next conflict and Close, or Close alone
  when it was the last. The next one never takes its place by itself. On Home the pane does the same.
- **What the open one shows can change:** `theirs`, `choices` or a figure. The drawer then says "This
  conflict has changed. Look at it again." under its title, and over it on Home. The focus goes as below.

### By keyboard

| Where | The order |
|---|---|
| To the list | G then C, or Tab to "2 conflicts" in the sidebar and Enter |
| In the list | Up and Down move, Enter opens the drawer and takes the focus there. The name of the drawer is the title and what to do |
| In the drawer | Tab: Keep mine, Keep theirs, Close. Enter or Space presses. Esc closes it and goes back to the line |
| After a choice | The drawer of the next conflict has the focus, and none of its buttons, so a second Enter settles nothing. After the last one the focus is on the title of the page |
| It was settled elsewhere, or has changed | The drawer has the focus, and the sentence is read out. The focus never stays on a button, so Enter settles nothing that was not read |
| The notice | Tab from the end of the page reaches Undo or "Keep mine after all". Ctrl Z does the same |
| On Home | Up and Down in the list, Enter, then Tab: Keep mine, Keep theirs. After a choice the focus is on the next thing to do. Home has the first ten conflicts, and "All of them" |
| Connect | The field has the focus. Tab: Choose the file, Connect, Cancel. Enter in the field connects. After a refusal the focus is in the field again, and the line under it is read out |
| Replace the budget here | The modal has the focus, and no button. Tab: Keep this one, Replace the budget here |
| Disconnect | The same: Tab: Disconnect, Cancel |

A screen reader hears each side before its button: the button is described by the sentence, the time
and what it leaves.

### What each button asks

Nothing here is only on the screen: an assistant and a script have the same operation.

| Button | Operation | Command |
|---|---|---|
| The status, and the lines in Settings | `get_sync` | `kanz sync status` |
| Sync now | `sync_now` | `kanz sync now` |
| Connect, Connect again | `connect_main` with `file` | `kanz connect <file>` |
| Replace the budget here | `connect_main` with `replace` | `kanz connect <file> --replace` |
| Disconnect | `disconnect_main` | `kanz disconnect` |
| Disconnect all the same | `disconnect_main` with `even_if_queued` | `kanz disconnect --even-if-queued` |
| The list of conflicts | `list_conflicts` | `kanz conflicts list` |
| Keep mine, Keep mine after all | `settle_conflict` with `mine` | `kanz conflicts settle <number> --keep mine` |
| Keep theirs | `settle_conflict` with `theirs` | `kanz conflicts settle <number> --keep theirs` |
| Queued in History | `list_changes` | `kanz list-changes` |
| Undo of a queued change | `undo` | `kanz undo` |

Keep this one and Cancel ask nothing. Choose the file only fills the field with a path. The path can
be typed too, so connecting never depends on the window of the desktop app.

### Settings

- "Connect" opens the form in a modal. The file is the only field: no address and no token is typed
  or shown.
- The field takes a whole path, as the server needs it: `/media/usb/laptop.kanz`. In a browser, which
  cannot tell a path, Choose the file is not there and the line under the field says to type it.
- "Connect again" is there when a new file is what helps: `other_budget`, `replaced` and `revoked`.
  With the other reasons it is Sync now, which tries again.
- Backups on a copy are "Made on the main server". There is no Open the folder, since they are in the
  folder of that one.
- Disconnect always opens a modal, which says what it means. The brown line and "all the same" are
  there only while changes are queued. One that does not fit comes up under Conflicts.
- While it connects, the modal can be closed and it goes on. The notice after it says "Connected. This
  computer has a copy of the budget now."
- The question before a budget is replaced has one title, "A budget is here already". It comes for
  another budget and for the same one with changes that only this computer has, and the message says
  which. What only this computer has is not in the copy, and the modal says so.
- Keep this one is where Connect was, and Replace the budget here is at the other end of the line. For
  0.7 seconds neither takes a click. So a double click on Connect answers nothing.
- The question goes with its modal, also with Back. The next Connect asks the server again.
- On a copy the main server keeps the room for its lines while offline in every state, so going
  offline moves nothing here either.
- Before a budget is replaced, the modal has the message of `needs_choice`: how much is in it, when it
  was last changed, and where it is kept. When changes are queued or conflicts are not settled, the
  brown lines say that they are never sent and leave the list, and how to have the changes in the
  budget first. Kanz keeps a copy of `queue.db` beside the budget, and never uses it again.
- The first run has "My budget is on another computer" beside its button. It opens
  the form of `first-run-connect`, so nobody has to start a budget to get theirs. What was filled in stays when a
  person comes back with "Start a new budget instead". That one is not there while it connects.
- `sync-no-budget` takes the place of every screen while the server answers `no_budget`. Until
  [#140](https://github.com/timscave/kanz/issues/140) it is a title, "There is no budget to show", with the
  message and `next` of the answer under it. It is like that on a main server too, when somebody put
  another file in the place of its budget. The page goes on asking, and shows the budget once it is there.
  On a copy, while the
  file is downloaded its title is "Getting your budget" and its sentence "The main server has it, and
  it is on its way. This can take a minute.", without buttons. For a reason of needs attention it has
  that reason and what to do, and never that changes are kept here: none can be made without a budget.

## Keyboard

A first map, to adjust in use:

| Key | Does |
|---|---|
| Ctrl K | Search |
| N | Add transaction, from any screen |
| Ctrl Z, Ctrl Shift Z | Undo, Redo |
| G then H, B, S, G, R, Y, C | Home, Budget, Spending, Goals, Reports, History, Conflicts |
| Up, Down, Enter, Esc | Move in a list, open what is chosen, close what is open |
| A, M | Assign and Move money, with a category selected |
| Left, Right | Previous and next month on Budget |
| Tab, Enter | Through a form, and commit it |

## Words

One word per thing, in the interface, the API, MCP and the CLI. The table is in
[`../plan.md`](../plan.md#words): Ready to assign, Available, Assign, Move money (Cover when it fixes overspending),
Fund targets, Add transaction, Transfer, Target, Goal, Record a payment, Change, Undo and Redo,
Connected app. The notice after a change is the result's `did` text. Errors read the same
everywhere: one code, one message, what to do next.

### When a sentence is on the screen

**A sentence is on the screen when something is wrong, is blocked, or cannot be taken back.** What a thing is,
or what a button does, is not said at rest: the title, the label and the button say it.

- A form says nothing under its fields until something is typed. Then it says what the change leaves, or why it
  is refused.
- A figure or a date is a fact with its label: "Due Nov 2027", "A month 600.00".
- How a goal or a loan goes is told only when it is not on track.
- A button that cannot be used has its reason beside it.
- What becomes of something is said when it is asked for: what closing an account does, what undoing a change
  that later ones need does.
- An empty list keeps its one sentence and its action.
- The sentences of [syncing](../plan.md#the-words-of-syncing) stay as they are: nearly all of them are about
  something that waits, is wrong, or replaces a budget.

Where a sentence goes, its room goes too. Room is kept only where something would jump under the pointer: in a
popover, whose buttons are right under the line, on the first screen, in the form that connects to a main
server, in the form of a loan payment, and in the lines of the main server in Settings.

## Decisions made while building

Where the design leaves a question open, the answer is an issue labelled `area: design`. The ones that
change what a screen shows are listed here.

| Issue | Decision |
|---|---|
| [#57](https://github.com/timscave/kanz/issues/57) | Savings holds 35 043.00 in the sample, so that the budget adds up, and December has more transactions than `sample.json` lists. |
| [#58](https://github.com/timscave/kanz/issues/58) | Which categories Cover suggests, moving more than a category has, the average month, what waits to be reconciled, and what a new budget starts with. |
| [#66](https://github.com/timscave/kanz/issues/66) | What each screen does where the first design said nothing. |
| [#92](https://github.com/timscave/kanz/issues/92) | No cleared marks, no filter and no totals for them, and nothing locked by a reconcile. |
| [#93](https://github.com/timscave/kanz/issues/93) | A split shows its parts under it in the list, by a click on its words or with Right and Left. |
| [#303](https://github.com/timscave/kanz/issues/303) | The quieter look, and what opens in a drawer, a modal and a popover. |
| [#95](https://github.com/timscave/kanz/issues/95) | A transaction has one title in place of a payee and a memo. There is no list of payees in Settings or in Search. |
| [#313](https://github.com/timscave/kanz/issues/313) | When a sentence is on the screen. The pictures are of the app, and the drawings from before it are gone. |
