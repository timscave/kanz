# The plan

## What Kanz is

A personal budgeting app for one person. Every amount gets a job, what a category does not spend
stays in it, and goals and loans are part of the budget. The first release is a desktop app for
Linux.

One user, no members, no sharing. Agents use the budget through MCP and are invisible in the
interface: a change is a change, whoever made it, and it can be undone.

## Decisions

| ID | Decision |
|---|---|
| D1 | **One server, many clients.** `kanz serve` owns the budget. The desktop app, `kanz mcp` and the command line are clients of the same versioned HTTP API (`/v1`). The page never touches the disk or Electron for data, so it can run against a server on another machine later, and a phone app can use the same contract. |
| D2 | **Rust for the server, React and TypeScript for the page, Electron for the window.** Packages: AppImage and .deb. |
| D3 | **One registry of operations.** Each operation is declared once, in `kanz-commands`, with its name, route, input, result and description. The routes, the OpenAPI document, the MCP tools and the commands are made from it. Schemas come from the Rust types through `schemars`, for every door. |
| D4 | **No login on the machine that holds the budget.** The server makes a token at each launch and writes it to `server.json`, readable by the owner only. Electron adds it to each request, so the page's code never sees it. |
| D5 | **SQLite, one file, one writer.** WAL, `synchronous = NORMAL`. A lock file keeps one server per data directory. |
| D6 | **Money is an `i64` of milliunits** (a thousandth of a unit). Dates are plain calendar dates. An amount on the wire is `{"milli": 120000, "text": "120.00"}` in results and may be typed as a number or a text in inputs. |
| D7 | **Ready to assign** in a month is the income up to that month, less everything assigned in any month (later ones included), less the overspending of the months before. A category that ends a month below zero starts the next at zero, and the amount comes out of that month's Ready to assign. |
| D8 | **The balance identity**, checked before every commit: the balances of the budget accounts at the end of a month = Ready to assign + everything available + what is assigned in later months + the transactions that still need a category. |
| D9 | **Kept totals.** A row for each category and month holds Assigned, Activity and Available, and a row for each month holds its totals. The transaction that changes a month rewrites them from that month on. A read never goes back over history. |
| D10 | **The change log is the history.** Every write is a change set with the rows it touched, before and after. Undo applies the inverse, and is logged too. Replaying the log from the start gives the same budget: that is what `kanz check` compares. Amounts assigned are undone by their difference, so a later assignment to the same category stays. |
| D11 | **Versions.** Every applied change, undo or redo takes the next version. A write says the version it was based on, and is refused when something it touches has changed since. A change elsewhere does not refuse it. |
| D12 | **A write answers with its patch**, the new values of everything it changed, and the event stream sends the same patch to the other clients. A client applies patches in order of version and never has to read again. |
| D13 | **The rules run in the page too.** `kanz-core` is compiled to WebAssembly. The page predicts a change, formats amounts and reads a typed sum with the same code as the server, so no rule is written twice. The server's answer replaces the prediction. |
| D14 | **A target's monthly amount** is what is left divided by the months left, this one included, rounded up to a whole unit. A category that is overspent is listed as overspent and not as underfunded: covering it comes first. |
| D15 | **Today** comes from the server's clock. `KANZ_TODAY` fixes it, for tests, demos and pictures. |

## Time budgets

Medians in a release build, on the large sample (five years, about 30 000 transactions, 20 groups, 60
categories, 15 goals, 3 loans), held by tests in CI.

| What | Budget |
|---|---|
| Cold start to Home drawn with its figures, on an empty budget and on the large sample | 1.5 s |
| A keystroke in any field, in Ctrl K and in the Spending search | 16 ms |
| Each read on the server | 5 ms (25 ms in a debug build) |
| One write on the server, with its balance check | 10 ms |
| A write, from the key press to the confirmed result on screen | 100 ms; the change itself is drawn in the next frame |
| Opening the budget and answering the first request | 250 ms |
| A six-month spending report | 50 ms |
| Lists of transactions and changes | only the lines in view are drawn |

A timing test passes when one of three tries is within its budget. On a machine that is busy it uses
the loose bound; `KANZ_REQUIRE_TIME_BUDGETS=1`, which CI sets, asks for the strict one. It prints what
it measured.

## Words

One word per thing, in the interface, the API, MCP and the command line.

| Thing | Word | In the API | Not |
|---|---|---|---|
| Money not yet given a job | Ready to assign | `ready_to_assign` | to be budgeted, unassigned |
| What a category can still spend | Available | `available` | balance, remaining |
| Giving money a job | Assign | `assign` | budget, allocate |
| Moving between categories | Move money; Cover when it fixes overspending | `move_money` | reallocate, transfer |
| Topping up targets | Fund targets | `fund_targets` | fill, auto-assign |
| Entering a transaction | Add transaction | `add_transaction` | record, log, create |
| Between two accounts | Transfer | `transfer` | send, move between accounts |
| What a category needs this month | Target | `target` | budget, goal amount |
| An amount wanted by a date | Goal | `set_goal`, `goal` | savings plan, objective |
| Paying a loan | Record a payment | `record_loan_payment` | pay, repay |
| One thing that changed | Change, in History | `change`, `list_changes` | event, activity, entry |
| Taking a change back | Undo, Redo | `undo`, `redo` | revert, rollback |
| An app allowed to reach the budget | Connected app | `connection` | integration, client, agent |

## Waves

| Wave | What |
|---|---|
| 0 · Ground | The repository, the design and the reference |
| 1 · Rules | `kanz-core` |
| 2 · Store and operations | SQLite, change sets, the registry and every operation |
| 3 · Doors | The HTTP API, the event stream, MCP, the command line, limits |
| 4 · The app's frame | The page's skeleton and store, the shared parts, the desktop shell |
| 5 · Screens | Every screen, compared with its mocks |
| 6 · Finish | End to end, timing, accessibility, release 0.1.0 |
| After 0.1.0 | Another machine as a client |

## Not in this release

A phone or browser client, sign-in pages, MCP over HTTP, adding offline, updates from inside the app,
macOS and Windows, recurring transactions, loans that change rate, reminders, CSV import, net worth
over time, age of money, French.
