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
| D1 | **One server on each machine, many clients.** `kanz serve` owns the budget of its machine. The desktop app, `kanz mcp` and the command line are clients of the same versioned HTTP API (`/v1`), always of the server on their own machine. The page never touches the disk or Electron for data. On a second machine the server keeps a copy of the budget and talks to the main server (D16). A phone app can use the same contract. |
| D2 | **Rust for the server, React and TypeScript for the page, Electron for the window.** Packages: AppImage and .deb. |
| D3 | **One registry of operations.** Each operation is declared once, with its name, route, input, result and description: in `kanz-ops` when the budget in memory is enough, which is most, and in `kanz-commands` when it reads the file or the change log. The routes, the OpenAPI document, the MCP tools and the commands are made from it. Schemas come from the Rust types through `schemars`, for every door. |
| D4 | **No login on the machine that holds the budget.** The server makes a token at each launch and writes it to `server.json`, readable by the owner only. Electron adds it to each request, so the page's code never sees it. |
| D5 | **SQLite, one file for the budget and one for the machine, one writer.** The budget is in `kanz.db`. What belongs to the machine, such as its connected apps and the admin log, is in `queue.db` and never travels with a budget (D18). Both have WAL and `synchronous = FULL`: a change is on the disk before it is answered, because another machine may have it a moment later. A lock file keeps one server per data directory. |
| D6 | **Money is an `i64` of milliunits** (a thousandth of a unit). Dates are plain calendar dates. An amount on the wire is `{"milli": 120000, "text": "120.00"}` in results and may be typed as a number or a text in inputs. |
| D7 | **Ready to assign** in a month is what the months before left, plus the income of the month, less what is assigned in it, less what the month before overspent, less what is **held for later**: the amounts assigned in later months that their own income does not pay for. A category that ends a month below zero starts the next at zero. Ready to assign may go below zero, and says so: assigning is not refused. |
| D8 | **The balance identity**, checked before every commit: at the end of a month, the balances of the budget accounts = Ready to assign + held for later + everything available + the transactions that still need a category. |
| D9 | **Kept totals, and the budget in memory.** The file keeps a row for each category and month with its Assigned, Activity and Available, and totals for each month and account. The server holds them and every record but the transactions in memory (`Budget` in `kanz-core`), so a read of a month touches no file. A change is applied to a copy, proved, written, and then the copy takes the place of the budget. |
| D10 | **The change log is the history.** Every write is a change set with the rows it touched, before and after. Undo applies the inverse, and is logged too. Replaying the log from the start gives the same budget: that is what `kanz check` compares. Amounts assigned are undone by their difference, so a later assignment to the same category stays. |
| D11 | **Versions.** Every applied change, undo or redo takes the next version. A write says the version it was based on, and is refused when something it touches has changed since. A change elsewhere does not refuse it. |
| D12 | **A write answers with its patch**, the records it changed, before and after, and the event stream sends the same patch to the other clients. A client holds the same `Budget` and applies patches in order of version, so it never has to read again. |
| D13 | **The rules run in the page too.** `kanz-core` and `kanz-ops` are compiled to WebAssembly. The page holds a `Budget`, runs the same operations on it as the server, shows a change before it is confirmed, formats amounts and reads a typed sum with the same code as the server, so no rule is written twice. The server's answer replaces the prediction. |
| D14 | **A target's monthly amount** is what is left divided by the months left, this one included, rounded up to a whole unit. A category that is overspent is listed as overspent and not as underfunded: covering it comes first. |
| D15 | **Today** comes from the server's clock. `KANZ_TODAY` fixes it, for tests, demos and pictures. |
| D16 | **One main server, and copies.** The main server decides. Every other machine has a copy: the whole budget with its History, and a queue of the changes that the main server has not saved yet. The copy syncs in the background, also with the window closed. What belongs to a machine, such as its tokens and its queue, is in `queue.db`, and never travels with a budget file. [`architecture/sync.md`](architecture/sync.md) has the files, the routes, the states and the rules of D16 to D23. |
| D17 | **A private network, and a token for each machine.** Machines reach each other over a private network such as Tailscale, which encrypts what passes, so the server speaks plain HTTP, on a private address only. A device token is made and revoked on the main server. It comes in one file with the address, and is sent nowhere else. The network address never serves the page. |
| D18 | **A change is queued first, and saved once.** A copy writes a change to its queue before it sends it. The change has one key, everywhere and for good, so sending it again changes nothing. A copy takes what happened from the log of the main server and never from an answer. The main server only takes a change that was compared with its version of now. |
| D19 | **Offline is a second budget that is thrown away.** The queued changes are made on `offline.db`, with temporary numbers, by the same code as always. After syncing the copy goes back to the confirmed budget. The confirmed file never holds a guess. |
| D20 | **A person settles a conflict.** What adds never conflicts. A change that replaces something which another machine changed in the meantime is set aside with what depends on it, and the person keeps one of the two. A change that was dropped can still be kept later. A change keeps the day it was made. |
| D21 | **Two versions of Kanz can pause syncing, and lose nothing.** The changes that are sent have a data format with a number. While two machines have different numbers each goes on alone, and an update brings the queue to the new format. |
| D22 | **One main server at a time.** A person promotes a copy, and nothing does it alone. A count of the replacements stops the old main server when it comes back, and a random stamp on every change shows how far two histories are the same. What only one of them has goes to the list of conflicts. |
| D23 | **Every door.** A person in the app, an assistant over MCP and a script on the command line can each see how syncing goes, and settle conflicts, connect and disconnect as far as their token allows. Device tokens, promoting and restoring a backup are for the command line only. The assistant on the owner's own machine has no limits, unless the owner sets them. |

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
| Changing to another budget file that is open | 50 ms |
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
| The machine whose budget decides | Main server | `main` | host, master, primary |
| The budget on another machine, with its History | Copy | `copy` | replica, clone, backup |
| The changes a copy has not sent yet | Queue; Queued for one of them | `queued` | outbox, pending |
| Two changes of which one can stay | Conflict | `conflict`, `list_conflicts` | merge, collision |
| Bringing a copy and the main server together | Sync | `sync`, `get_sync` | refresh, update, replicate |
| The budget as it was on a day, in a file | Backup | `backup` | copy, snapshot |

**A sentence is on the screen when something is wrong, is blocked, or cannot be taken back.** What a thing is, or
what a button does, is not said at rest. An empty list keeps its one sentence and its action.
[`design/DESIGN.md`](design/DESIGN.md#when-a-sentence-is-on-the-screen) says what follows from it.

### The words of syncing

What a person reads about syncing is written once, by the server, and is the same in the app, over MCP
and in the command line. The pictures are named in [`design/DESIGN.md`](design/DESIGN.md#syncing). A
sentence is true in every state it can be shown in, and promises nothing that depends on something
else.

`text` and `next` of `get_sync`. The sidebar shows `text`, with "Needs attention" over it when that is
the state. Settings shows both.

| State | `text` | `next` |
|---|---|---|
| `connected` | Up to date | |
| `syncing`, with changes to send | Sending 2 of 3 changes | |
| `syncing`, with one change to send | Sending 1 change | |
| `syncing`, nothing is sent yet, with a queue | Syncing, 3 changes queued | |
| `syncing`, nothing to send | Getting the latest changes | |
| `syncing`, the file is downloaded | Getting the whole budget | |
| `offline` | Offline | |
| `offline`, with a queue | Offline, 3 changes queued | |
| `offline`, and `kanz.db` of the copy is damaged | Offline, 3 changes queued, and the budget file here is damaged | The budget file on this computer is damaged. The 3 changes that wait are safe, and a new file comes by itself once this computer syncs again. A whole one is kept in `<folder>`/offline.db. |
| `other_format`, older here | Kanz is older here than on the main server | Update Kanz on this computer. What you change meanwhile is kept here. |
| `other_format`, older there | Kanz is older on the main server than here | Update Kanz on the main server. What you change meanwhile is kept here. |
| `other_budget` | The main server has another budget | Make a file there with `kanz devices add`, connect again with it, and choose which budget to keep. What you change meanwhile is kept here. |
| `replaced`, on a copy | The main server has changed | Another computer took its place, or its budget was put back to an earlier day. Make a file with `kanz devices add` on the computer that is the main server now, and connect again with it. What you change meanwhile is kept here. |
| `replaced`, on the main server | This computer is not the main server any more | You can look at the budget here, and change nothing. Make a file with `kanz devices add` on the new main server, and connect with it. This computer becomes a copy then, and what only it has comes up under Conflicts. |
| `two_main_servers`, on the main server | Another computer is a main server of this budget too | The one at http://100.64.0.10:4765 says so. What is changed on one of the two is not on the other. To keep this one, stop Kanz here and run `kanz promote --yes`: the other one stops then. To keep the other one, make a file there with `kanz devices add`, and connect this one with it. This computer becomes a copy then, and what only it has comes up under Conflicts. |
| `old_main_server_refuses`, on the main server | The old main server cannot be told that this computer took its place | The one at http://100.64.0.10:4765 answers, and does not take this computer any more. It may go on as a main server, and what is changed there is not here. Make a file here with `kanz devices add` and connect that one with it, or turn it off. |
| `disk_full`, here | The disk of this computer is full | Make room on it. No change can be made here until then. |
| `disk_full`, there | The disk of the main server is full | Make room on the main server. What you change meanwhile is kept here. |
| `revoked` | This computer has lost its access | Make a new file on the main server with `kanz devices add`, and connect again with it. What you change meanwhile is kept here. |
| `unable` | This computer cannot write the budget | Look that the folder `<folder>` and all that is in it are yours, that you may write there, and that the disk works. Then sync now. |
| `damaged` | What came from the main server does not add up | Run `kanz check` on the main server. Once the budget adds up there, sync now. What you change meanwhile is kept here. |

- One of them is "1 change queued".
- **On a copy without a budget** `next` has "No change can be made here until the budget is here." in
  the place of "What you change meanwhile is kept here.". An `offline.db` that is served is a budget.
- **A budget file here that is damaged** is told until another one takes its place. One that is not there
  any more "is gone". When nothing waits it is "Offline, and the budget file here is damaged" and "A new
  one comes by itself once this computer syncs again.". With one change, "The change that waits is safe".
  The last sentence is left out when nothing whole is left. With "Needs attention" all of `next` comes
  after what a person has to do. The same sentences are `damage` in `get_status`, and the end of the refusal
  to disconnect. A copy without a budget has them in the refusal of whatever needs one.
- "Sync now" is the button, `sync_now` and `kanz sync now`. After `damaged` Kanz goes on by itself only
  once the main server has something else, such as a restored backup. A repair that changes nothing else
  is not seen from here, so the sentence asks for it.
- `unable` promises nothing about changes, since nobody knows which file cannot be written. Whoever makes one
  hears whether it was kept. `disk_full` here and `unable` are over as soon as this computer can write again,
  whether the main server answers or not: it is `offline` then.
- Words of Settings alone: while `offline`, under `text`, "The main server does not answer. Go on as
  usual: what you change is kept here until it is back." and "Last synced today at 09:12.", with `next`
  between the two when there is one. With a queue and "Needs attention", "3 changes queued." comes
  before `next`.
- Disconnect says "What is changed here from then on is not on the main server. You can connect again
  with a new file. What only this computer has then comes up under Conflicts."
- The form to connect says "This computer gets a copy of the budget, which also works while the main server
  is off. What only this computer has of the same budget comes up under Conflicts." The answer of
  `connect_main` ends with "3 changes that only this computer had are under Conflicts.", or "1 change that only
  this computer had is under Conflicts.", and the notice of the app says the same.
- The line above it is "Has the budget" or "Has a copy of the budget", and "Has the budget as it was"
  on a main server that was replaced. A computer that is no copy has "This computer is the main
  server", with copies or without. Backups are "One a day, the last 30 are kept" there, and "Made on
  the main server" on a copy.

What is said of a change on a copy:

| When | Where | What |
|---|---|---|
| It is in the queue and was made on the budget here, so it has a number | The notice in the app, with Undo | The same as for any change: Assigned 25.00 to Groceries |
| The same | The first line of the command. An assistant is told by `queued` | Queued until the main server answers: Assigned 25.00 to Groceries |
| The same | Its line in History, and what a screen reader says after it | Queued. The main server has not confirmed it yet. The line shows the first word |
| The same | Its drawer in History | Queued. It is saved on this computer. The main server has not confirmed it yet. |
| It is in the queue, and another computer did the same by now, so nothing is left to do of it | Nowhere but in the count of what is queued | Nothing of its own: the budget is as it would leave it, and History has the change of the other computer. It leaves the count once it was sent. |
| It is in the queue and could not be put into the budget here, as on a full disk. It has no number yet | The notice in the app, without Undo, and the first line of the command | Queued until the main server answers: Assigned 25.00 to Groceries |
| Undo was pressed in the app before it was known that the change is only queued | The notice | The change is still queued, so it cannot be taken back yet. Do it in History once the main server has answered. |
| The connection comes and goes, so that the change never has its turn. `busy` | The refusal | The connection to the main server comes and goes, so nothing was changed. Try again in a moment. |
| Kanz is told to stop before the change had its turn | The refusal | Kanz stops, so nothing was changed. Make the change again once it runs. |
| The budget is already as the change would leave it, `nothing_to_do` | The refusal | The one it always was, such as: It is deleted already. |
| Its key was used before, the queue does not have it any more, and it cannot be told to be the same, `key_reused` | The refusal | This key was used before, and this was done with it: Assigned 155.50 to Groceries. If that is what you meant, it is done. For another write, choose a new key. |
| It was set aside, and is sent again with its key | The refusal | The same thing was changed twice. It is kept under Conflicts, with the number 12. Keep mine to make your change on top of the budget as it is, or keep theirs to go on without it. After a refusal of the main server it has that one's words around the middle sentence |
| The same, and it waits for another one | The refusal | This change waits for another one that was set aside: “Added the category Sports in Everyday”. Choose for that one first. It is under Conflicts, with the number 12. |
| The same, and it waits for several | The refusal | This change waits for others that were set aside: “Added the category Sports in Everyday” and 1 more. Choose for that one first. It is under Conflicts, with the number 12. |
| It was left out, and is sent again with its key | The refusal | Theirs was kept, so this change was left out. To make it after all, keep mine for the number 12. |

`message` and `next` of `list_conflicts`, and the short words for it in the list, `short`:

| `why` | In the list | `message` | `next` |
|---|---|---|---|
| `changed` | Changed twice | The same thing was changed twice. | Keep mine to make your change on top of the budget as it is, or keep theirs to go on without it. |
| `changed`, and nothing is left in `theirs` | Not in the budget | This change could not be made before. | Keep mine to try again, or keep theirs to go on without it. |
| `refused`, it would work now | Not in the budget | The same | The same |
| `only_here`, `theirs` is empty | Not in the budget | The budget does not have this change. | Keep mine to make your change on top of the budget as it is, or keep theirs to go on without it. |
| `only_here`, with `theirs` | Changed twice | The budget does not have this change, and the same thing was changed there too. | Keep mine to make your change on top of the budget as it is, or keep theirs to go on without it. |
| `only_here`, and all of `theirs` was done on this computer | Changed twice | The budget does not have this change, and the same thing was changed since. | The same |
| `unreadable`, a number that means nothing | Cannot be kept | What this change was about cannot be found any more. | If you still want it, make it again yourself. Then keep theirs to take it off this list. |
| `unreadable`, the format | Cannot be kept | This version of Kanz cannot read this change. | The same |
| `unreadable`, the input is gone | Cannot be kept | The budget does not have this change any more, and this computer did not keep what it needs to make it again. | The same |

**When `choices` has no `mine`,** these take the place of the sentences above, for every `why` but
`unreadable`. `cannot_keep` is what stands where the button was.

| When | In the list | `message` | `next` | `cannot_keep` |
|---|---|---|---|---|
| It is refused, and something else has to be done first | Not possible now | The refusal: This transaction is deleted. | What to do, and the choice: Restore it first. Then keep mine, or keep theirs to go on without it. | It cannot be kept as the budget is now. When that changes, the choice is there again. |
| It needs something that is not in the budget any more | Not possible now | There is no category Outings any more. For a transaction without a title: The transaction is not in the budget any more. `theirs` has what took it away | Make it again the way you want it. Then keep theirs to take this one off the list. | The same |
| The name is taken | Not possible now | There is one called Travel card already. | Rename that one first. Then keep mine, or keep theirs to go on without it. | The same |
| It is refused, and its `next` asks for something else to be typed | Not possible now | The refusal | Make it again the way you want it. Then keep theirs to take this one off the list. | The same |
| This main server was replaced | Not possible now | This computer is not the main server any more. | Connect it with the new main server, then choose. Or keep theirs to go on without it. | It can be kept again once this computer is connected. |
| `unreadable` | Cannot be kept | As above | As above | It cannot be kept. |

`then` of a later change under `with`. The name is the `did` of the other one.

| When | `then` |
|---|---|
| It waits for this one alone | It is made with mine, and dropped with theirs. |
| It waits for another one too | It also needs “Added the category Sports in Everyday”. It is made once you keep mine in both, and dropped once you keep theirs in one of them. |
| It waits for several others | It also needs “Added the category Sports in Everyday” and 1 more. It is made once you keep mine in all of them, and dropped once you keep theirs in one of them. |
| The other one cannot be kept now | It also needs “Added the account Travel card, with 0.00”, which cannot be kept as the budget is now. It waits for that one after you keep mine, and is dropped once you keep theirs in one of them. |
| The other one is `unreadable` | It also needs “Put −38.00 for Boulangerie in Eating out”, which cannot be kept. So it is not made, whatever you choose here. |
| It has a reason of its own | It has a reason of its own to wait: The same thing was changed twice. It comes into this list after you keep mine, and is dropped with theirs. |
| The same, and it waits for another one too | It has a reason of its own to wait: The same thing was changed twice. It also needs “Added the category Sports in Everyday”. It comes into this list once you keep mine in both, and is dropped once you keep theirs in one of them. |
| This one cannot be kept | It is dropped with theirs. |

The one that is named is the first in the order of the queue.

The answers and refusals of `settle_conflict`:

| When | `message`, or `did` | `next` |
|---|---|---|
| Keep mine | What the change did, on top of the budget as it is: Changed −48.00 for Taxi in Outings, it was −45.00 | |
| Keep mine, and nothing is left to do | The budget has this already. Nothing was changed. | |
| The same, and something waited for it | The budget has this already. What waited for it was made. | |
| Keep theirs | Kept theirs. 1 change was left out. With several: Kept theirs. 2 changes were left out. | |
| Keep theirs, for one that was left out before | This change was left out before. Nothing was changed. | |
| `stale`: something was changed there since the list was read, or before it could be made | This conflict has changed. | Look at it again, then choose. |
| Keep mine, and it cannot be kept as the budget is | The `message` of the list | The `next` of the list |
| Keep mine, and it waits for another one | This change needs another one that is not in the budget: “Added the category Sports in Everyday”. | Keep mine for that one first. It has the number 12. |
| The same, and it waits for several | This change needs others that are not in the budget: “Added the category Sports in Everyday” and 1 more. | The same |
| It is settled already, and the change is in the budget | This conflict is settled already. | To take the change back, undo it in History. |
| It came with the log, or is not a conflict | There is no such conflict any more. | Look at the list again. |

In a terminal `kanz conflicts list` has "Mine", "Theirs" and "Later" beside what was done and what each choice
leaves, "The budget as it is, without this change." where the other side did nothing, and the command for each
choice. Without conflicts it says "There are no conflicts."

The refusals of `connect_main`. Nothing has changed on this computer after any of them.

| When | `message` | `next` |
|---|---|---|
| Any other file | This is not a file that `kanz devices add` made. | Choose the one it made on the main server. |
| No answer | The main server does not answer. | See that it is on and on the same private network, then connect again. |
| A wrong or revoked token | The main server does not accept this file. | Make a new one on the main server with `kanz devices add`. |
| Another format, older here | Kanz is older here than on the main server. | Update Kanz on this computer, then connect again. |
| Another format, older there | Kanz is older on the main server than here. | Update Kanz on the main server, then connect again. |
| Not `current` | That computer is not the main server. | Make the file on the one that is. |
| No budget there | There is no budget on the main server yet. | Start one there, or bring one with `kanz backups restore`, then connect again. |
| The count here is higher | Another computer has taken the place of that one as the main server. | Make the file on the computer that is the main server now. If it is this one, connect that computer to this one. |
| The name of this machine | This file leads back to this computer, or to one that Kanz was copied to with its whole folder. | Start one of the two with an empty data folder, and keep the old folder. |
| The disk here is full | The disk of this computer is full. | Make room on it, then connect again. |
| The disk there is full | The disk of the main server is full. | Make room on the main server, then connect again. |
| A count of its budget that cannot be | What the main server says of its budget cannot be right. | Update Kanz on both computers, then connect again. |
| A file here cannot be read or written | What it was | Look that Kanz may write in its data folder and that the disk works, then connect again. |
| The download fails `check` | What came from the main server does not add up. | Run `kanz check` on the main server, then connect again. |
| `needs_choice`: another budget is here | This computer has another budget: 6 accounts and 668 changes, last changed today at 09:12. | To put the one of the main server in its place, connect with `replace`. The one that is here is kept in `backups/replaced-2026-12-15.db`. |
| The same, and changes or conflicts wait | The same, and: 3 changes are queued and 2 conflicts are not settled. If you replace the budget, they are never sent and leave the list. | To have the 3 changes in this budget first, keep it and disconnect. To replace it, connect with `replace`. The one that is here is kept in `backups/replaced-2026-12-15.db`, without them. |
| `needs_choice`: changes or conflicts wait for another budget, whose file here is missing or damaged | This computer has another budget, and the file of it is missing or damaged. 1 change is queued. If you replace the budget, it is never sent and leaves the list. | To keep it, let this computer get its budget from its own main server again first: sync now. To replace the budget, connect with `replace`. The list is kept in `backups/`. |

The name of the kept file is not known before it is made, so `needs_choice` says "is kept in
`backups/`", and the answer of a `connect_main` that did it has the whole path in `kept`. When something
waited, `kept_queue` has the path of its list.

Nothing is asked about the same budget. What only this computer has of it comes into the list of conflicts.

The refusals of `disconnect_main`:

| When | `message` | `next` |
|---|---|---|
| `needs_choice`: changes are queued | 3 changes are still queued. | To make them in the budget here and send them no more, disconnect with `even_if_queued`. One that does not fit is set aside. |
| `no_budget`: no budget here that can be read | The budget is not on this computer yet, so it cannot go on by itself. | Disconnect once the budget is here. |

The refusals of any other write that come from syncing:

| When | `message` | `next` |
|---|---|---|
| `disk_full`: the disk here is full | The disk of this computer is full, so nothing was changed. | Make room on it, then try again. |
| `replaced`: this main server was replaced | This computer is not the main server any more, so nothing was changed. | Make a file with `kanz devices add` on the new main server, and connect with it. |
| `no_budget`: a copy without its budget | The budget is not on this computer yet. | The `next` of `get_sync`. Where that one has none: It comes by itself once the main server answers. |
| `no_budget`: a change is queued that the `offline.db` could not take, and `kanz.db` is lost, so no other one can be made | The budget on this computer does not have your last change yet, so nothing was changed. | `damage` of `get_status` |
| `no_budget`: on a main server, somebody put another file in the place of `kanz.db` | Another file was put in the place of kanz.db while Kanz was running. Nothing can be looked at or changed until Kanz starts again. | To use that file, start Kanz again. It is better to stop Kanz and to bring the file in with `kanz backups restore`: then your other computers know of it too. |
| `no_budget`: the same, just as the budget there is about to be replaced | Another file came to the place of kanz.db while the budget here was about to be replaced. Nothing was taken from that file, and nothing was replaced. | Look at which budget is here now, then try again. What was here before may be in the backups folder. |
| Interest that the main server has not added yet (R33) | This interest is not final until the main server has added it. | Change it once this computer is up to date again. |
| A write for a budget that is not here any more (R49) | The budget was replaced by another one in the meantime. | Look at it again, then make the change again. A number may stand for something else now. |
| The same, for a change that was in the queue already | The budget was replaced by another one in the meantime. | The main server from before may have your change. Look at the budget here before you make it again. |
| `invalid_input`: more than 2 MB on its way (R12), or as it comes in, on any server | This change is larger than the main server takes. | Make it shorter, or make it in parts. |
| `stale`: it was checked again, and what was looked up here is something else by now (R26) | The budget was changed in the meantime, so nothing was done. It would have been: Recorded a payment of 450.00 on Car loan. Now it would be: Recorded a payment of 100.00 on Car loan. | Make it again if that is right. |
| `stale`: a name stands for another record by then | What this change is about was replaced by something else with the same name in the meantime. | Look at it, then make the change again. |

What the page says itself, in the notice, when another budget takes the place of the one it shows
(R49). It is there from the first answer that tells it and after the new budget is loaded:

| When | Text |
|---|---|
| Nothing was lost with it | The budget was replaced by another one. |
| It is the budget of a connect that was made here | Connected. This computer has a copy of the budget now. The one that was here is kept in `<file>`. |
| The same, and something was lost as below | The same, and: What you were changing is not in it, so make the change again if you still want it. |
| A write was refused for it, or something was typed and not saved | The budget was replaced by another one. What you were changing is not in it, so make the change again if you still want it. |

## Waves

| Wave | What |
|---|---|
| 0 · Ground | The repository, the design and the reference |
| 1 · Rules | `kanz-core` |
| 2 · Store and operations | SQLite, change sets, the registry and every operation |
| 3 · Doors | The HTTP API, the event stream, MCP, the command line, limits |
| 4 · The app's frame | The page's skeleton and store, the shared parts, the desktop shell |
| 5 · Screens | Every screen, as in the design |
| 6 · Finish | End to end, timing, accessibility, release 0.1.0 |
| After 0.1.0 | Two machines: a main server and copies ([`architecture/sync.md`](architecture/sync.md)) |

## Requirements

The list of the reference ([`reference/doc.js`](reference/doc.js)), with the issues that cover each
requirement or what it waits for. "Web app" in the reference is the desktop app here.

### Agent interface (MCP)

| ID | Requirement | Priority | Where |
|---|---|---|---|
| FR-M1 | MCP server with rmcp: Streamable HTTP with OAuth 2.1 for cloud agents, stdio for agents on the same machine | must | #21; over HTTP with OAuth waits for a phone or cloud client |
| FR-M2 | Twenty-two intent-level operations; category and account names are fuzzy-matched; ambiguity returns the candidates | must | #11, #12 |
| FR-M3 | Every write returns what it did, its effect on balances, Available and Ready to Assign, and how to undo it | must | #11 |
| FR-M4 | Every write accepts dry_run and an idempotency key | must | #11 |
| FR-M5 | Text from outside (titles, notes, imported descriptions) is returned in marked data fields | must | #21 |
| FR-M6 | Agents are invisible in the app: no agent screens, labels or approvals; their changes are ordinary changes in History | must | #21, #39 |
| FR-M7 | Resources for the overview, a month and the setup; prompts for monthly review, weekly check-in, clearing to-dos, can I afford | should | #21 |
| FR-M8 | explain: break any computed number into the transactions and assignments behind it | should | #12 |

### Guardrails

| ID | Requirement | Priority | Where |
|---|---|---|---|
| FR-G1 | Every change is a change set with its inverse; any change can be undone and redone | must | #10 |
| FR-G2 | Whatever a person can do in the app, the assistant on their computer can do over MCP and a script with `kanz`. An operation says at which doors it is, with a reason where one lacks it, and a test compares them with what the page asks. The token of a script never opens connections, tokens, checks, copies or the export. The command line alone has device tokens, promoting a server and restoring a copy. Nothing deletes the budget | must | #23, #109 |
| FR-G3 | Limits in kanz.toml for the token of a script: amount per call, rows per bulk change, calls per hour; over a limit it is told to use the app. The assistant on the owner's computer has none, because every change can be undone, unless the owner sets some under `[assistant]`; then the refusal says where they are | must | #23, #109 |
| FR-G4 | Connections can be revoked from Settings → Security or with kanz connections revoke | must | #23, #40 |
| FR-G5 | Every workflow passes the state machine checks: no dead ends, a way back from every risky change, no state only an agent can leave | must | #16 |

### Web app

| ID | Requirement | Priority | Where |
|---|---|---|---|
| FR-W1 | One responsive web app: sidebar from 900px wide, with Ctrl K to jump to an account or a category; below it five tabs (Home, Budget, Spending, Accounts, Reports), an Add transaction button within thumb reach and 44px controls; installable; French and English; screen reader and large text | must | #26, #41, #44; the phone layout, installing and French wait |
| FR-W2 | Home: Ready to assign and a to-do list (needs a category, overspent, targets to fund, accounts to reconcile) that opens in place, then one goal, pinned categories and the latest changes. Nothing else | must | #32 |
| FR-W3 | History: every change, newest first, with Undo and Redo | must | #39 |
| FR-W4 | Quick add with a keypad that adds up sums, spending or income, suggested category from the title; works offline and sends later | must | #33; offline on a second computer with #103; a phone client later |
| FR-W5 | Settings: currency and formats, passkeys, recovery code, connected apps, export | must | #40; passkeys and the recovery code wait for a browser client |
| FR-W6 | Reminders for overspending and accounts to reconcile | later | later |
| FR-W7 | Spending: every transaction by day with title and category; search; recategorise and delete, each undoable | must | #13, #34 |
| FR-W8 | Reports: one spending explorer that drills from all spending to a group, a category and its transactions, with a monthly trend and average at each level; income against spending | should | #8, #17, #38 |
| FR-W9 | Budget: tabs for overspent, underfunded and money available; a category opens in place under its row, with a status line; Undo and Redo beside the title | must | #30, #31 |

### Parity and consistency

| ID | Requirement | Priority | Where |
|---|---|---|---|
| FR-P1 | One command registry in Rust; the HTTP API routes and the MCP tools are generated from it with the same names (operationId equals tool name), inputs and results | must | #11, #19, #21 |
| FR-P2 | A parity test lists the registry, the OpenAPI document and the MCP tool list, and fails the build on any difference | must | #11, #21 |
| FR-P3 | The API and MCP share dry_run, idempotency keys, limits, error codes and the result shape: did, effect, undo | must | #11, #23 |
| FR-P4 | Every write runs in one SQLite transaction; the balance identity is checked before commit, and a write that would break it is refused | must | #10 |
| FR-P5 | Open screens update live from the change stream, so a phone and a laptop never show different numbers; a write based on an old version is refused with what changed | must | #20, #25 |
| FR-P6 | One glossary: the same word for a thing in the app, the API, MCP and the CLI; the notice after a change is the result's did text | must | #11, #33 |
| FR-P7 | One format for amounts and dates everywhere, from Settings; results carry raw milliunits and the formatted text | must | #4, #25 |

### Admin CLI

| ID | Requirement | Priority | Where |
|---|---|---|---|
| FR-K1 | kanz init, serve, mcp, status and migrate: set up and run the server | must | #19, #21, #22 |
| FR-K2 | kanz tokens, connections, passkey and recovery-code: create, list and revoke access | must | #22; passkey and recovery-code wait for a browser client |
| FR-K3 | kanz check: recompute every month and verify the balance identity, linked transfers and change-set inverses; non-zero exit on a problem | must | #10, #22 |
| FR-K4 | kanz export and kanz log; every admin command prints a table, or JSON with --json, and is written to an admin log shown in Settings → Security | should | #22, #40 |

### Stack and hosting

| ID | Requirement | Priority | Where |
|---|---|---|---|
| FR-H1 | Rust backend as a Cargo workspace: core, store, commands, api, mcp and the binary | must | #1 |
| FR-H2 | TypeScript web app with React and Vite; its API types are generated from the server's OpenAPI document | must | #25 |
| FR-H3 | One binary serves the web app, the API and /mcp on one port, in one container | must | #19; MCP is over stdio and there is no container yet |
| FR-H4 | One user: passkey sign-in and a recovery code; no members or roles | must | one user stands; sign-in waits for a browser client |
| FR-H5 | Web app private over Tailscale; only /mcp public, behind OAuth, when cloud agents are used | must | #47, #102 to #105: tokens on a private network |
| FR-H6 | Install with one container and a first-run page: passkey, recovery code, currency, date format | should | #28, #29: a package instead of a container |

### Budgeting core

| ID | Requirement | Priority | Where |
|---|---|---|---|
| FR-A1 | Accounts: create, rename, close, reopen; cash, checking, savings, loan; on budget or tracking | must | #9, #15 |
| FR-A2 | One balance per account: a transaction counts from the moment it is entered | must | #9, #12, #92 |
| FR-A3 | Reconcile: compare the balance with the real one, with an adjustment to Ready to Assign. It locks nothing | must | #15, #35, #92 |
| FR-C1 | Category groups and categories: create, rename, reorder, hide, delete with their transactions and assigned amounts moved | must | #9, #15, #40 |
| FR-C2 | Month view with Assigned, Activity, Available and Ready to Assign | must | #5, #12 |
| FR-C3 | Assign in any month, including future months; move money between categories and Ready to Assign | must | #5, #14 |
| FR-C4 | Rollover of leftovers; cash overspending taken from next month's Ready to Assign | must | #5 |
| FR-C5 | Quick assign: fill underfunded targets, last month's amounts, reset | must | #14, #30 |
| FR-C6 | Month and category notes | should | #14 |

### Goals and loans

| ID | Requirement | Priority | Where |
|---|---|---|---|
| FR-L1 | A goal is a category target with an amount and a date (or yearly); its monthly amount is worked out again each month from what is left and the months to go | must | #6 |
| FR-L2 | Goals screen: every goal with saved, to go, monthly amount and status (on track, behind this month, reached, paused); add, change, pause and resume, each undoable | must | #14, #36 |
| FR-L3 | Changing a goal's amount or date shows the new monthly amount before saving; the current pace gives an expected finish date | must | #6, #36 |
| FR-L4 | Loans as accounts with terms: with interest (rate, payment, payment day), flexible (no interest, a pay-off date), and money you lent | must | #7, #37 |
| FR-L5 | A loan payment is a transfer from a budget account, taken from the loan's payment category; interest is posted on the 1st; payments above the balance are refused | must | #15, #37 |
| FR-L6 | Payoff plan: payoff month, payments left and interest still to pay; a what-if for paying more, which can become the new payment | must | #7, #37 |
| FR-L7 | Paid-off loans can be closed and reopened; money a friend pays back goes to Ready to assign; net worth is one line on Accounts | should | #15, #37, #40 |

### Budgeting core

| ID | Requirement | Priority | Where |
|---|---|---|---|
| FR-T1 | Monthly, yearly and by-date spending targets, set aside or refill, with needed, underfunded and on-track status | must | #6, #14 |
| FR-T2 | Savings-balance and monthly-savings targets | later | later |
| FR-X1 | Transactions with splits and transfers; search and filter; bulk edit | must | #9, #13, #34 |
| FR-X2 | One title for each transaction, in the person's words, with a suggested category from history | must | #13, #40, #95 |
| FR-X3 | Recurring transactions created when due | later | later |
| FR-R1 | Spending by category or group over a date range | must | #8, #17, #38 |
| FR-R2 | Income vs expense, net worth, age of money | later | income against spending in #17 and #38; net worth and age of money later |
| FR-E1 | Export everything as JSON and CSV | should | #22 |
| FR-N1 | Money as integer milliunits; dates as plain calendar dates; budget rules in one pure, fully tested crate | must | #4 |

## Not in this release

A phone or browser client, sign-in pages, MCP over HTTP, adding offline, macOS and Windows, recurring
transactions, loans that change rate, reminders, CSV import, net worth over time, age of money, French.
