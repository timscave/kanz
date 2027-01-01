# The operations

An operation is declared once (D3). The routes, the OpenAPI document, the MCP tools and the commands
are made from the list, so they have the same names, inputs, results and refusals.

| Crate | Holds |
|---|---|
| `kanz-ops` | the operations the budget in memory can answer, as pure functions |
| `kanz-commands` | the registry with all of them, and the ones that read the file or the change log. `ADMIN`, with what is about the file and who may connect |

## One operation

A definition has a name, a route, a kind (`read`, `write` or `destructive`), a title, a description,
the doors that do not have it and the types of its input and result, whose schemas come from
`schemars`.

- A **read** is a function from the input and the budget to an answer.
- A **write** is a function from the input and the budget to a `Plan`: the records it changes, and
  one sentence that says what it did. History, the notice in the app and every other door show that
  sentence.
- Before it plans, its input is made **exact** (R18 in [`sync.md`](sync.md)): each name is a number,
  each amount too, and what it would look up is written out. `Exact` in `writes/mod.rs` does it, and
  the plan gets nothing else. The log keeps the exact one, so it means the same on a budget where the
  names are others. `tests/exact.rs` asks for an input of each write.

Neither touches a file or a clock. The page runs the same functions on the budget it holds in memory
(D13, `crates/kanz-wasm`), so what it shows before the server answers is what the server will answer.
The schemas are the `schema` feature of `kanz-ops`, which the page leaves out.

`find_transactions`, `list_changes`, `get_change`, `explain`, `undo` and `redo` need the file, and
live in `kanz-commands`.

`find_transactions` looks through the **register**: every transaction in short, in memory, kept at
the version of the budget. Only the ones to show are read from the file. That is what keeps a search
of 30 000 at about a millisecond.

`list_changes` with a text looks through the **words** of every change, in memory too
(`kanz_store::log::Words`), for the page and for the count of each area. A change keeps its words for
good, so they are read when the budget opens, and a search reads only the ones made since.

`get_change` tells what taking the change back would do by planning it. A change that hundreds of
later ones lean on is not planned past the first 25: the choices are there, without their figures.

## Names

Accounts, groups and categories are named by their number or by what a person types. Case
and accents do not count. A part of a name is enough when it fits one record. When it fits several,
or none, the refusal has the candidates: nothing is guessed.

A transaction has a `title`, which is any text on one line. It is no record: nothing has to be made or
matched for it. The budget keeps how each title was last used, however it is written, and that gives
a new transaction its category when none is named. `list_titles` has them, the last used first. The
parts of a split have a note of their own, the `memo` of a line.

## What a write goes through

1. The fields every write takes (`dry_run`, `idempotency_key`, `reason`, `based_on`, `patch`) are
   taken out of its input. Another device of the owner gives `made_at` and `made_on` too, for a change
   that was made before: they are refused from anyone else, and no schema shows them.
2. It waits for the budget, and who asks is looked up again in `queue.db`. Whoever was revoked
   meanwhile is refused, and nothing of theirs is written. `Commands::store_for` does it, and
   `Commands::machine_for` for what changes only `queue.db`, which waits for no write. Where both are
   held, the budget comes first.
3. The key gets the name of this machine before it, and a write without one gets a random key. Only
   what a device sends has its whole key already. A key that was used for the same request answers
   with the first result. For another request it is refused. It is looked for in `queue.db` first,
   then in `kanz.db` when another file is served, and then in the file that is served.
4. On a copy a write that is no dry run does not get here: it goes through the queue
   ([below](#the-queue-of-a-copy)). On a main server that was replaced it is refused. What the machine is, is
   kept in memory, since another program may hold up `queue.db`.
5. A write that was made for another history than that of the file is refused with `stale`: its
   numbers may stand for other records here. `Commands::call_for` takes the history. `Commands::call`
   is for a caller that has this file. A `based_on` that is later than the version of the file is
   refused with `invalid_input`. For a device it has to be the very version of the file, or the write
   is refused with `stale`: only the copy compares what was changed meanwhile.
6. The write is planned. Today is the day it was made: `made_on`, or the day here. For a script the
   plan is held against its limits: 5 000.00 moved, 50 lines, 120 changes an hour. The owner and a
   device of the owner's have none, and the assistant the ones the owner sets.
7. The budget with the plan applied is compared with the budget now. That is the `effect`: Ready to
   assign, each category's Available and each account's balance, before and after.
8. A dry run stops here. Otherwise the store commits it, and its follower gets the patch. There is
   one follower: the event stream of the server that has the file.

An undo and a redo go the same way. `based_on` is compared twice: with what the change did, before
anything is planned, and with all that the undo would touch.

Writes run one at a time. Reads run beside them, on a read-only connection and the budget of the
same version.

A refusal is a `Problem`: a code for programs, a message for people, what to do next, and the
candidates or changes it is about. `nothing_to_do` says that the budget is as the change would leave it
already. A change that cannot do what it was made for is `refused`. A refusal can carry a `clue`, which no
door sends: what has to be done first, and what has the name that is taken. The list of conflicts makes its
sentence from it.

## The queue of a copy

`src/queue.rs` has what a copy does with a write in the place of making it. `kanz-sync` calls it, one
write at a time, and has the network.

| Function | What it does |
|---|---|
| `find` | Looks for the key, in every state of the copy, also when it has no budget |
| `begin` | Steps 1 to 7 on the budget of the copy, while it still follows the main server of that join (R54). The exact input goes into `queue.db` in the place of the commit, as `sent`, and this gives what is sent. The limits of an assistant and of a script are looked at here, with what waits in the queue |
| `next` | The same for a row that is there: looks whether the budget has the change by now, compares it, and marks it as sent |
| `was_refused` | The row goes with its numbers when somebody waits. When nobody does it is set aside, with what depends on it |
| `answer`, `is_queued` | What the caller gets, from the log, from `offline.db` or from the row. A budget that cannot be read counts as one that does not have it (R12) |
| `make_what_waits` | On a main server: makes what is left from when it was a copy |

`Commands::accept` writes what the log brings, up to `TOGETHER` changes in one transaction, and says which
rows are over with it. `Machine` keeps in memory what `queue.db` learns a moment later (R14), and answers as if
the file had it: `Machine::catch_up` writes it. So nothing but `Machine` reads the rows of a queue that is open.
The rules are [R12 to R31](sync.md#the-rules).

**`src/offline.rs` is a copy without its main server.** `go_offline` makes `offline.db` of the budget and of all
that waits, and gives `Commands` for it that have those of `kanz.db` in them. They do everything the
others do, and differ in this:

- A write is worked out, queued, and made here, in this order and before the next one (R47). Once it is in the
  queue, nothing that is wrong with the file is an error of it (R12): the answer is `queued` without a number,
  and `is_behind` is true, since the file has to be made again. `write_here` answers nothing at all when that
  was so before, and then nothing was done.
- Each change that waits is made with the numbers it had, by the steps of any other write: compared, planned
  and saved. `queue.db` notes new numbers before anybody can see them, and nothing else gets them from then on,
  also when the change is only tried or cannot be saved (R20).
- Interest is added before a change and after it, and nowhere else. So a file that is made again has it at the
  same places. Whoever touches interest that is only here is refused (R33).
- `in_kanz_db` reads the budget as the main server has it: for a key, for what others changed, and for whether
  a row is over. Whoever holds the store of an `offline.db` may take the one of `kanz.db`, and never the other
  way round. When that one is damaged, `was_in_kanz_db` looks for a key in the `offline.db`. A change with a
  temporary version does not count there: it is in the queue, or it was refused since (R13).
- A backup, `check_books` and the size of the file are of `kanz.db`. An export has what is shown.

`leave_offline` closes the file and gives back the others. It removes the file once `kanz.db` could be read, and
keeps it otherwise (R2). `close_offline` leaves it for whoever knows what comes next, and `forget_offline`
decides then. `may_be_made_again` refuses to make one again while it is the last whole budget.

## Conflicts

**`src/compare.rs` says whether a change that waited still means what its maker meant** (R23 to R28 in
[`sync.md`](sync.md#conflicts)). `touches` says for each thing whether a change makes it, adds to it or
replaces it, from what was planned and never from the name of the operation alone. `compare` plans it on a
budget, and looks in the log for what was done to those things since, by somebody whose changes its maker had
not in front of them. It is asked before a change is sent, when `offline.db` is made again, on a main server
that was a copy, and for the list. The main server itself compares one number (R26).

**`src/conflicts.rs` has the list and the choices.** `list_conflicts` and `settle` are for the budget that is
shown. What would come of a choice is never worked out in another way than by doing it: the change is planned
and made in `Store::attempt`, with what waits for it, and all of that is thrown away. So the figures are those
of the budget after the choice. `settle` puts a change into the queue again or drops it, and a main server
makes it at once. `settled` says what came of it, once the queue was sent.

- Nothing of a trial is published. `save` writes, and `make_in` writes and tells: only the first is for a
  trial.
- What temporary numbers stand for in a trial is in `Tried`, and never in `queue.db`.
- The sentences are in that file, but for those of a refusal, which are the operation's own.

## By itself

On the first use of a day the budget adds the interest that is due on its loans, a change for each
loan and month. These changes cannot be undone, but go with a loan that is.

An undo or a redo can leave interest due on a day that was looked at already: when a payment of an
earlier month is undone, or when a loan is put back whose interest went with it. That interest is added
on the next day, so that a redo or an undo before it is exact. Which day was looked at is only in memory.
So when Kanz starts again before that, the interest is added then, with the first request. It is added
once, and it is the same change as on the next day. A file that somebody touched is no reason to look.

A device can be a day or two ahead. When it made a change in a month that has not begun here, the
interest up to that month is added first, in one transaction with the change. A change that is refused
leaves none. After a change that was made in a month that is over, the interest is looked at again.

When several months are due at once, the earliest month comes first, on every loan that lacks it. So a machine
that was off for two months has the interest in the same order as one that was on.

## A copy

`src/follow.rs` has what a copy does with its own budget: `accept` writes what the log brought, for the
join that it was opened for, and tells the follower, `follow_main` and `leave_main` begin and end it, and `holds` says what there is to compare
with a main server. [`kanz-sync`](sync.md) says when. `src/sync.rs` defines the operations for a person:
they are not in History, so they have a list of their own, `SYNC`.

A copy can be without its budget, or have one that is damaged. `Commands::open` gives it all the same, and
what needs the budget is refused with `no_budget`. A change that is in the queue needs none to be found.

**Whether the file of a copy is still whole** is in `src/damage.rs`. `holds` looks there, and says of a
damaged one that it is not here. The whole file is read once, and again when a read of the budget failed.
`can_be_read` in the store decides, for a start as well. On a main server nothing looks: there an error is an
error. `src/lost.rs` has what a person is told of a damaged one, for `get_sync`, `get_status` and each refusal.

## A file that somebody put there

Somebody can put another file in the place of `kanz.db` while it is open, or remove it.
[Syncing](sync.md#the-files) says what follows from that. `src/damage.rs` has it for a main server too:

- **`needs_a_budget` comes before whatever reads the file or writes to it**, and once more before an answer
  is given. `opened` gives the store with the same question asked. When the file has another budget by now, the
  store lets go of it, and from then on everything gets the same `no_budget`.
- **When it was only touched, nobody hears of it.** The store opens it again. What was read meanwhile may be
  of a file that was half there, so `read_in_place` reads it again. `steadily` does the same for whoever has
  the store.
- **What is committed never runs again.** `steadily` gives a store that nothing can be saved with, so only
  looking and planning is in it. A write goes through `saves`, in one transaction. That runs again only when
  all of it went back and the file was touched. Whatever a look says after the commit decides only what the
  caller is told and what comes next. The same goes for a row that is put into `queue.db`.
- **Nobody waits for ever for a file that is touched again and again.** After five tries the answer is `busy`.
- **A read waits for a write at most a second.** The version in the file and the one in memory differ while
  a write is between the two. When they still differ with no write under way, another program wrote there,
  and that is refused as well. So no read waits for ever, whatever the file says.
- **A write is answered after the file was looked at once more**, so nothing is said to be saved that is in
  a file without a name. The caller hears then that the change may have been made.
- `when_gone` tells the server once. The pages that follow get `restart` and ask for the snapshot.

What the machine is, main server or copy, is kept in memory. It is read again whenever `queue.db` was
asked to change it, **also when that failed**: a commit may be there although what came after it is not.

**How long something took** is not known from a clock that stands still while the computer sleeps.
`Clock::slept` says how long it slept.

**Where several are locked, the order is** the budget (`store`), the machine (`machine`), the day of the
interest (`looked`). Another order has two threads wait for each other.

## Temporary numbers

What is made while the main server is away has numbers from ranges of its own (R20 in
[`sync.md`](sync.md)). `renumber` puts the numbers that a file has for them in an input, for every
operation and every field, and says which ones it has none for. `temporary_numbers` says which ones an
input needs.

Which fields hold a number is read from the schemas of the registry. A field of the type `Named` is
the number of a record. For another field that takes a whole number of any size, `Numbered::in_field`
says what it is about, and `tests/numbers.rs` fails until it does. An amount is no whole number in a
schema, so it is never changed, however large.

## The data format

`DATA_FORMAT` in `src/copy.rs` is the number of what two machines of the owner send each other: the input
of each write, and the record of the log. `docs/data-format.json` has a hash for each part of it.
`tests/data_format.rs` fails when a part changes and the number does not, and names the part. Then:

1. Raise `DATA_FORMAT` by one.
2. Add the step that brings an input that waits from the number before to this one, at the end of
   `STEPS` in `src/formats.rs` ([R38](sync.md#two-versions-of-kanz)). Kanz does not build without it. It
   gets the name of the operation and its exact input, and gives back both. It answers nothing for an
   input that means nothing any more, and a person is told of that one. One that nothing changes for is
   given back as it is. A step that was in a release is never changed.
3. Make `CONVERTED` in `crates/kanz/tests/updated.rs` a change whose input the new step changes, in the words
   of the version before. `scripts/between-versions.sh` has it wait while two computers are updated. A
   change that the step leaves as it is says nothing of the step.
4. When a kind of record gets another name, have `read_touches` in `crates/kanz-store/src/touches.rs` read
   the old one too. It leaves out a kind that it does not know, and then nobody is told when a waiting
   change rests on something that others changed. `tests/formats.rs` fails for the queue of a release that
   has such a kind.
5. Run `KANZ_WRITE=1 cargo test -p kanz-commands --test data_format`. It writes the file only when the
   number is higher.

Another comment, another order and another name of a type need nothing.

Only the operation and the input go through the steps. The effect and the sentence in a row of the queue
stay as they were written, for a caller who asks again. So a new field of `Effect` needs a default, or
that caller gets an error.

**The test compares schemas, so there are changes it does not see.** They need a higher number too when
the other machine would read or refuse something else:

- another name that a field is read under too, with `serde(alias)`;
- a limit or a rule in code, such as the largest amount or which fields go together;
- what a text is read as, such as an amount, a name or a day, and a reader written by hand;
- a field whose schema is written by hand, with `schemars(with = …)` or `schemars(skip)`;
- what a write does with the same fields, and what `key`, `request`, `door` and `operation` mean.

## The samples

`sample/budget.json` is the sample budget as 640 operations, each at its day and time.
`sample::seed` runs them. A test holds the result against the figures of `docs/design/sample.json` and of its months, except those
of [#57](https://github.com/timscave/kanz/issues/57).

`sample::seed_large` makes the budget of the time limits, also by operations and the same every time:
five years, 30 000 transactions, 60 categories in 20 groups, 15 goals and three loans.
`tests/timing.rs` holds every read to 5 ms and every write to 10 ms on it.

## Random walks

`tests/lifecycles` walks at random through the five lifecycles the reference draws for a change, a
transaction, a reconcile, a goal and a loan. A sixth walk mixes every write with any input, valid or
not, and undo and redo.

- The transitions are read out of `docs/reference/flows.js`. One that is drawn and never taken fails
  the test, and so does one that is taken and not drawn. The few that this release does not have
  (what belongs to a phone, and conflicts) are listed in the walk with the reason.
- After each write: `check` finds nothing, a closed account is empty, no loan is overpaid, and a
  client that started once and applied every patch holds the same budget as the server. No change stands that
  was made to a record which an undo took away: [the undo asks first](store.md#undo).
- After each change: undo gives back every figure there was, and redo brings back every figure there
  was after it. Whole reads are compared. A refused undo or redo names what comes first, and doing
  that in turn gets there. Two refusals have no way on: interest that the budget added again by itself, and
  a [balancing change that is gone](store.md#undo), for an undo as for a redo. The walk looks in the log
  whether the second one is true, and that the undo offers no choice. One walk changes balancing transactions
  and changes them back before the balance is taken out, and goes on until an undo has met that end.
- After an undo of several that took out no balancing change, all are put back and undone again. The same
  changes go and the figures are the same. One walk moves transactions between new categories and makes
  balancing changes that are taken out again, since there the highest version is often not what was done last.
- Another walk stays on one transaction. It is given few values, so that they come back, and its changes are
  undone in any order, also with balancing changes. In the end the transaction is undone with all that was done
  to it, and every figure is as it was before.
- At its end the file is opened again, and another machine that has only its log builds the same file.
  Some walks start with a budget of 0.1.0 or 0.2.0.
- Another walk has somebody touch `kanz.db`. The budget is compared as soon as it is open again, and is
  the same to the last fact. What Kanz adds after that has to be [interest that was due](#by-itself), held
  against the rule. Two walks of it that failed are made every time.
- A walk that fails is made as short as it can be, then told call by call. Put its steps in
  `tests/operations.rs` with the fix. They can also be written in a test as they are printed, and be made every
  time: a step has the name of its operation, and `At` is a place in a list that is not known before.

`PROPTEST_CASES=1000 cargo test -p kanz-commands --test lifecycles` walks longer.

## Parity

Whatever a person can do in the app, an assistant can do over MCP and a script with `kanz`. So an
operation is at the three doors, `app`, `mcp` and `cli`, unless its definition says `not at`, with the
reason.

`docs/parity.json` lists every operation with its route, its kind and its doors. A test compares it
with the definitions, and each door has a test that compares its own list with them. After adding an
operation, write it again with `KANZ_WRITE=1 cargo test -p kanz-commands --test parity`.

The same test reads `ui/src`: the names of operations in it, every address under `/v1`, and whatever
asks a server outside `ui/src/store`. It fails when the page asks for something that has no tool or no
command, even with a reason. What may be in the app alone is a list in the test, and has one entry:
letting the assistant in.
