# The store

`crates/kanz-store`: one SQLite file with the records, the kept totals and the change log. It knows
nothing of HTTP or of the words shown to a person: a change arrives with its sentence.

## One write

```
changes ──► copy of the Budget ── apply ──► proved ──► one SQLite transaction ──► the copy is the budget
             (memory, 0.1 ms)                          records, totals, log
```

1. `based_on`: when a record the write touches changed after that version, it is refused with the
   changes that did it. A change elsewhere does not matter.
2. The transactions are compared with the file, the other records with the budget in memory. A
   change that does not find what it replaces is refused.
3. The balance identity is proved on the copy. A write that breaks it never reaches the file.
4. The records, the totals that moved, the log and the new version are written in one transaction.
5. The copy takes the place of the budget. A reader that held the old one keeps it.

A dry run stops after step 3.

## The file

- WAL and `synchronous = NORMAL`: a commit survives a crash of the program at once, and a power cut
  once SQLite has moved the log into the file.
- Migrations are numbered SQL files, applied in one transaction. Before one runs, the file is copied
  beside itself as `kanz.db.version-N`. A file of a later version is refused. One that was in a
  release is never edited. `tests/upgrade.rs` opens a budget made with each release, whose dump is in
  `tests/files/`.
- A migration that takes a field away takes it out of the log too, since the log is read into the
  records of today. What a change did to that field alone is then gone: the change stays in History,
  and undoing it changes nothing.
- A line of a transaction keeps its date, so that the transactions of a category in a month come
  from one index. The lines of a deleted transaction have none.
- `category_id` in a line is a category, 0 for Ready to assign, or nothing when it needs one.

## The change log

| Table | Holds |
|---|---|
| `changes` | one line of History: when, which operation, what it did in words, whether it is applied |
| `applications` | each time a change was done, undone or redone. Its number is the budget's version |
| `application_rows` | each record it touched, before and after |

Nothing is ever removed from the log. Replaying it from the start gives the budget: `kanz check` does
that and compares every record and every total, works out the months once more from the transactions
alone, and checks the two sides of each transfer.

## Undo

- It is **per field**. A category that was renamed and then given a note gets its old name back and
  keeps the note.
- Amounts assigned go back by their **difference**: undoing "Assigned 300" when 450 is assigned now
  leaves 150.
- A payee made by the change stays when other transactions use it.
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
`tests/timing.rs`: five years and 30 000 transactions within the time budgets of the plan.
