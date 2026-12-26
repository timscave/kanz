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
  delete first. The choices:
  - **undo those too**: each is an application of its own, the newest first. Undoing them can bring
    back a record that leans on this change and is older than it, such as a transaction that was in
    a category before the category was put back. The change that made that record goes too;
  - **a balancing change**: new transactions take back the money, dated the day they are made, and
    everything after stays. It is the undo of the change, so Redo takes them out again. It exists
    only for changes that moved money in transactions or assigned it;
  - **keep it**.
- An account cannot be left with money when it is closed, nor a loan with more paid than was owed
  (`Budget::unfit`). The closing, or the payments since, are then what the undo depends on.
- When a balancing change uses a record that has to go, it is taken out and its change is undone the
  usual way.
- **Redo** is the inverse of the undo, by the same rules, but has no choice. When a later change is
  in the way, or an undo needs a record whose own change was undone since, it is refused with those
  changes: the first is the one to undo or redo first.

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
`tests/timing.rs`: five years and 30 000 transactions within the time budgets of the plan.
