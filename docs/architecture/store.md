# The store

`crates/kanz-store`: the budget in one SQLite file, `kanz.db`, with the records, the kept totals and
the change log, and what belongs to the machine in another, `queue.db`. It knows nothing of HTTP or
of the words shown to a person: a change arrives with its sentence.

## One write

```
changes ──► a second Budget ── apply ──► proved ──► one SQLite transaction ──► the second is the budget
             (memory, 0.1 ms)                        records, totals, log
```

1. `based_on`: when a record the write touches changed after that version, it is refused with the
   changes that did it. A change elsewhere does not matter.
2. The transactions are compared with the file, the other records with the budget in memory. A
   change that does not find what it replaces is refused.
3. The balance identity is proved on the second budget. A write that breaks it never reaches the
   file.
4. The records, the totals that moved, the log and the new version are written in one transaction.
5. The second budget takes the place of the first. A reader that held the old one keeps it.

A dry run stops after step 3.

`Store::attempt` writes several changes in one transaction. When it fails, or nothing is to be kept,
the file, the memory and the next numbers are as they were. Only an `offline.db` does not get its numbers
back, since `queue.db` may have noted them by then (R20 in [`sync.md`](sync.md)).

## The file

- WAL and `synchronous = FULL`, in both files: a commit is on the disk before it is answered.
- The table `budget` has the identity, which every copy of the file keeps, and how often the main
  server was replaced. `kanz init` twice makes two budgets.
- Migrations are numbered SQL files, applied in one transaction. Before one runs, the file is backed
  up beside itself as `kanz.db.version-N`. A file of a later version is refused. One that was in a
  release is never edited. `tests/upgrade.rs` opens a budget made with each release, whose dump is in
  `tests/files/`.
- A backup from before a migration has nothing of the machine in it either. Whoever goes back to
  0.2.0 with `kanz.db.version-3` connects the apps again. What an older version of Kanz left in the
  data directory, such as its daily backups, is not touched and still has the hashes of the tokens.
- After a migration the `-wal` is moved into the file at once, so that what it deleted is in none of
  its pages.
- A migration that takes a field away takes it out of the log too, since the log is read into the
  records of today. What a change did to that field alone is then gone: the change stays in History,
  and undoing it changes nothing.
- A line of a transaction keeps its date, so that the transactions of a category in a month come
  from one index. The lines of a deleted transaction have none.
- `category_id` in a line is a category, 0 for Ready to assign, or nothing when it needs one.

## `queue.db`

`src/machine.rs`. It lies beside the budget with mode 0600, and has migrations of its own. The table
`machine` has one row: the name of the machine, whose budget is here, the count, and a `history` that
is another text each time the budget here is replaced by another history. `connections` and
`admin_log` were in the budget file up to 0.2.0. The functions of `src/connections.rs` are the only
way to them. Why it is so is in [syncing](sync.md#the-files).

`open_here` is the way to the budget of this machine, and `open_to_replace` the one of a restored
backup. Both make `queue.db` first, with what a file of 0.2.0 has of the machine, and only then
migrate the budget. When someone went back to 0.2.0, they take what is new there into the `queue.db`
that is there: [syncing](sync.md#what-kanzdb-has-for-syncing) says how. `Store::open` is for a file by itself, such as a backup.

**A budget is replaced** by writing the new one whole as `kanz.new.db`. One transaction in `queue.db`
then decides it, the old file gets a second name in `backups/`, and the new one is renamed over it.
Whoever opens the budget next finishes one that was cut after the decision, and removes the new file
of one that was cut before. A damaged file is kept as it is, with its `-wal`.

**Whether the file is still the one that was opened** is in `src/place.rs`. `Place::look` compares what the
disk says with what the store left there.

- **A commit writes to `kanz.db-wal` alone.** Only putting that log into `kanz.db` writes there, and that is
  done in `Place::puts_in`, after a look. So nothing else has to be let through, and a file that somebody
  copies there in the middle of a commit is noticed.
- Two hooks of the connection do this, whoever writes with it and however many writes go together. The
  commit hook looks, and refuses a commit when the file is not as it was left. The hook of the log comes
  after each commit. It notes the log, and has it put into the file from 1000 pages on. SQLite does that by
  itself otherwise, and looks at nothing. While somebody reads, a part of the log stays, and the next
  commit tries again.
- **The last changes are put into the file within 2 seconds**, by `Store::puts_the_log_in`. The server calls
  it with the look that it takes every 2 seconds. A write does not do it, since it would take longer then.
  SQLite begins the log anew with the next commit after that, and waits for the disk once more for it. So
  `Store::begins_the_log` does that right away, with a commit that changes nothing. A change waits as often as
  it did before.
- `Store::leave` is asked when the file is not as it was left. `close` and dropping the store ask it too. A
  file that lost its name is let go of, and what was open is kept in `backups/`. A file that was written is
  read first, to see which budget is in it.
- When `kanz.db` is a symbolic link, SQLite has the log beside the file it leads to. That name is taken once,
  when the file is opened. When only the link changes, the old file is whole where it is and keeps its log.
- Only the disk is asked: a file that is opened beside SQLite and closed ends the locks that SQLite has on
  it. The log has none, so it may be read here.

**A file that was only touched is opened again**, and nobody is told. A program changed its date, or wrote
the same budget into it. The same goes when the disk did not answer after Kanz wrote to it itself, so that
nobody knows how the file was left.

- **It is compared once it is at rest**: nobody wrote to it or to the log for 0.3 seconds. That is waited for
  2 seconds at most, and then whoever looks next waits again. A connection of its own reads it, which writes
  nothing. While it reads, the log has a second name, `kanz.db-wal.held-1`: SQLite removes the log beside an
  empty file as soon as somebody reads that.
- **The same budget** is the same identity, count and version, the same facts, and a file that adds up.
  `check` compares the facts with the same function, `differences`. What was last used with each title is no
  fact: memory remembers a title that an undo took away, and the file does not.
- **It is opened as a start does it**, by a new connection that puts the log into it. The one from before may
  remember pages that are somewhere else by now. `Place::touches` counts this. A read or a write that met it
  is done again: see [`commands.md`](commands.md#a-file-that-somebody-put-there).
- **An older file of the same budget is another file.** Kanz's log has what that one lacks, so the two
  together often have the very budget that is open. So the file is also read alone, as if it had no log. Each
  time the log was put into it, the store notes what it has alone: the identity, the count, and the last
  version with its stamp. A file that was only touched still has that. A whole budget with less, or another one,
  was put there by somebody, whatever it was made with: `cp`, `.backup` of SQLite, `kanz backups make`, or a
  backup of the whole folder. One with more may be the own file, since another program can put a part of the log
  into it. Then what the two are together decides, and the log stays until that shows another budget.
- **How the file is after the log was put in is noted only when it has just that**, read alone, and was the same
  before and after the read. Somebody may write over it right then. The note from before stays otherwise, and
  the next look compares the file.
- **A backup from after the last change** has all of the budget too, and Kanz goes on with it. One that was
  never opened says in its header that it has no log. SQLite cannot change that while the file is open here, so
  such a file is another one. It has everything, and the next start uses it.
- **What cannot be told:** a copy of `kanz.db` alone that has the very bytes that the file has now. It lacks
  only what is in the log, which is what was changed in the last 2 seconds. When it is copied back within
  them, the budget goes on with these changes. Such a copy of `kanz.db` without its log is no backup:
  `kanz backups make` makes one.

**What becomes of the log** is decided in one place, `Place::settles_the_log`. SQLite puts a log into whatever
file it is beside, so it may not stay beside a file that it is not of. And it may have changes that are
nowhere else, so it is never gone without a word.

| What is known of the file | No log, or no commit in it | Kanz's own log | Somebody else's | It cannot be told |
|---|---|---|---|---|
| Gone or another one, and all of the budget is kept | nothing to do | removed | stays | moved, and told |
| Gone or another one, and the budget could not be kept | nothing to do | moved, and told | stays | moved, and told |
| Only the link to it changed | nothing to do | stays | stays | stays |
| Written, with the same budget | opened again | put into the file, which is opened again | nothing is compared: see the next row | nothing is compared: see the last two |
| Written, with another budget or damaged for certain | nothing to do | moved, and told | stays | moved, and told |
| Written, and it cannot be read now | stays | stays | stays | stays, and it is looked at again |

- **A log is known by its last commit**: the two numbers that SQLite draws for each log, how many pages it has
  up to there, and the sum over all of them. Its time and its length say less. A commit that failed half way
  changes them, and `cp` of an earlier copy may not. A log with the next numbers was begun again by Kanz. The
  last commit is noted by the hook of the log.
- **At the start the log is put into `kanz.db` before anything is served.** After a crash it has changes that
  were answered as saved before. Somebody who reads can keep a part of it there, so what is in it then is
  noted as Kanz's own too.
- *Moved* is to `backups/replaced-<day>-<seconds>.db-wal`. When that folder cannot be written to, it is
  `replaced-<day>.db-wal` beside the budget, a name that SQLite does not look for. When that fails as well the
  log stays where it is, and that is told.
- *Cannot be told*: it is no log, or it cannot be read. With one that is no log, or somebody else's, nothing
  is compared. SQLite would read it by what it remembers of its own. With one that cannot be read, only an
  older file says by itself that it is another one.
- *Kept* is compared too. Somebody may write over the file before it loses its name. What is still open is then
  read without the map, since the file may be shorter now, and it is not told as the budget. It stays in
  `backups/` all the same, since that file is nowhere else.
- When Kanz was ended while the log had only its second name, `kanz.db-wal.held-1`, the next start moves it to
  `backups/` too, and writes that into the admin log.
- When somebody removed the log, SQLite still has it. Then all of the budget is kept in `backups/`, if it can
  still be read from there.

**Writes that go together** are in `src/together.rs`: all of them or none, and one within another is a part
of it. The outermost goes back with `ROLLBACK`. Going back with `RELEASE`, as for one within another, is a
commit for SQLite. It can be refused, and then SQLite takes the next write for a part of what was given up.

**A budget file is read with `open_reader`, never with a connection of your own.** After a cut in the
middle of a write SQLite refuses to read it, and `open_reader` takes that write back first:
[syncing](sync.md#the-files) has every case. A file that takes the place of another one does it with
`take_the_place`, or what is left beside the old one gets into it.

**On a copy** the same transaction writes which main server it follows. `Machine::follow` does that when
the budget stays as it is, and `Machine::leave` ends it. `Machine::comes_to` notes the last version and
its stamp before `kanz.db` gets it, so it is known when `kanz.db` is lost. What the main server said is
noted only with the name of the join it was asked for, `Machine::joined`. With another one it is
`StoreError::NotFollowed`, and nothing is written. `open_here` makes no empty
budget on a copy whose own is gone: it gives the machine without one. `keep_a_copy` puts `queue.db`
beside a budget that is replaced by another one, without the tokens for other machines.

**After an update** `Machine::bring_to`, in `src/formats.rs`, brings the changes of the queue to the data
format of this version, in one transaction and after a copy of the file:
[R38](sync.md#two-versions-of-kanz). What a step does is in
[`kanz-commands`](commands.md#the-data-format).

**The queue** is in `src/queue.rs`: the rows of `queue` and the states they go through. A row stays for good,
so its key does. It has no words for a person. `Debug` of a row leaves the input out, since it is private.

**What depends on what** is in `src/touches.rs` and `src/conflicts.rs`. A `Touch` says what a change does to a
record, to an assigned amount, or to the transactions of an account. `set_aside` takes a change out of the
budget with all that depends on it, `keep` puts it at the end of the queue again, `leave_out` drops it, and
`counts_as` ends the one that made a category which somebody else made too
([R28 to R31](sync.md#conflicts)). Each is one transaction. The store does not know what an input means, so
whoever calls says which temporary numbers it has. `src/log.rs` finds what was done to something since a
version.

**`offline.db`** is in `src/offline.rs`. `Store::go_offline` copies the budget with what is in its log, and gives a
`Store` for the copy that nobody waits for: it is not brought to the disk, since no change is only in it. It asks
for the room first, and an older one goes only once all of `kanz.db` could be read. `leave_offline` decides
about one that nobody has open any more: it reads all of `kanz.db` with `can_be_read`, the pages and what a
start needs of them, and removes the `offline.db` or keeps it as `offline-<day>-<seconds>.db`, the last whole
budget of this computer (R2). A start and `Machine::replace` do that too, before anything takes the place of the budget. `last_whole` finds it again, for a person.

What is made in an `offline.db` gets numbers from ranges of its own. `src/numbers.rs` has these, and
`Machine::given`, `give_to_a_file` and `queue_with` note in `queue.db` which ones each change had. When the
main server has saved a change, `is_over` pairs them with the real ones, and `real` finds those. Before
numbers are noted, `Store::given_until` says that they are given, so nothing else in the file gets them.

## The change log

| Table | Holds |
|---|---|
| `changes` | one line of History: when, which operation, what it did in words, whether it is applied |
| `applications` | each time a change was done, undone or redone. Its number is the budget's version. It has a random stamp, when and on which day it was made, and what was asked |
| `application_rows` | each record it touched, before and after |

Nothing is ever removed from the log. Replaying it from the start gives the budget: `kanz check` does
that and compares every record and every total, works out the months once more from the transactions
alone, and checks the two sides of each transfer. It names each version that could not be sent to
another machine because it cannot be read.

`src/whole.rs` has one application with everything that is kept of it, as another machine gets it.
`whole_after` reads them a page at a time, and `Store::accept` writes the next one with the numbers, the
stamp and the texts it has. It refuses a version that is not the next, a record that is not as the
application found it, and a budget that does not add up. `Store::accept_all` writes several in one
transaction, each in a savepoint of its own, and stops before the first that does not fit. **What is in `Logged` belongs to the data
format,** as every record does: see [the operations](commands.md#the-data-format).

`src/sending.rs` makes the file that another machine gets, and `src/room.rs` asks whether the disk has
room.

## Undo

- It is **per field**. A category that was renamed and then given a note gets its old name back and
  keeps the note.
- Amounts assigned go back by their **difference**: undoing "Assigned 300" when 450 is assigned now
  leaves 150.
- When a later change replaced the same field, or uses a record this one made, the undo is refused
  with those changes, and the caller chooses. A later change that gave the old value back is one of
  them: a transaction that was deleted and restored would be deleted again when both are undone, the
  delete first.
- **The log says whether a later change stands on a record. How the record looks does not.** Two later
  changes can cancel each other out: a transaction of 80.00 gets 90.00 and then 80.00 again. It looks as it
  did when it was added, but an undo of the change that added it asks, and names both. A change stands when it
  is applied, or undone with a balancing change. Only a field that both changes replaced counts, and a change
  that made a record or took it away replaced all of its fields. The change that made a record comes before
  every other change to it, also when it was put back after them.
- What uses a record is looked for as it is now. A category that has nothing in it any more goes without a
  question, also when a transaction was in it for a while.
- The caller has these choices:
  - **undo those too**: each is an application of its own, the one that was done last first. The order is
    that of the versions, and a redo counts as doing it again. A balancing change, and taking it out again,
    do not: the change is as old as it was. Undoing them can bring
    back a record that leans on this change and is older than it, such as a transaction that was in
    a category before the category was put back. The change that made that record goes too. When one of
    them needs a record that an undo took away, no order helps: the undo is refused with the change to
    redo first. A record that a change took away, such as a category that was deleted, comes back when
    that change is undone with the others, so the undo looks for an order that works;
  - **a balancing change**: new transactions take back the money, dated the day they are made, and
    everything after stays. It is the undo of the change, so Redo takes them out again. It exists
    only for changes that moved money in transactions or assigned it. It is a transaction of its own, and makes
    the account right at the moment it is made. A later change does not alter it or take it away, so the
    account can be unequal again. In the example above, when the edit to 90.00 was undone with a balancing
    change before the edit back to 80.00, a second one for the transaction itself leaves the account 10.00
    too high. "Undo those too" takes out the balancing changes of the changes that go, and undoes what was
    done to their transactions since;
  - **keep it**.
- An account cannot be left with money when it is closed, nor a loan with more paid than was owed
  (`Budget::unfit`). The closing, or the payments since, are then what the undo depends on.
- When a balancing change uses a record that has to go, it is taken out and its change is undone the
  usual way.
- **Redo** is the inverse of the undo, by the same rules, but has no choice, and it goes by how the record
  looks. When a later change is in the way, or an undo needs a record whose own change was undone since, it
  is refused with those changes: the first is the one to undo or redo first.
- **What is in the way** is a change that stands another way than it did when the one to redo was undone, and
  that touched what blocks it. There are three ways to stand: applied, undone, and undone with a balancing
  change. The last one leaves the records of the change and takes its money back. So for a record it counts
  as applied, and for the money in an account as undone. When the change had a balancing change then and is
  applied now, the refusal asks for another one.
- **A balancing change that was taken out is gone for good.** The next one for the same change has other
  transactions. A later change that touched the ones that are gone cannot be put back or taken back. A
  transaction that was changed and changed back looks as it was made, so the redo that takes the balance out
  does not ask about the two changes, and both still stand.
  - Its undo and its redo are refused with the change that the balance was for. This comes before any
    question: there are no later changes to choose about, and a balancing change would take back money that
    went with the transaction.
  - When such a change has to go with another one, the undo of that one is refused with both.
  - Such a change can have a balancing change of its own. Its redo is refused too, since no undo could give
    that balance again. Its transactions stay, and can be deleted like any other.
  - It is not in the way of what needs room in an account or on a loan. Only the change that the balance was
    for is.

## Tests

`tests/store.rs`: any sequence of changes undone in reverse gives the first state and redone gives
the last, any single one can be undone with those that lean on it, and `check` agrees after each.
`tests/common` builds a budget again from its log alone and compares every row of every table with the
file that is sent. The random walks here and in `kanz-commands` end with it, also those that start with
a budget of 0.1.0 or 0.2.0.
`tests/machine.rs`: what moves to `queue.db`, what no budget file has, and a file that takes the place
of another. `crates/kanz/tests/update.rs` ends the program at every step of the first command after
an update, after going back to 0.2.0 and of a restored backup (`src/step.rs`, in debug builds only), kills it at other moments,
and looks for every app and every line after whatever comes next. `tests/files/faults.c` has single
reads fail there, and the disk full from any write on.
`tests/formats.rs`: a queue in a format that is made up, what cannot be brought along, and a failure in
the middle.
`tests/place.rs`: another file in the place of one that is open, moved there, copied over it and removed,
also behind a symbolic link and after a write that failed. It goes through every pair of the table, and
opens what is there afterwards. What happens in the middle of a commit is tried in `src/place.rs`.
`lifecycles` in `kanz-commands` touches the file at any moment of a random walk.
`tests/timing.rs`: five years and 30 000 transactions within the time budgets of the plan.
