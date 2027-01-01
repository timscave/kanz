# Syncing

One machine has the budget. It is the **main server**, and it decides. Another machine has a
**copy**: the whole budget with its History, and a **queue** of the changes that the main server has
not saved yet. The app, the assistant and the command line on each machine talk to the server of
that machine only. The two servers talk to each other.

The decisions are D16 to D23 in [`../plan.md`](../plan.md). Every rule here has a number, and a test
that holds a rule names it.

This is the design. A part exists once its issue is closed, and the pull request that builds it
corrects this file where the code turned out otherwise.

| Part | Issues |
|---|---|
| Identity, stamps, `queue.db`, writes that are on the disk | [#110](https://github.com/timscave/kanz/issues/110) |
| The network address, devices | [#111](https://github.com/timscave/kanz/issues/111) |
| The service | [#113](https://github.com/timscave/kanz/issues/113) |
| hello, the file, the log, the data format | [#114](https://github.com/timscave/kanz/issues/114) |
| Temporary numbers, the day of a change | [#115](https://github.com/timscave/kanz/issues/115) |
| The copy and its states | [#116](https://github.com/timscave/kanz/issues/116) |
| The queue | [#117](https://github.com/timscave/kanz/issues/117), and [#120](https://github.com/timscave/kanz/issues/120) for updates |
| Working offline | [#119](https://github.com/timscave/kanz/issues/119), on the swap of [#108](https://github.com/timscave/kanz/issues/108), and [#130](https://github.com/timscave/kanz/issues/130) for open forms |
| Sending the queue, conflicts | [#122](https://github.com/timscave/kanz/issues/122) |
| Replacing the main server | [#125](https://github.com/timscave/kanz/issues/125), [#126](https://github.com/timscave/kanz/issues/126) |
| The tests of all of it | [#118](https://github.com/timscave/kanz/issues/118), [#123](https://github.com/timscave/kanz/issues/123) |

## The parts

```
 a copy                                                  the main server

 app, assistant, command line                            app, assistant, command line
              │ local address                                         │ local address
          kanz serve                                              kanz serve
              │                                                       │ network address
              ├── kanz.db    ◄──────── the log ───────────────────────┤
              ├── queue.db   ───────── one change at a time ─────────►├── kanz.db, backups/
              └── offline.db                                          └── queue.db
```

A machine is a copy when its `queue.db` has the address of a main server. Every other machine is a
main server, also one that never heard of syncing.

## The files

| File | What is in it | Who writes it | When it is lost |
|---|---|---|---|
| `kanz.db` | The budget and its History, and nothing about the machine | On a main server the ordinary code. On a copy only the log and the download | A copy downloads it again. A main server needs a backup |
| `queue.db` | What belongs to this machine: its name, its connected apps and devices, the admin log, the main server it follows with the token for it, the queue, the conflicts and the temporary numbers. Every machine has one. Mode 0600 | The server of this machine | The changes that were not sent are lost. The machine gets a new name, and is connected again like a new one |
| `offline.db` | `kanz.db` with the queued changes made on it. Only a copy has one, and only while changes wait | The ordinary code of the budget | It is made again |
| `offline-<day>-<seconds>.db` | The last whole budget of a copy whose `kanz.db` was lost: its `offline.db`, kept under this name (R2) | Nobody | A person may remove it |

- **R1.** On a copy only the log and a download write `kanz.db`, and an update of Kanz that migrates
  it. No temporary number is ever in it. The replacement count of a copy is the one in `queue.db`.
- **R2.** `offline.db` is never trusted: it is made again from `kanz.db` and the queue at each
  start. No change is only in `offline.db`. Each change is compared and planned again then, as before
  it is sent (R25), and set aside when it does not fit any more.
  - What is in it depends on `kanz.db`, on the queue and on the day, and on nothing else. So it is the same
    whenever it is made, with the same numbers (R20), and only its versions are new.
  - A change that has nothing left to do then is only left out of the file. It stays in the queue and is
    decided when it is sent (R27), since the one before it that did the same can still be refused. Until
    then it is counted in `queued`, and it is in no figure and not in History. Nobody is told of it by
    itself: the budget is as its maker wanted it, and there is nothing to choose.
  - One rule says what a copy serves: `offline.db` as soon as something waits, and `kanz.db` otherwise. It
    goes for a start, also of a single `kanz` command, for a budget that was replaced, and for each move to
    `offline` and to `needs_attention`. When the file cannot be made, `kanz.db` is served, and the state
    says why.
  - **It goes only once all of `kanz.db` could be read.** When that one is damaged or gone, the `offline.db`
    is the last whole budget on this computer, and the main server may never answer again. So a start, a
    download and a budget that takes the place of this one read `kanz.db` first: each page, and then all that a
    start reads. SQLite finds nothing wrong with a page where one letter went bad, and Kanz cannot start with
    it. Whoever asks whether a budget is lost gets this one answer (R4). When it is lost they give the
    `offline.db` the name `offline-<day>-<seconds>.db`, in the same folder. Its log is in it and it is on the
    disk before that, since a name can change at once and two cannot. No later start, connect or restore
    touches the file with that name. It has temporary numbers, so it is no backup: it is in no list of them,
    and `restore` refuses it (R5). An `offline.db` with damaged pages is removed. Only its pages count: after an
    update it still has the format of the version before.
  - When this fails, as on a full disk, the `offline.db` stays where it is and the next start looks again. So
    it does when the disk gives no answer for `kanz.db`, which says nothing of what is in that file.
  - Where another `offline.db` is made while there is one, all of `kanz.db` is read first too. One that lacks
    a change (R12) is served for as long as `kanz.db` is lost, since no better one can be made. A new change
    is refused then: it would be planned without the one before it (R47).
  - *What is not held.* Nobody waits until `offline.db` is on the disk. So a power cut can take what was
    written to it last, and when `kanz.db` is lost by then too, nothing whole is left.
- **R3. What belongs to the machine stays on the machine.** Its tokens and the address of its main
  server are in `queue.db` and nowhere else. No budget file, backup or download has one of them, so
  none can arrive with a file. Its name is there too, and a budget file has it in one place only: as
  the first part of the keys in `applications` (R7). A machine reads its own name from `queue.db`
  and never from a budget file, so one that gets a file full of the keys of another machine keeps
  its own name. A copy of `queue.db` has all of them, so each one gets mode 0600, which `VACUUM
  INTO` does not give it. The server looks a token up in `queue.db`, whichever budget is served and
  whatever the machine is. What a crash leaves of such a copy still has the token of the main
  server, so the next start removes it. A migration of `queue.db` makes no copy of it before. The
  copy that is made before the queue gets another data format (R38) has no token of a main server
  and no hash of one of an app. So a swap, a restored backup or a change of role lets nobody in and
  shuts nobody out, an app that is connected while offline stays connected, and one that is revoked
  never works again on that machine.
- **R4. `kanz.db` is replaced while nothing is served.** One way for a download, a join and a
  restored backup:
  1. The new file is written whole beside the old one as `kanz.new.db`. It passes `check`, and is on
     the disk before the next step. One that comes from the main server is `kanz.db.coming` until it is
     whole and checked, and gets the other name in step 3. So `kanz.new.db` is never a part of a budget.
  2. The streams end. The requests that have a file finish, and every later one waits, reads too.
     This is `Api::replace`: see [the server](server.md#replacing-the-file).
  3. The old file is closed, so its `-wal` is in it and gone. A `-wal` that stays would be taken for
     one of the new file.
  4. One transaction in `queue.db` says that `kanz.new.db` is to take the place of `kanz.db`, with
     all that this changes in the queue. **From here on it is done.**
  5. The old file gets a second name in `backups/replaced-<day>-<seconds>.db`, with a `-wal` that is
     left of a damaged one and a `-journal` that could not be taken back, and `kanz.new.db` is renamed over it.
     There is a `kanz.db` at every moment. Then `queue.db` says that it is finished. When
     `kanz.new.db` is gone already, this is all that is left to do. When it cannot be done, such as
     on a full disk, the answer says that it is decided. A server that runs finishes it as soon as it can,
     and so does the next start.
  6. The new file is opened and served, or an `offline.db` that is made from it when changes wait.
     The requests go on.

  After a crash before 4 everything is as it was, and `kanz.new.db` is deleted. After it, whoever
  takes the lock next does 5 before anything else: the server, and also `export`, `check`, `promote`
  and `backups`.
- **A write that was cut in the middle of the file is taken back by whoever comes first.** Closing and
  opening `kanz.db` changes a page of it, and SQLite has what was there in `kanz.db-journal` meanwhile.
  After a kill or a power cut in that moment it gives nobody the file to read before somebody opened it to
  write. So every way to a budget file looks for a `-journal` first and opens the file to write when there
  is one, also a way that only reads: `check`, `export` and a backup that is restored.

  | What is there | What the next start does |
  |---|---|
  | `kanz.db-journal`, begun and not on the disk yet | `kanz.db` was not touched. It is read as it is |
  | `kanz.db-journal`, whole | `kanz.db` may be half of something. It becomes what it was before the write |
  | The same, in a folder where nobody may write | It is refused with the reason, and nothing is changed |
  | `kanz.db-journal`, and `kanz.db` is gone | It is removed. SQLite would put it into the next `kanz.db` |
  | The same beside a backup | It is taken back as the backup is read, or before a new one takes its place |

- `offline.db` is made again in such a pause too, when one is served. No row can come in between,
  and the file has one name.
- A file from another machine or from `backups/` has to pass `check`. `offline.db` does not: the
  server has just made it of its own `kanz.db`, and nobody trusts it (R2). The first change offline
  waits for this file. On the large sample copying it takes 56 ms and opening it as the budget about
  150 ms, and `check` would add 360 ms.
- A `kanz.db` that is missing or cannot be read on a copy is downloaded again, whichever part of it is
  damaged (R2 has what is read): a copy starts without it. A main server says what is wrong and does not
  start, since nobody else has its budget. Until the file is here the server of a copy
  answers 503 with the code `no_budget`, and takes no change, since nothing could be checked or
  shown. The queue stays, and whoever asks again for a change that is in it is answered (R12). A file of
  another budget that somebody put there counts as missing. A read that failed does not, since the file
  may be whole.
- **A person hears of a lost `kanz.db`,** from when it is noticed until another one takes its place. `text` and
  `next` of `get_sync` say it, `damage` in `get_status`, and the refusal of whatever needs the budget. They
  say that the changes that wait are safe, that a new file comes by itself, and where a whole budget is kept
  (R2). The words are made at one place, `Commands::lost`. Nobody has to do anything for it, so it is no
  `needs_attention`. The copy does not go on from the kept file by itself:
  [#214](https://github.com/timscave/kanz/issues/214) is about that.
- **While it is served, `kanz.db` is of the server that has it open.** Somebody can still put another
  file there with `mv` or `cp`, or remove it. SQLite does not notice: what it writes after a `mv` goes into
  a file that nobody finds again, and after a `cp` its log is put into the file that was copied there and
  damages it.
  - *How it is noticed.* The disk says which file has the name, when it was last written, and how long it
    is. That is compared with what Kanz left there: before and after every read, before every commit,
    before a write is answered, and every 2 seconds when nobody asks for anything. A look takes about a
    microsecond.
  - *A file that was only touched is the same budget.* A program changed its date, or wrote the same into
    it. It is compared, which takes about half a second, and Kanz goes on. Whoever asks meanwhile waits.
    Nobody is told, and a copy does not get its budget again for it.
  - *An older file of the same budget is another file*, also when it lacks nothing but what is in Kanz's log.
    It is known by its last version, which is older than the one that Kanz left in the file.
  - *Nothing is written there any more* otherwise. A write that was about to be saved is refused. The file
    that somebody put there stays as it is, also when Kanz stops: `kanz.db-wal` is taken away from it first.
  - *What was open is kept.* When the file has lost its name, the budget goes to
    `backups/replaced-<day>-<seconds>.db` with all its changes. After a `cp` it is written over and nothing
    of it is left but the end of its log, which goes there as `….db-wal`. The answer says where each of them
    is, and so does the admin log, on a copy too. [The store](store.md) has what becomes of the log in each
    case.
  - *While it cannot be compared nothing is given up*: somebody still writes to it, or the disk does not
    answer. A main server says so, and looks again at each request and every 2 seconds. A copy gets its budget
    again.
  - *What is saved is saved.* A change is refused only when nothing of it is in the log. When nobody can tell
    right after the commit whose the file is, its caller is told that it is saved: either the log gets into the
    file, or it goes to `backups/` and that is told. When the budget is let go of right after the commit,
    the answer is `no_budget`, and says that the change may have been made and to look for it first. A change
    is never made a second time here, with a key or without.
  - *A copy* counts the file as missing and gets the budget again with no new start, also when the main
    server has nothing new. What somebody put there is kept in `backups/`, as in step 5. `get_sync` answers
    the whole time. A change that meets it waits, as with a damaged file below.
  - *A main server* has nobody to ask, and nobody can know whether the file was meant. So it does not open
    it. Whatever needs the budget gets 503 with the code `no_budget`, what happened and what to do, until
    Kanz starts again. A copy of it is `offline` meanwhile. `kanz backups restore` is the way that also
    raises the count, so that the copies take the older budget (R42).
  - *What is not noticed.* **To copy a file over `kanz.db` while Kanz runs is not safe.** `kanz backups restore`
    is the way, or to stop Kanz first. Kanz notices it in most cases and keeps what it had, and these are left.
    A commit is written to `kanz.db-wal`. That is put into `kanz.db` within 2 seconds, or once it has 1000
    pages, right after a look. Kanz then writes its pages over a `cp` that comes in that moment. The file can be
    damaged by that. Mostly it is noticed, and the log is in `backups/`. When it is not, the changes that were
    saved before can be missing, with no word. SQLite waits for the log on the disk between the look and the
    first page. So it is a few milliseconds each time, and up to 2 seconds were measured on a busy disk. It
    is so once more when Kanz stops. An older file that comes right after that is
    known by its version. A `cp` makes the file empty first. A read in that very moment ends the program with
    SIGBUS, since the file is mapped, and a `kanz.db-wal` that is left then is of another file.
    An older file with the very bytes that `kanz.db` has now cannot be told from a touch. It lacks only what
    was changed in the last 2 seconds, and the budget goes on with that, with no word. And a `cp` that stands
    still for longer than 0.3 seconds is judged by what it has written by then.
  - *An `offline.db`* is looked at in the same way, and is never compared or kept: nothing is only in it.
    Whatever somebody does to it, a touch too, it is made again of `kanz.db` and the queue. Only while `kanz.db`
    is lost it goes on after a touch, since it is the last whole budget then. Whoever comes upon
    it before that gets an error, and a change is queued. `kanz.db` is looked after under it all the time.
- **A `kanz.db` that is damaged while it is served** comes again on a copy in the same way. All of the file
  is read to find out, once and after a read of the budget failed. On the large sample that takes about
  100 ms. A disk that loses something says so nowhere, so it is noticed after the first read that fails. A
  main server says what is wrong with each answer.
  - *Whose fault it is.* A change of the log that cannot be written says nothing about the main server
    while the file here is damaged, or does not pass `check` by itself. Then the file is downloaded
    again, also when it came a moment ago. `damaged` is said only of what came from the main server.
  - *A disk that damages every file.* The main server makes the whole budget for each one that asks. So
    a copy asks by itself once in 24 hours. When the file is lost once more within them, the state is
    `unable`, and it stays so until a person says `sync_now` or connects it again, or until the next
    start.
  - *A change that meets it.* With a key it waits like any other that has its turn, and is checked and
    queued on the file that comes. Without one it is refused with what the disk said: something may have
    been written before that, and nobody could tell a second try from a second change. While an
    `offline.db` is served, which is another file, changes go on with a key as well as without.
- **R5. Only a confirmed budget is backed up.** The backup of the day is made by a main server, of
  its `kanz.db`, and by no copy. One that is asked for on a copy is of its `kanz.db`, also while
  `offline.db` is served. `offline.db` and `queue.db` never go to `backups/` under the name of a
  budget, and neither does an `offline.db` that is kept (R2). `kanz backups restore` refuses a file that has a temporary number in it. It is refused on
  a copy, and on a main server that was replaced (R41): a backup is restored on the main server.

### What `kanz.db` has for syncing

Migration `0004` adds these on every machine, and drops `connections` and `admin_log`.

```sql
CREATE TABLE budget (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    -- Random, made once. A copy of the file keeps it.
    identity TEXT NOT NULL,
    -- How many times the main server was replaced. A file that is brought to another machine brings
    -- its count.
    replaced INTEGER NOT NULL
) STRICT;

-- In `applications`:
--   stamp   TEXT NOT NULL   random, given when the main server saves it
--   made_at INTEGER         when the person made it, if another device said so. Nothing for what was
--                           saved as it was made: that is `at`, which stays the moment it was saved
--   made_on TEXT            the day it was then, where it was made
--   input   TEXT            what was asked, exact (R18). Nothing for what the budget does itself,
--                           and for what is older than this migration
--   format  INTEGER         the data format of `input` (R36)
```

The formats of R36 begin at 1. An `input` with the `format` 0 is what the caller wrote, names and
all: a version of Kanz between two releases wrote those. Every machine keeps exact ones, a main server
for what is changed on it too.

What is in the file already gets `version || '-' || at` as its stamp, so that two files of one
budget that are migrated apart still agree.

Whoever opens the `kanz.db` of this machine first makes `queue.db` before `0004` runs: the server,
`migrate`, `init`, and `backups restore` from the file that is there, if it can be read. The
connected apps and the admin log of `kanz.db` go into it, in one transaction with the row in
`machine`. A `queue.db` without its row in `machine` counts as not made. A crash between the two
loses nothing: whoever comes next finds `queue.db` and goes on with `0004`. The backup
`kanz.db.version-3` that is made before `0004` has no apps and no admin log (R3). Right after `0004`
the `-wal` is moved into the file, since the hashes of the tokens are in its pages until then. When
somebody else reads the file, that is waited for half a second. Kanz goes on without it then, and it
is done when the file is closed or at the next start.

**Someone can go back to 0.2.0 and update again.** The `kanz.db` they come with is older than `0004`
and lies beside a `queue.db` that is there already. What was done in 0.2.0 is taken in, before
`0004` runs:

1. In `kanz.db`, one transaction gives each app the number it has in `queue.db`. An app is the same
   when the token is, or the number and the second it was made. One that `queue.db` does not know
   keeps its number when that is free and gets a new one of its kind when it is not: no app gets one
   of the devices, which begin at 1 000 001. `connection_id` follows. A number that is one app here
   and another one there means the one here before the other was made, and the other after. It
   becomes null in that very second, and when nobody has it.
2. In `queue.db`, one transaction adds the apps and the lines of the admin log that are new. An app
   that is revoked in either file is revoked. `history` becomes another text.

After the first step an app has one number in both files, so after a crash both are done again and
change nothing twice. A backup that is restored with `kanz backups restore` brings no apps: this is
for the file in the place of `kanz.db` alone. A file of another budget that is put there by hand and
is older than `0004` cannot be told from one that went back.

**A read that failed is no damage.** Restoring a backup goes on over a `kanz.db` that is damaged, with
the apps that can still be read. It stops and changes nothing when a read failed, and when the apps
cannot be read and the budget can. SQLite can call a file malformed after one bad read, so it is
looked at twice.

A `kanz.db` of another identity that somebody puts beside `queue.db` by hand is taken as the budget
of this machine. It gets another `history`, its own count, and loses every `connection_id`. So does
one whose `queue.db` is lost.

`connection_id` in `applications` stays, for the limits of this machine. It is a number in the list
of `queue.db`. It is null in every file that is sent, and `restore` empties it in a machine that had
no budget.

- **R6.** Every application gets a new random stamp when it is saved. Two files that have the same
  stamp at a version have the same history up to that version. That is the only way histories are
  compared: two histories can have the same number for two different changes.
- **R7. One key for each change, everywhere and for good.** Every write is logged with its exact
  input and with the key `<name>/<key of the caller>`. The name is that of the machine where the
  change was made, a main server or a copy. When the caller sent no key, a random text takes its
  place. No machine ever gives a change another key. Only what the budget does by itself, such as
  interest, has none. The name may be in the file for this: it is random, says nothing about the
  computer or its owner, and lets nobody in.
- **R8.** `synchronous = FULL`, in both files. A change is on the disk before it is answered and
  before the log sends it.

### `queue.db`

It has migrations of its own, WAL and `synchronous = FULL`. Beside these tables it has `connections`
and `admin_log`, as they were in `kanz.db`.

```sql
-- One row.
CREATE TABLE machine (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    -- The name of this machine: random, 16 hexadecimal digits, made with this file.
    name TEXT NOT NULL,
    -- The identity of the budget here. Nothing while there is none.
    budget TEXT,
    -- Random. Another one each time the history here is replaced by another (R44, R50).
    history TEXT NOT NULL,
    -- The replacement count this machine knows, and the highest one it was told of. When `seen` is
    -- above `replaced`, a main server is no longer the main server. Both are about the budget here
    -- alone, and start again with another one (R40).
    replaced INTEGER NOT NULL,
    seen INTEGER NOT NULL,
    -- The highest count of the budget here that another machine told this one, 0 for none (R41).
    heard INTEGER NOT NULL,
    -- On a copy, the main server it follows. Both are there or none.
    main_address TEXT,
    main_token TEXT,
    -- Its name, once it said hello.
    main_name TEXT,
    -- On a copy, the name of the join: random, another one each time (R54).
    joined TEXT,
    -- The main server this machine took the place of, until that one knows it (R41). An address can belong to
    -- another machine by then, so its name is there too, where it is known.
    old_address TEXT,
    old_token TEXT,
    old_name TEXT,
    -- On a copy, the last version of `kanz.db` and its stamp. Written before `kanz.db` gets it, so
    -- that it is known when `kanz.db` is lost.
    version INTEGER NOT NULL,
    stamp TEXT,
    -- 1 while `kanz.new.db` still has to take the place of `kanz.db` (R4).
    incoming INTEGER NOT NULL,
    -- When this machine last had everything the main server had.
    synced_at INTEGER,
    -- The next temporary numbers. They only go up. An `offline.db` begins at the version itself, and
    -- its first change has the one after it (R20).
    next_record INTEGER NOT NULL,   -- from 4 000 000 000 001
    next_change INTEGER NOT NULL,   -- from 5 000 000 000 001
    next_version INTEGER NOT NULL   -- from 6 000 000 000 001
) STRICT;

CREATE TABLE queue (
    -- The number of a conflict in `list_conflicts`. It is never used again.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    -- The order they are sent in. A change that comes into the budget again gets a new place, the
    -- last one (R29).
    position INTEGER NOT NULL UNIQUE,
    -- What the main server gets as `idempotency_key` (R7).
    key TEXT NOT NULL UNIQUE,
    -- The data format of `operation` and `input`.
    format INTEGER NOT NULL,
    operation TEXT NOT NULL,
    -- The input, exact (R18), with the temporary numbers it had. Nothing once `kanz.db` has the
    -- change or nothing was left to do.
    input TEXT,
    -- What the caller sent, to know a retry from another write with the same key.
    request TEXT NOT NULL,
    reason TEXT,
    made_at INTEGER NOT NULL,
    made_on TEXT NOT NULL,
    -- app, api, mcp or cli.
    door TEXT NOT NULL,
    -- The connected app on this machine that asked, for its limits.
    connection_id INTEGER,
    -- The version of `kanz.db` that the budget it was made on came from. The comparison of R25
    -- starts there. For one that was kept with `mine` it is the version the person chose at.
    based_on INTEGER NOT NULL,
    -- What it did here, in its own sentence, and to the balances, as `applications` keeps it. The
    -- caller is told of what was looked up from here: the exact input does not say it any more.
    did TEXT NOT NULL,
    effect TEXT,
    -- What it touched here, and whether it makes that, adds to it or replaces it (R23). An assigned
    -- amount is named by its category and its month, and all the transactions of an account by the
    -- account: [["transaction", 512, "replaces"], ["assignment", 14, "2026-12", "adds"],
    -- ["transactions", 3, "adds"]].
    touches TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('queued', 'sent', 'saved', 'conflict', 'dropped')),
    -- The changes that have to be kept before this one can go: [12, 15].
    waits_for TEXT NOT NULL DEFAULT '[]',
    -- The version it has in `kanz.db`. Nothing for one that had nothing left to do.
    version INTEGER,
    -- Why it is a conflict: changed, refused, only_here or unreadable, and waits when it has no
    -- reason of its own (R29).
    why TEXT,
    -- And the refusal, as every refusal is written.
    problem TEXT,
    -- When it was saved or dropped.
    ended INTEGER,
    -- What was in front of whoever made it, or kept it last (R25): all that this machine had in its
    -- budget at this place of the queue.
    seen INTEGER NOT NULL,
    -- The last place that was given while it was still in the budget here. Nothing while it was never
    -- taken out of it.
    until INTEGER,
    -- The conflicts that a person dropped it with: [12]. One that was dropped by itself has its own
    -- number.
    dropped_with TEXT NOT NULL DEFAULT '[]',
    -- Whether a version of Kanz set it aside because it could not read it, and none could since (R38).
    for_its_format INTEGER NOT NULL DEFAULT 0,
    -- Whether it was `sent` when that happened.
    was_sent INTEGER NOT NULL DEFAULT 0,
    -- For a change that was here while the history was replaced (R44): the numbers of the rows whose changes
    -- were made after the last common version, and that were in front of whoever made this one. From the first
    -- to the last of each run: [[20, 27], [3, 3]].
    knew TEXT
) STRICT;

-- Every temporary number that was given for a change, and the real one once it is known.
CREATE TABLE numbers (
    temporary INTEGER PRIMARY KEY,
    -- account, group, category, transaction, change or version.
    kind TEXT NOT NULL,
    -- The key of the change that made it, or interest/<loan>/<month>. For a version,
    -- offline/<number>: one row for the first version of each offline.db that is made.
    key TEXT NOT NULL,
    -- Its place among the numbers of that kind which the change made.
    place INTEGER NOT NULL,
    -- For a version: the version of `kanz.db` its budget was made from.
    real INTEGER,
    -- For a group or a category that counts as the one of somebody else (R28): the version of
    -- `kanz.db` from which it does.
    since INTEGER,
    UNIQUE (key, kind, place)
) STRICT;
```

| State of a row | Meaning |
|---|---|
| `queued` | On this disk. It was never sent |
| `sent` | It was sent at least once and no answer is known. The main server may have it |
| `saved` | This machine sent it and the main server has it, or it had nothing left to do there |
| `conflict` | Set aside. A person has to choose, about this one or about the one it waits for |
| `dropped` | A person chose the other side, or `kanz.db` has it by way of another machine |

**A row is never removed,** so its key is known for good (R13), and what this machine sent is known
as its own (R25). Only the input goes, once `kanz.db` has the change. The one row that goes is that
of a new change which is refused while its caller waits (R31), and its numbers go with it. All the others
stay in `numbers` too.

**The rows of an earlier version** had no `seen`, `until` and `dropped_with`, and the migration that brings
them fills them in. `seen` is the place of the row: whoever made it had all in front of them that was before
it. `until` is that place too when the row is a conflict or was dropped. Nobody noted when it went, so it
counts as gone since the next change was made. A person can be asked once too often by that, and never too
seldom.

## Who may ask what

| Token | Listener | The budget | Limits | `/v1/sync` | `/v1/admin` | `/v1/copy` |
|---|---|---|---|---|---|---|
| The owner's, of `server.json` | local | yes | none | yes | yes | no |
| The assistant's, kind `mcp` | local | yes | those under `[assistant]`, none at first | yes | what has the assistant as a door | no |
| A script's, kind `token` | local | yes | `[limits]` | `get_sync` and `list_conflicts` | no | no |
| A device's, kind `device` | network | yes | none | no | no | yes |

A token on the other listener is answered 401, like one that is not known. A device token lets one
machine in. Of the budget it has everything but its start: `POST /v1/start` is for somebody who is at
the main server. It does not have the document of the API either.

A revoked token stops at the main server at once, also for a write that was let in and still waits.
Nothing of it is saved once the revocation is answered.

`kanz devices add <name> --to <file>` makes one, and writes a file with mode 0600 that has the
address and the token together. Nothing secret is printed, and a file that is there is never written
over. The other machine is connected with that file and nothing else, so a token is only ever sent
to the address it was made for. The command makes the token, and the server is told its hash and
nothing more. `queue.db` keeps that.

```json
{ "kanz": "device", "name": "laptop", "address": "http://100.64.0.10:4765",
  "token": "kanz_device_3f9c…" }
```

`kanz devices list` and `revoke` are the only ways to the devices. `get_status`, `revoke_connection`
and `get_admin_log`, which an assistant has, leave them out, as if they were not there. Their numbers
begin at 1 000 001, so that none is missing among those of the apps. What a device changed is in
History like any other change.

The network listener is `kanz serve --host <address> --port <port> --allow-remote`, or the same
names under `[network]` in `kanz.toml`. It has `/v1` and `/health`, and never the page. `/health`
says there that it is Kanz, and neither the version nor the process. A route is closed there until it
is written in the list for devices. A wrong token is answered later each time, 2 seconds at most, so
that a copy does not take its main server for silent. [The server](server.md#those-who-have-no-token)
has the rest of what holds back those without a token. Its address
is in one of these ranges, and no other is taken: `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`,
`100.64.0.0/10`, `fc00::/7`, and `127.0.0.0/8` and `::1` for two servers on one machine.

A copy speaks plain HTTP to such an address only. A name is looked up at each connection, every
address it stands for has to be in these ranges, and the copy connects to the very address that it
checked. It follows no redirect and uses no proxy.

## Between the two servers

These three routes are for servers only. They are in no registry and no assistant has them.

A copy sends these with every request, and an ordinary client of the network address may leave them
out:

| Header | What |
|---|---|
| `Kanz-Budget` | The identity of its budget |
| `Kanz-Format` | The number of its data format |
| `Kanz-Replaced` | The replacement count it knows |
| `Kanz-Name` | For the log: the name of the machine that follows (R41) |
| `Kanz-Joins` | For hello: 1 from a main server that a person makes a copy of this one (R41) |
| `Kanz-Door` | For a write: `app`, `api`, `mcp` or `cli`, as it was on the copy |

They count only on the network listener, with the token of a device. Anywhere else they are left
out, as if nobody had sent them. The main server looks at them in this order, before it reads the
body, and refuses with 409:

| Code | When |
|---|---|
| `other_budget` | The identity is another one. The rest is not looked at |
| `other_format` | The format is another one |
| `replaced` | The count is another one, or this machine is no longer the main server. A higher count is kept in `seen` first |

A count that is more than 1 000 above the one the main server knows is refused with 400 and kept
nowhere. No budget is replaced that often, and a wrong number would stop the main server. A copy
believes no such count either: hello with one is `silent`, and `connect_main` is refused.

Each header may be left out, and may be there once. `Kanz-Replaced` needs `Kanz-Budget` beside it,
since it is the count of a budget. A header that is there twice or cannot be read is refused with 400.
A machine that has no budget yet sends `Kanz-Format` alone.

hello is never refused for its headers, since it is how a copy finds out. It keeps a higher count in
`seen` too, when the identity is its own. It reads each header by itself, and leaves out one that it
cannot read and a count that is too high.

A refusal for one of these headers has `Kanz-Opened` with the file that they were compared with (R49).
A 401 has none, whatever was sent with it.

On the listener of this computer these routes answer 403 to everyone who has a token there.

An answer counts as one of Kanz only when its body is a refusal as Kanz writes it, with one of the
codes here. A 401, 409, 503 or 507 of anything else on the way counts as no answer.

The devices of a main server have 16 places for work together, and one device has 8 of them at most. A
request that gets none is answered with 503 and the code `busy`, and nothing was done. Its connection
is closed. It is sent again like one that was not answered, and never counts as refused.

- **R9.** hello and these headers only ever get more fields. Two versions of Kanz have to understand
  each other here before they know that they do not elsewhere.

### `GET /v1/copy/hello?version=849&stamp=9d41…`

```json
{ "budget": "b7f0c3…", "name": "c41d…", "replaced": 0, "heard": 0, "current": true,
  "known": true, "version": 852, "format": 1, "file": 4, "kanz": "0.3.0", "at": 1797325920,
  "today": "2026-12-15" }
```

- `name` is the name of the main server. A copy never has the same one (see
  [Joining](#joining-a-main-server)).
- `heard` is the highest count that another machine told it, 0 for none. It says what whoever made it the main
  server could know of (R41).
- `current` is false on a machine that knows it was replaced, and on one that is itself a copy.
- `known` says whether this machine has that stamp at that version, so whether its history begins
  with the one of the copy (R6). The copy sends the version and the stamp of its `kanz.db`. When
  `queue.db` has a later one, because `kanz.db` is older than what it had or is lost, it adds
  `&known=851&known_stamp=77b0…` (R10), and `known` is true only when both are in the history here. A
  copy that never had a budget sends none of the four, and `known` is true.
- `file` is the version of the file, the number of its last migration. A copy that has to download
  counts a higher one than its own as another format, because it could not open the file.
- `version` is 0 for a budget that was not started. A copy that sends version 0 needs no stamp, and
  is `known`. Any other version without its stamp is refused with 400.
- A full disk is answered with 507 and the code `disk_full`. Full is a disk without room for 1 MB.

### `GET /v1/copy/file`

The whole `kanz.db`, as `application/vnd.sqlite3` with `Content-Encoding: gzip`. `Kanz-Version` says
the version it is at. It is made with `VACUUM INTO`, so nothing that was deleted is left in its
bytes, and every `connection_id` is null in it. A download that was cut starts again from its
beginning.

It is made beside the budget as `kanz.db.sending`, one at a time, and no write waits for it. A first
copy loses the `connection_id`s, and the file is written anew from that one: SQLite leaves parts of
what it deletes in the pages of a file. It loses its name before the first byte is sent, so the disk
has its room again when the download ends, however it ends. What a crash leaves while it is made is
removed by the next download and by the next start. There has to be room for both copies and 16 MB
more, or the answer is 507. A swap does not wait for a download. One whose other end takes nothing
for 30 seconds is closed.

A machine that is no main server, or was told that it was replaced, answers 409 with `replaced`, here
and for the log, whatever the headers say.

### `GET /v1/copy/log?after=849&stamp=9d41…`

A stream of server-sent events: every application after that version, in order and with no limit on
their number, then each new one when it is saved. `stamp` is the one the copy has at that version.
It is left out for version 0. When the main server has another there, or has no such version, it
answers 409 with `replaced`, and hello says that it is not `known`.

```
event: change
id: 850
data: {"version": 850, "stamp": "e07a…", "kind": "do", "at": 1797325920,
       "made_at": 1797325918, "made_on": "2026-12-15", "record": null, "effect": {…},
       "key": "c41d…/5b0e…", "request": "assign {\"add\":300,\"category\":14}",
       "input": {"category": 14, "add": 300}, "format": 1,
       "change": {"id": 848, "operation": "assign", "area": "budget", "door": "app",
                  "did": "Assigned 300.00 to Groceries", "reason": null, "automatic": false},
       "rows": [{"entity": "assignment", "before": null,
                 "after": {"category": 14, "month": "2026-12", "amount": 300000}}]}

: beat
```

`data` is one line. A beat comes when nothing else was sent for a second. An undo that takes later
changes too is several applications, and the last one has the key.

`made_at` is null for what was saved as it was made, and `made_on` too for what the budget does by
itself. `effect`, `input`, `before` and `after` are the bytes that the file has. `format` is null for
what has no input, and 0 for an input that is not exact.

A copy whose `kanz.db` is older than what it had adds `known` and `known_stamp` here as for hello. A stamp
that is not in the history here is refused with `replaced`, for the one as for the other.

The log ends when another file is served, when the machine hears that it was replaced, when the device
is revoked and when the server stops. The copy then says hello again, and goes on after the last
version it has.

A change that the main server cannot read, because its file is damaged, is another end. What comes before
it is sent, then this, and then the log ends:

```
event: damaged
data: {"code": "internal", "message": "…at version 300.", "next": "Run kanz check on the main server."}
```

The copy keeps what it has and takes this as `broken` in [its states](#the-states-of-a-copy): it needs
attention with `damaged`. The next log would end at the same change, so it only says hello every 30
seconds, and opens the log again once the main server has another version or another count.
The main server writes a line in the admin log, once for each version, and `kanz check` there names the
version. A read that failed and may do the next time ends the log like any other end.

The log is read in parts, up to 256 applications or about 512 KB at a time. The logs have 4 places of
their own to read in, so they take none of the 16 for requests. A log has one only while a part is
read from the disk, and none while it is sent or waits. Whoever has waited longest gets the next. So a
device with many logs can make the others wait for a moment, and keeps no place from them.

- **R10.** A copy writes the log to `kanz.db` in order, with every number as the main server gave it, after
  proving the balance identity of each application. A version that is not the next one is refused. What came
  together is written together: all that is there by then, up to 64, in one transaction, and nothing waits
  to see whether more comes. The version and the stamp of the last one go to `queue.db` first. So the disk
  is waited for twice, for one application as for 64.

  One that does not fit leaves those before it, and nothing of its own. Everybody reads the budget of the
  last one once all of them are on the disk, and is told of each in its order. When they do not get there
  the budget is the one of before, and nobody hears of it. After a crash `queue.db` can be up to 64 versions
  ahead of `kanz.db`: the log goes on after the version that `kanz.db` has. So it is when somebody puts an older
  file there. The later version stays in `queue.db` until `kanz.db` is past it, since what waits may have been
  made on it.
- **R11.** A budget made from the log alone is the one the file has, and so is every other table. The
  connected app that asked is in neither. This goes for a budget that began with 0.1.0 or 0.2.0 too.
  `Store::accept` writes an application as R10 says.
- **R54. What a main server says is written only for the join it was asked for.** Each join has a name in
  `queue.db`, also one with the same file as before. A log and a download are begun with the name of that
  moment. It is compared again under the lock of the write, before the versions are, and in the pause of
  R4. So what comes late from a main server that is none of this machine any more writes nothing. A version
  proves nothing there: two budgets can both have a version 813, and the next one of each fits the other.

### A write

A copy sends a change to the route its operation always had, with the fields every write takes and
two more:

```
POST /v1/assign

{"category": 14, "add": 300, "idempotency_key": "c41d…/5b0e…", "reason": null, "based_on": 849,
 "made_at": 1797325918, "made_on": "2026-12-15"}
```

The answer is the usual one, and so are the refusals. `made_at` and `made_on` come together. They
are refused from anyone but a device, with `invalid_input`, and no schema shows them: not the one of
the API, of MCP or of the command line. With them the key is taken as it is. Without them
the main server puts its own name before it.

The main server looks at a write of a device in this order: the headers above, the key (R13),
`based_on` (R26), and then the operation. A `based_on` that is later than its version is refused with
`invalid_input`, from anyone. `Kanz-Door` is believed of a device, and goes into the log: a script or an
assistant may only say `cli` or `mcp`. `made_on` may be two days after the day of the main server at most, and
two days before the day the budget began: that is as far as two time zones can be apart (R19).

`nothing_to_do` (R27) and the three codes above are answered with 409, and `disk_full` with 507.

What the copy makes of the answer:

| The answer | What it is |
|---|---|
| 200 with `Kanz-Opened` | Saved. What is in it is not looked at (R15) |
| 200 without it | Nobody of Kanz answered: silence |
| `key_reused` | Saved: it is the copy's own key (R17) |
| `stale` | It is compared again |
| `busy` | Nothing was done: silence |
| `no_budget` | Silence. It may be done, when the budget went right after it: see [the files](#the-files). It is sent again with its key |
| `other_budget`, `other_format`, `replaced` | Nothing was done, and hello says what it is |
| A 5xx with `internal` | It failed, and is sent again |
| Any other refusal in the words of Kanz | Refused |

**How long it waits.** An answer has 3 seconds, and a second more for each 16 KB of the change, since an
import can be large. When none comes the copy says hello and sends the change again. After 3 seconds in
which nothing was heard about it, it is `silent`. What the main server says it has saved, the log has to
bring within 10 seconds, or it is `silent` too.

## For the app, an assistant and a script

| Operation | Route | MCP | Command |
|---|---|---|---|
| `get_sync` | `GET /v1/sync` | `get_sync` | `kanz sync status` |
| `sync_now` | `POST /v1/sync/now` | `sync_now` | `kanz sync now` |
| `list_conflicts` | `GET /v1/sync/conflicts` | `list_conflicts` | `kanz conflicts list` |
| `settle_conflict` | `POST /v1/sync/conflicts/{conflict}` | `settle_conflict` | `kanz conflicts settle <number> --keep mine` |
| `connect_main` | `PUT /v1/sync/main` | `connect_main` | `kanz connect <file>` |
| `disconnect_main` | `DELETE /v1/sync/main` | `disconnect_main` | `kanz disconnect` |

Each is defined once, like every operation. They change no record, so they are not in History, take
no `dry_run`, and are not undone with `undo`.

**For the command line only**, since each hands the budget to another machine or replaces it: `kanz
devices add`, `list` and `revoke`, `kanz promote`, and `kanz backups restore`. The app has none of
them either.

### `get_sync`, and `event: sync`

```json
{ "role": "copy", "state": "syncing", "reason": null,
  "text": "Sending 2 of 3 changes", "next": null,
  "main": { "address": "http://100.64.0.10:4765", "kanz": "0.3.0" },
  "synced": { "version": 849, "when": { "at": 1797325920, "text": "today at 09:12" } },
  "queued": 2, "sending": { "number": 2, "of": 3 }, "conflicts": 1 }
```

`event: sync` on `/v1/events` has the same body, each time something in it changes. It has no `id`. A
stream begins with it on a copy, on a main server that has a reason, and on one that has conflicts from when
it was a copy. `sync_now` answers with it too, once the try it started is over or after 10 seconds.

Right after the start of a server nobody knows how it is. `get_sync` waits for the end of the first try
then, up to 4 seconds. After that it never waits: while a copy tries again it says `offline`.

`get_sync` and `list_conflicts` are for everyone who may read here, a script too. The other operations of
this table are for the owner and the assistant. A device on the network has none of them.

- `role` is `main` or `copy`. On a main server `state` is null, and `reason` is `replaced` once it
  was told that it was replaced, `two_main_servers` when another machine is one of the same budget and a
  person has to say which one stays, or `old_main_server_refuses` when the machine whose place it took does
  not take its token any more (R41).
- `reason` is there with `needs_attention`, and `next` then says what to do. Otherwise there is
  nothing to do and `next` is null, except on a main server that has a reason, as above, and on a copy
  whose `kanz.db` is lost (R4). There it says so with `offline` too. On a copy that serves no budget `next`
  does not say that changes are kept here, since none can be made. The sentences of each state and reason are
  in [`../plan.md`](../plan.md#the-words-of-syncing).
- `main` has the version of Kanz there once it was heard. `synced.when` is the last moment at which
  this copy had all that the main server has: when the main server was last heard. The time that the
  computer slept since is counted.
- `queued` counts the rows that are `queued` or `sent`. `conflicts` counts the choices there are to
  make: what waits for another conflict is part of it.

A write that is not on the main server yet answers with `"queued": true` beside its usual fields.
The change, and what it adds, have temporary numbers, which the copy knows later too (R22). Undo and Redo
take them. When no `offline.db` could be made, as on a full disk, the change is safe in the queue and in no
budget: `change`, `undo`, `record`, and the `id` of a new account or category in `effect`, are null then.
`list_changes` has the same field on a change whose latest version is a temporary one. Interest never has
it, since it is not sent.

### `list_conflicts`

```json
{ "version": 670, "conflicts": [
  { "conflict": 12, "why": "changed", "short": "Changed twice",
    "message": "The same thing was changed twice.",
    "next": "Keep mine to make your change on top of the budget as it is, or keep theirs to go on without it.",
    "mine": { "operation": "edit_transaction", "input": {"transaction": 468, "amount": 48},
              "did": "Changed −48.00 for Pharmacie du centre in Pharmacy, it was −95.00",
              "when": {"at": 1797325918, "text": "today at 09:11"},
              "here": true,
              "leaves": "Leaves 150.00 in Pharmacy." },
    "theirs": [ { "change": 669,
                  "did": "Changed −45.00 for Pharmacie du centre in Pharmacy, it was −95.00",
                  "when": {"at": 1797325800, "text": "today at 09:10"},
                  "here": false } ],
    "theirs_leaves": "Leaves 105.00 in Pharmacy.",
    "with": [ { "conflict": 13, "did": "Deleted −48.00 for Pharmacie du centre in Pharmacy",
                "when": {"at": 1797325930, "text": "today at 09:12"},
                "why": null, "also_needs": [],
                "then": "It is made with mine, and dropped with theirs." } ],
    "choices": ["mine", "theirs"], "cannot_keep": null } ] }
```

The newest of `mine` is first, as in History. `short` is the few words for the line in a list. Every
sentence is in [`../plan.md`](../plan.md#the-words-of-syncing).

**The list is about the budget as it is shown,** since that is what a person has in front of them. On a copy
it is `kanz.db` with all that is queued. What would come of a choice is tried there, in a transaction that is
thrown away. `version` is the version of that budget, and `settle_conflict` takes it as `based_on`. It is a
temporary one while an `offline.db` is served, like every other version then (R22).

That file is not always the one to choose on: it may still show what was set aside a moment ago. Then the list is
made on `kanz.db`, and what waits is only tried there, so it has no version that stays. `version` is a larger
number then, which says both the version of `kanz.db` and the last place in the queue. So what waited when the
list was made was seen, and what was queued after it was not.

What is sent is compared on `kanz.db` alone (R25). So a change that nothing is in the way of in this list
can be set aside again when it is sent: somebody was quicker, or a queued change that it was kept on top of
does not fit any more.

| `why` | What happened |
|---|---|
| `changed` | Someone else changed what this change replaces |
| `refused` | The main server did not allow it |
| `only_here` | It was made on a main server that was replaced, or taken away by a backup |
| `unreadable` | It cannot be sent as it is: it could not be brought to the data format of this version, it names a record whose number means nothing any more, or its input is gone |

**`theirs` is worked out in one way for every `why`:** the changes after the `based_on` of the row
that touched something it rests on, without those that were in front of its maker (R24, R25). For a
refusal there are also those that it names, such as the one that took away what the change needs (R24), and for
a name that is taken the one that gave it, or that
put the category into the group. The oldest is first. A change is there once, with what was done with it
last: "Undone: …". `theirs` is empty when there are none, and always for `unreadable`.

It can have changes of this computer, those that wait for the main server too. `here` is true for them, and
`change` is null when one has no number yet. The words of a client have to fit that: theirs is what the budget
has now, whoever made it.

A row that is `only_here` has `theirs` too. Its `based_on` is the last version with the same stamp, or an
earlier one that it had (R44), and the history that was downloaded has every change after that one with its
rows. So the server knows what the other side did to the same record since both had the same budget, and
Keep mine never replaces it without a word.

**`choices` depends on the change alone.** It is planned without those under `with`. `mine` is left out in
three cases:

- The plan is refused, whatever `why` is: what was edited here may be deleted there. `message` and
  `next` are then about this refusal, in the place of the sentences of `why`. `nothing_to_do` does
  not count, since such a change is taken (R27). Neither does the name of a new group or category that
  counts as the one that has it (R28).
- `why` is `unreadable`. One that can be read after all, by a later version or since its numbers mean
  something again, is `refused` in the list and can be kept.
- This machine is a main server that was replaced (R41). It can still list its conflicts, and
  `theirs` works. `mine` is there again once the machine is connected.

`cannot_keep` is the sentence for the place of the button, and null when `mine` is there. The
choice comes back by itself once the plan is not refused any more.

**The figures.** They are of the month that the change is about, and name it when it is another one than this
month: "Leaves −48.00 in Outings, in November 2026." `mine.leaves` is what keeping it would leave now, with those under `with` that
would be made at once. `theirs_leaves` has the same figures as they are without it. Both name the
categories that change and Ready to assign. When no category changes they name the account: a
transaction without a category leaves another balance. With more than two categories they name
Ready to assign, when it changes, and say how many changed: "Changes 4 categories." Both are null
only when `mine` cannot be kept, and when neither a category, nor Ready to assign, nor an account
has another figure after it, as with a new category. A client never reads from them whether `mine`
can be chosen: `choices` says that.

`mine.here` is false when the change came to this machine in a history, and was made on another
one.

**`with`** has every row that waits for this one, directly or not. Such a row is never in the list
by itself while it waits. It is under `with` of each conflict that it waits for.

| Field | What |
|---|---|
| `why` | The reason of its own, or null. One that has a reason is in the list with it once it waits for nothing |
| `also_needs` | The numbers of the other conflicts in the list that it waits for |
| `then` | What becomes of it after each choice, in a sentence |

### `settle_conflict`

`{"keep": "mine", "based_on": 849}` answers with what it did and the changes that came of it, for
the notice and its Undo:

```json
{ "did": "Changed the amount to 48.00 for Pharmacy", "changes": [851, 852], "queued": false,
  "conflicts": 0 }
```

| `keep` | What |
|---|---|
| `mine` | It goes to the end of the queue, with all that waits for it, directly or not, in the order they had. It is compared from now on with what comes after the version of `kanz.db` that the person chose at. Each that waited for nothing else and has no reason of its own is queued with it. The others stay conflicts |
| `theirs` | It is dropped, with all that waits for it |

It goes to the end because it is what the person decided last (R29). When `mine` is refused again,
the answer is the refusal, and it stays in the list with that reason.

**The choice is about this change alone.** What is queued with it is still compared from where it was: it can
replace something else that others changed, and nobody was asked about that. What `mine` itself was put over
is no reason to ask again (R25).

**One that waits for another is not kept before it.** `mine` is refused then, and names the change to keep
first: the first in the order of the queue, and how many more there are. `theirs` works on it, and drops it
with what waits for it.

**Nobody keeps mine over something they did not see.** `based_on` is the `version` of the list, and
the app always sends it. When `theirs` has a change after that version, `mine` is refused with
`stale`, and nothing is settled. A dropped change is then back in the list, so that it can be looked
at again. Without `based_on` it is not compared. The version of an `offline.db` that is gone stands for the
one of `kanz.db` that it was made from (R22). So somebody may have to look twice, and nothing is kept unseen.
A choice for another history is refused like any other write (R49).

**On a copy that reaches its main server the answer waits for it,** 10 seconds at most, and has the numbers of
that one. After that, and without a connection, `queued` is true. `changes` then has the numbers that the
changes have here, which `undo` takes. A main server has made them before it answers. When it cannot save them it
refuses, and the conflict is in the list as it was (R43).

When there is nothing left to do (R27), `mine` is saved without a version, and `did` says that the budget
has it already. What waited for it is made all the same. When `changes` is empty the notice has no Undo.

**A dropped change can still be kept.** `mine` works on its number for as long as it has its input,
and takes along what was dropped with it, and nothing that a person dropped by itself. One that waits for
another is kept after that one. So `theirs` can be taken back at any time, and the notice after it offers
that. `theirs` on a change that is dropped already does nothing, and says so. Either choice on a change that
is in the budget is refused: it was kept before, or came with the log. The answer to `theirs` counts what
was dropped:

```json
{ "did": "Kept theirs. 2 changes were left out.", "changes": [], "queued": false, "conflicts": 0 }
```

### `connect_main` and `disconnect_main`

```json
{ "file": "/media/usb/laptop.kanz", "replace": false }
```

`file` is the one that `kanz devices add` wrote. Neither the address nor the token is taken in any
other way, so the token does not pass through a conversation, and no other file on this machine can
be sent anywhere. A file that is not there, cannot be read or is anything else gets one and the same
refusal: "This is not a file that `kanz devices add` made." It never says what is in it. Joining is
described [below](#joining-a-main-server).

Both answer with what was done, where the budget that was here is kept and the list of what waited for
it, and the same as `get_sync`.
`connect_main` waits up to 10 seconds for the first changes before it answers. When they take longer the
machine is a copy all the same, and `state` says how far it is.

`disconnect_main` takes `even_if_queued`. Without it, it is refused with `needs_choice` while
changes wait. After it the machine is a main server on its own, with the same identity: the changes
that waited are made there, one that does not fit becomes a conflict (R43), and joining again later
finds what only it has.

## The rules

### A change is saved once

- **R12. Queue first.** A change is in `queue.db`, on the disk, before its first byte is sent and
  before its caller is told `queued`. A row is `sent` on the disk before the bytes go. A new one is written
  when it has its turn, as `sent` from the start, so the disk is waited for once. One that is made without a
  connection is `queued`, and becomes `sent` when it goes. A change that would be larger than the 2 MB that a
  server takes is refused before it is queued: one that never gets there would hold up every other one.

  Once it is there, nothing that is wrong with a budget file here is an error of the change. Its caller is
  told `queued`, without a number when no file here has one, and the file is made again. When no budget can be
  opened at all the answer is made of `queue.db` alone, in the same form. When the queue left with its budget
  meanwhile, as by a join with another main server, nobody here knows what became of the change. Then its
  caller is told the error, and to look on the main server from before. Whoever asks again
  with its key is told the same, also when the main server has the change by then, or when the copy is
  without its budget. A machine refuses a change for its own files, or begins it again on another one, only
  when nothing of it is in the queue. Otherwise it would be made twice.
- **R13. A retry gets the first answer, across every swap.** The key never changes, however often
  and in whatever form the change is sent (R7). Every machine looks for the key of a caller in
  `queue.db` first and then in `kanz.db`, whichever file is served, and never only in the served
  one. When `kanz.db` cannot be read, an `offline.db` that is served has what was in it when that one was
  made, and `queue.db` has what this machine changed since. It looks once the retry has its file, so a
  first try that still runs is found, and before it compares `based_on` or `Kanz-Opened`:

  | Found | The answer to a retry |
  |---|---|
  | `queued` or `sent`, and its first caller waits | The same as the first caller gets, at the same time |
  | `queued` or `sent`, and the copy reaches the main server or tries to | It waits until the queue is sent, and gets what the row is then |
  | `queued` or `sent`, without a connection | The first answer, with `queued` |
  | A row with a `version`, or in `kanz.db` alone | The first answer, with the numbers of the main server |
  | In `kanz.db` alone, and it cannot be told to be the same | `key_reused`, with what was done with this key. `next` says that it is done if that was meant, so nobody does it again |
  | A row with a `version` that `kanz.db` has not reached, as when somebody put an older file there | It waits for the log like one that is `sent`. Without a connection the answer is the first one, with `queued` |
  | A row with a `version`, and no budget here that can be read | The first answer, with `queued` and without numbers |
  | A row with a `version`, and a copy that has everything has not got the change | A backup that was restored took it away, or a join with `replace` did. It is refused with "The budget that is here now does not have it", and `next` says to make it again with another key |
  | `saved` without a version | `nothing_to_do` |
  | `conflict`, with a reason of its own | That reason as a refusal: the one of the main server, or that the same thing was changed twice. `next` has the number under which it is in the list |
  | `conflict`, and it only waits | A refusal that names the change to choose for first, with its number |
  | `dropped` without a version | A refusal that says that theirs was kept. `next` says how to keep mine after all |
  | Nowhere | It is a new change |

  A retry can come while its first try waits for its turn, and has no row yet. When that one gets its row,
  all who wait with the same key get what it gets, at the same time. And before anybody is refused, the key
  is looked for once more: nobody is told that nothing was changed when the change is in the queue.

  What another machine sends is no retry of a change here, also when it has the key of one that is in the list:
  a person kept it there. A main server makes it, and the row is over (R14).

  The same key with another `request` is `key_reused`, as ever. The queue has the words of the caller. The
  log has those of the main server, where nothing is left to look up (R18). So when only the log has the
  key, the words of the caller are made exact on the budget of now, and compared with it. A name that means
  something else by now cannot be told to be the same.

  A key from before `0004` has no name and is looked for as it was given. A change that a restored backup
  took away is in no `kanz.db`: when it was made on the main server it is a new one when it is sent again.
- **R14. The log wins.** When `kanz.db` has the key of a row, the row is over, whatever its state,
  and gets the version. One that is `sent` becomes `saved`, and so does one that was `sent` when it
  was set aside for its format (R38). Any other one becomes `dropped`, since another machine sent
  that change. What waited for it alone is queued again, at the end of the queue (R29), unless it has
  a reason of its own. This is looked at when a change comes with the log, when a main server saves
  one, and for every row at each start.

  Nobody waits for the disk because of a row that was `sent` and is over: the caller is answered from
  `kanz.db` (R15), and the row is written once nothing happened for a tenth of a second, after two seconds at
  the latest, or as the server stops. Until then the server that has the file knows it, and says so to
  everyone who asks: `get_sync` counts it no more, and a retry gets the first answer. A crash in between
  leaves a row that is `sent`, and the next start finds its key in `kanz.db`. A row that was never sent from
  here is written at once, and so is one with temporary numbers, since what comes after it needs the real
  ones (R21).

  Whatever sets a change aside or lets others go (R29) reads the rows of the file, so what was put off is
  written before that, in the same turn. Otherwise a change that is saved could be set aside with another one.
  When that write fails, nothing else of it is done. When the one after a tenth of a second fails, it is tried
  again with the next change, or as the server stops.

  When a copy last had everything (`synced_at`) is written with it. It is for the eye alone.
- **R15. The log, never the answer.** What the main server answers to a write is not applied to
  anything. The caller's answer is read from `kanz.db`, by the key, once the log has brought it.
- **R16. One at a time.** Changes are sent in the order of `position`. The next one goes when
  `kanz.db` has the last one, or that one was set aside or had nothing left to do.
- **R17. Not every answer is a refusal.** `key_reused` for its own key means that the main server
  has the change: the row waits for the log. `stale` is compared again (R25), as soon as `kanz.db` is
  past the version it was sent with, which may already be so. A 5xx is sent again after a second,
  three times in all, and only then counts as refused. A 413 counts as refused at once, whoever says it.

### A change means the same there as here

- **R18. An input is made exact before it is queued.** Every name becomes the number it stood for,
  with 0 for Ready to assign. Every amount becomes a number: a text such as `1,200` is read here,
  with the format of this budget, because the format may be another one when the change is sent.
  What the operation would look up in the budget is written out: the account that was left out, the
  category a title had last, the amount and the account of a loan payment, the change that Undo or
  Redo takes. The day and the month stay out when they were left out, since `made_on` gives them.
  What the operation does not look at is left out. Without this a category that was renamed there
  would take, or lose, what was meant for it. A write is planned from its exact input and from nothing
  else, on every machine, and a test holds that it plans the same change on a budget where each name
  stands for another record, for every operation.
- What an operation works out from the figures is worked out again there: what targets still need,
  what is overspent. History has what it did in the end.
- **R19. A change keeps its day.** `made_on` is today for the operation when the main server makes
  it, so a change made on 31 December and sent on 2 January is in December. Only a day that the main
  server would refuse is corrected. There are two: one that is more than two days after its own day,
  and one that is more than two days before the day of version 1. The clock of the copy is wrong then,
  and the change is sent with `at` and `today` of hello, both as they are by then: the day of the main
  server begins when the day begins here. The copy knows both before it sends.
  - The main server cannot hold it to more. `based_on` is the version the change was compared at
    last (R26), and that can be one of today for a change that waited for months.
  - The copy can, when the change is made. It has not made it before the last version it has. So when
    its clock is before the moment that version was saved, that moment is `made_at`, and the day it
    was then at the copy is `made_on`. A clock that starts in 1970 gives a new loan no interest of 56 years then,
    neither here nor on `offline.db`.
- History lists a change by the day it was saved, on every machine. When a device said the day it was
  made, and that is another one, it has that day too: "Made Thu 31 Dec". What decides is `made_at` in
  the file, which only a change of a device has. How long it took to get here does not matter. One
  that was saved as it was made has none, also when it is looked at in another time zone.
- **R20. Temporary numbers.** On `offline.db` records, changes and versions get numbers from three
  ranges, so that no number can be taken for one of another kind or for a real one. Each is given
  once. When `offline.db` is made again, every change gets the numbers it had. Its budget has a
  temporary version before its first change. So a page that follows it finds every version one after
  the other, and one that still has the version of `kanz.db` starts again. The numbers of a change are
  noted in the transaction that queues it, so a crash gives none of them to something else. Interest that
  the file adds by itself has numbers too, and they are kept by its loan and its month. It is added month by
  month, so its order and its days in History stay too, also when the file is made again after several months.
  A loan that was made here has another number once it is sent. Its interest that is still only here gets new
  numbers then, once.

  The number of a record or of a change is used up once it is given, whatever becomes of what it was for.
  A change may be refused after that, or only be tried, and a full disk may save nothing. That leaves a
  gap. Interest that could not be saved gets new numbers the next time, and they take the place of the
  first ones.
- **R21.** No temporary number is sent. When a change is saved, the numbers it made there are paired
  with the ones it made here, in order within each kind. The inputs in the queue keep the temporary
  ones, and the real ones take their place each time an input is planned or sent. Which fields hold
  the number of a record or a change is read from the schemas. A change that still has one without a
  pair is set aside as `unreadable`. So is one with a number of the wrong kind, such as that of a
  change where a record belongs. A test goes through every operation, and fails on a field that takes
  a whole number of any size when nobody has said what it is.
- **R22.** Someone may still have a temporary number after the sync. In every input that comes in, a
  read or a write, it is replaced by the real one. A temporary `based_on` is replaced by the version
  its budget was made from (R49): this may refuse a write that was fine, and never lets one through
  that was not.

### Conflicts

- **R23. What adds never conflicts.** A change makes each thing that it touches, or adds to it, or
  replaces it:
  - it **makes** an account, a group, a category or a transaction that was not there;
  - it **adds** when it changes an assigned amount by a difference. That is every change to an assigned
    amount but `assign` with `amount` or `like`. A record that undo or redo brings back is added too: it
    has the number that it had, and nobody else can have made it;
  - it **replaces** in every other case. A target, the terms of a loan, a note and the settings are
    replaced also when there was none before, because two machines can each make the first one.

  Only what a change replaces can be in conflict. The transactions of an account count as one thing beside
  each of them: a transaction that comes, goes or is changed adds to it, and `reconcile` with `adjust`
  replaces it.
- **R24. What a change rests on:** what it replaced when it was made, and what it would replace now. Both,
  because they can differ. Three transactions were put in one category here and
  someone split one of them there: the change would now leave that one out, and nobody would know.
  For `reconcile` with `adjust` it is also every transaction of the account, because the adjustment
  is worked out from them. Interest that the budget added later is not in it (R32).

  An undo and a redo rest on what the change did that they are about, also when the undo leaves that alone
  and gives the money back with a balancing change: somebody may have given it back already. Only its
  assigned amounts are not in it, since they go back by their difference. When an undo takes later changes
  with it, each that its maker had not in front of them is a conflict, whatever that one did.

  **What a change only reads is as it is there.** `assign` with `like` gives what the other month has on the
  main server by then, and `record_loan_payment` uses the category that the loan has. Nothing of somebody else
  is replaced by that, so nobody is asked. History says what was done.

  A change can also need a record that is not in the budget any more: it was deleted, merged into another one, or
  its making was undone. The change is refused then, and a number would say nothing to a person. So the refusal
  has the name that the record had, by the log, and names the change that took it away. For a closed account it
  names the one that closed it.
- **R25. The comparison.** Before a queued change is sent it is planned on `kanz.db` as it is now.
  It is in conflict when a change after its `based_on` touched something it rests on. What the budget does
  by itself is left out. So is what **was in front of whoever made it**, which is all that this machine had
  in its budget by then.
  - Two numbers in `queue` say what that was. `seen` is the place of whoever made the change, or kept it
    last. `until` is the last place that was given while a change was still in the budget here. Another
    change of this machine was in front of them when its place is before their `seen`, or when it is the
    older of the two and their `seen` is not after its `until`. What became of it otherwise says nothing
    about that. It may even be `dropped`, since another machine sent it first.
  - The same comparison is made for each change that goes into a new `offline.db`. When somebody put an older
    `kanz.db` there, the log still has to bring what the changes were made on. So none is set aside on a file
    that is older than what the copy had. One that does not fit there goes on waiting, is not in the budget
    that is shown, and is compared before it is sent.
  - So one that waited for another, and that the log releases, is in conflict with what was done here in the
    meantime too. Its maker had not seen it.
  - Both numbers are right after a restart, after an update that brings the queue to another format, and
    whenever `offline.db` is made again. **Whoever takes a change out of the budget here sets `until`,** and
    one that comes into it again gets a new place.
  - **When the history is replaced (R44)** many changes get a row that never had one here, with a number that
    is higher than that of a later change. So `knew` says which of those were in front of a maker. For a
    change that waits it is each that has a version up to its `based_on`, and each that the places say it of.
    For one that was saved it is each before it, since it was compared with those as it was saved (R26). Where
    nobody noted it, a person is asked. So they can be asked once too often, and never too seldom.
  - **An earlier change covers what it was put over.** When a change of this machine replaced the same thing,
    was in front of the maker, and is in the budget, then all that was done to that thing before it is known
    too: somebody chose it over the others, and this one was made on top of it. That goes for one that is
    queued or only waits. One with a reason of its own shows everything since its `based_on`, because
    `mine` would replace all of it. What another machine sent covers nothing.
- **R26. The main server compares one number.** A copy sends every change with the version it was
  compared at as `based_on`. For a device the main server refuses with `stale` when its own version
  is another one, whatever changed. That is no conflict: it is compared again (R25) as soon as
  `kanz.db` is past the version it was sent with, which may already be so, since the log and the
  answer do not wait for each other. Only the copy decides. So nothing slips in between, a late
  request is made only when it still fits, and an undo needs no rule of its own here. A caller who waits
  hears of a change that does not fit any more in the words that it sent, and never in the numbers and
  amounts of the exact input: those were looked up here. When the change would do something else now
  than what it was made for, the refusal says both, and nothing is done.
- **R27. Nothing left to do is no conflict.** When every record is already as the change would leave
  it, the refusal has the code `nothing_to_do`, the row is `saved` without a version, and nobody is
  asked. This comes before R25. An undo of what is undone is one of these, and a redo of what stands. So is
  taking a record out of the budget that is gone, when what it held went where this change would have put it, and
  an undo of a change that had nothing to do itself: what somebody else did stands. A
  change that cannot do something is a plain refusal: a loan that is paid off already, because money was paid, or
  `set_category` when the transactions that are left are split.
- **R28.** A new group or category made with `manage_setup` counts as the one to which someone else
  gave the same name after `based_on`, a category only in the same group. It is `saved` without a
  version, and its temporary number becomes that one's. It is seen when the change is compared: as
  `offline.db` is made again, before it is sent, and after `mine`. A caller who waits is told that the name
  is taken, as on one machine.
  - **What is about that group or category** is compared from the beginning, in every change that uses the
    number and in a form that still has it. Whoever made them has not seen what was done to the other one,
    which may be older and was only renamed since. So setting an amount there is a conflict when the other
    machine set one, and adding to it is not.
  - **All else** in such a change is compared from its `based_on`, as ever. A transaction that was put into
    the new category was in front of the person, whichever category that turns out to be.
  - `since` in `numbers` is the version from which the number stands for the other one. Whoever made or kept
    a change at that version or a later one knew that one, and nothing of it is compared from the beginning.
- **R29. What depends on it waits with it.** When a change is set aside, these later ones wait for
  it:
  - each that uses a number it made, or that undoes or redoes it. This goes for one that is a
    conflict already or was dropped too, since it could not be kept alone;
  - each that is `queued` or `sent`, or only waits, where one of the two rests on something that the other
    touches;
  - what depends on those.

  The same goes for a change that is made later on an `offline.db` which still shows the one that
  was set aside. One row can wait for several, one that is a conflict already keeps its own reason,
  and one that was dropped stays dropped. The others are sent. It makes no difference which of several was
  set aside first.

  **What is released goes to the end of the queue,** with all that waits for it, directly or not, in
  the order they had. It goes for `mine`, for what the log releases, and for what waited for a group or
  category that counts as another one (R28). The changes that were made
  in the meantime were made on a budget without it, so it comes after them. An `offline.db` that is served is
  made again then, also while the queue is sent.
- **R30.** A change that is set aside is in no budget once `offline.db` is left or made again. It
  stays in the list, through restarts and updates, until a person settles it or the log brings it.
- **R31.** While the caller of a new change waits for the main server, a refusal goes to that caller
  and the row is removed. A row that was in the list and is refused again after `mine` goes back to
  the list, and whoever chose gets the refusal. Without a caller it is set aside. A caller waits only for a
  change that was made on `kanz.db`, or asked again for one that is being sent (R13).

  The temporary numbers of a row that is removed stand for nothing from then on. Its key is free, and what
  the next change with it makes has other numbers. Whoever still has one of the first finds nothing.

### Interest, limits and dry runs

- **R32. Only the main server adds interest for good.** A copy adds none to `kanz.db`: not when it
  is opened, not when the server swaps to it, and not in the work of each day. The main server adds
  the interest of a month when the month begins, whatever still waits on a copy: a payment that
  comes later leaves it as it is, as when it is entered late on one machine. When a change has a
  `made_on` in a month that has not begun there yet, it adds the interest up to that month first. That
  interest is no reason for `stale`, it is saved together with the change, and a change that is
  refused leaves none. A copy counts that interest too when it compares a change before it is sent (R25), and
  keeps none of it. So a loan that was reconciled on the first, where the month began earlier, does not differ.
  When `made_on` is in a month that is over, each month since that has no interest and should have some
  gets it after the change, as for a loan that is new. Interest that is there stays as it is.
  - **A `reconcile` with a `made_on` leaves out the interest of the months after it.** Whoever looked
    at a loan on 31 January did not see the interest of February, so it is no difference: the
    `reconcile` ends as it would have on that day, with `adjust` and without. Only interest that is
    still as the budget added it is left out. What a person entered or changed counts, and so does
    the interest of the month of `made_on`, whenever it was added. When it still differs without
    `adjust`, it is refused with `differs`, and the sentence says that this interest is not in the
    figure.
  - A `reconcile` marks no transaction. The account keeps the day, which is `made_on`, and the
    balance of that day, so the later interest is not in what was matched.
  - Without a `made_on` all there is counts, as on one machine.
- **R33. Interest that is only on `offline.db` cannot be changed.** It is added there as on a main
  server, also between two queued changes when that file is made again, so that loans look right,
  and it goes with the file. Nothing in the queue can point to it: to edit it, delete it or put it
  in another category is refused, and the sentence says to do it when this machine is up to date.
- **R34. Limits are checked where the assistant runs,** before the change is queued, with the
  changes its connection made in the last hour by `made_at`. The main server has none for a device. Settling a
  conflict is held to none: the change was held to those of whoever made it.
- **R35.** A dry run is answered by the copy and queues nothing. So is every read.

### Two versions of Kanz

- **R36.** `DATA_FORMAT` is one number, for the inputs of the writes and the record of the log. It
  starts at 1 and goes up when either changes. A new version of Kanz alone does not pause syncing.
  `docs/data-format.json` has a hash of what the number stands for: the route and the fields of each
  write, the fields every write takes, and the record of the log with its effect and its rows. The
  test `data_format` in `kanz-commands` fails when one of them is another one and the number is not
  higher. A comment, the order of fields and the name of a type change none.
  [The operations](commands.md#the-data-format) list what the test does not see, such as a limit in
  code.
- **R37.** With two formats nothing is sent in either direction. Both machines go on, and the copy
  queues.
- **R38.** When `queue.db` is opened by a newer version, every row that still has its input is
  brought from format to format, one step for each, whatever its state. It is done in one
  transaction, before anything of the queue is looked at, and after a copy of the file. So `offline.db`
  is made of the rows as they are then. The key
  stays. So one that the main server had saved already is not made again: it is refused there with
  `key_reused`, since it is asked in other words now, and the log ends the row (R17).

  The copy is `queue.db.format-1`, by the lowest format in the rows that are written again, with
  mode 0600 and without a token (R3). It may be the only place that has what was asked first, so no
  copy is ever written over: the next one is `queue.db.format-1-2`. When there is one that has all
  of these rows as they are, no other is made, and a start that fails again and again makes one. It
  is written as `.making` and gets its name when it is whole and on the disk. Every start removes
  what is left of a `.making`, also when it has nothing to convert.

  One that cannot be brought along becomes a conflict with `unreadable`, and keeps its input and its
  format. A row that was dropped stays dropped. `was_sent` keeps that this machine had sent
  it, and a later version knows it by `for_its_format`, whatever words the refusal has. When that one can
  read it, or the same one after somebody went back to an older one, it becomes a conflict with
  `refused`: the budget went on without it, so a person says whether it is still wanted. A row that is
  `unreadable` because its numbers mean nothing any more (R44) stays that.

  The steps are in `crates/kanz-commands/src/formats.rs`, one for each format after the first, and Kanz
  does not build when one is missing. An input that comes back from `applications` (R44) goes through the
  same steps from its own `format`, with `formats::to_this_format`. None leads from the format 0, which
  has names and amounts as somebody wrote them.
- **R39.** From `0005` on, a migration of `kanz.db` gives the same result on every machine and adds
  no version. A copy keeps its file through an update.

### One main server

- **R40.** The replacement count goes up when a copy is promoted and when a backup is restored: to
  one above every count the machine knows of that budget, the backup's and `seen` included. It also goes
  above the count of the old main server when that one comes back with one as high or higher (R41). It is written in `queue.db` first. At each start a main server takes the higher one of `queue.db` and
  `kanz.db` and writes it to both.
  - A count is about one budget. When another budget takes the place of the one here, by joining, by
    restoring or by hand, `replaced` and `seen` both become the count of the new one. The same budget
    keeps the higher `seen`, and `heard`. A count that stayed from the old budget would be told to the main server
    of the new one, and that one would stop for good (R41).
- **R41.** A main server that was told of a higher count makes no change any more, for anyone, also
  after a restart. It answers `replaced` and still reads. It restores no backup of that budget,
  since that would make it a second main server by accident. It becomes a copy with `kanz connect`,
  or the main server again with `kanz promote`.
  - **The machine that took its place tells it.** It says hello to `old_address` with its count as it starts
    and every five minutes, in whatever role it is by then, until the answer is not `current` or is of
    another budget. Then `old_address`, `old_token` and `old_name` are emptied.
  - They are emptied too when one of the two follows the other: when this machine joins that address or a
    main server with that name, and when a machine with that name opens the log here. Two machines that were
    promoted one after the other would otherwise keep each other's address, and stop the wrong one. And when
    another budget takes the place of this one, since a count is about one budget (R40).
  - **It has a count as high or higher,** such as after somebody tried two backups on it before it was given
    up. A count alone does not say who was made the main server last. So `queue.db` keeps in `heard` the
    highest count that another machine told this one, and hello says it. A backup that is restored does not
    raise it. When the answer is `current` and of the same budget:

    | `heard` there | The machine of `old_name` | Another one, or `old_name` is not known |
    |---|---|---|
    | Lower than the count here: it never heard of this machine | The count here goes above the one there, first in `queue.db` and then in `kanz.db`, and it is told at once. So it stops | `two_main_servers` |
    | As high as the count here, and its own count is higher: a person made it the main server after that | This machine stops | This machine stops |
    | As high, and its own count is the same: it joined this one and left again | `two_main_servers` | `two_main_servers` |
    | Not said, by another version of Kanz | `two_main_servers` | `two_main_servers` |

  - **`two_main_servers`:** neither stops, and only a person can say which one stays. `get_sync` says so until
    it is over, and there are two ways out. `kanz promote --yes` once more, on the machine that says so, puts its
    count above both, and the other one stops. Or one of the two joins the other one.
  - **A main server that joins another one of the same budget** may have the higher count. It says hello without
    a count first, since that would stop the other one also when the join is refused. Whoever connects it has
    chosen: what only this one has comes into its list (R44). So it says hello with `Kanz-Joins` then, and the
    one that stays goes above the count it is told. `get_sync` says before what connecting does, and the answer
    says after it how many changes are in the list. A
    machine that was made the main server after the other one is refused, as in
    [Joining](#joining-a-main-server): its `heard` is as high as the count there.
  - **It refuses the token:** nobody can tell it, and it may go on as a main server, or be a copy by now.
    `get_sync` says `old_main_server_refuses` for as long as it answers so. It is asked again like one that is
    silent, and forgotten when it joins this machine.
- **R42.** A copy goes on when hello says `known`, and takes over a higher count. Otherwise it needs
  attention, also when the count is the same. Hello names the version of `kanz.db`, and the one of `queue.db`
  when that is later (R10). **The main server has to know both.** It may have taken the later one back and
  given its number to something else, which nobody here has seen. And the file can be from the history
  before: somebody puts back the one that a join left in `backups/`, and only the later version is of the
  history that the main server has now. When both are known the log goes on after the version of `kanz.db` by
  itself. The log is asked for with both, since a backup can be restored there after hello. Joining goes by
  both too, in its hello and in the file that comes.
  - **A log that is refused with `replaced` is never silence.** The copy says hello again at once, and most
    often that says what changed. When it says that all is well and the log is refused once more, the copy
    needs attention with `replaced`.
- **R43.** A main server makes every change that is `queued` or `sent` in its `queue.db`, in order,
  with their keys and by the same rules. Each is marked `sent` first, as on a copy. It does so at
  each start, when it was a copy before, when a conflict was settled, and when a change that others
  waited for is saved. One that R41 stops makes none.
  - A row that is `sent` may have never arrived: the main server was lost while the change was on its
    way, which is the usual moment to promote. If it did arrive there, both have it under one key
    (R7), and nobody is asked about it when that machine joins.
  - The mark is for a crash after the change is saved. Without it R14 would take the change for one that
    another machine sent. It would count as left out here, and a later change to that record could become a
    conflict with it.
  - **What cannot be made, as on a full disk,** still waits. It is tried again before the next write, so that it
    comes before that one, and at the next start.
  - One that a person just kept does not wait. It is in the list again as it was, with what waited for it, and
    they get the refusal. So it is never made later without a word.
- **R44. A history that is replaced takes its numbers with it.** When a backup is restored, and when
  a machine joins, the records and changes made after the last version with the same stamp lose
  their numbers: the main server will give the same ones to others. In every row that still has its
  input, whatever its state, they become temporary again, in `input` and in `touches`, and
  `based_on` becomes that version when it was later. A pair in `numbers` that pointed to one of them
  is undone, and made again when the history has its key. `history` becomes another text. All of it
  is in the transaction of R4, and the pairs are looked at again at each start.
  - **Which numbers were given later.** A number only goes up. So each one from the first that was given after
    that version on is of a later record or change, and what made it is in the log of the file that goes. It gets
    the temporary number that it had here, or a new one, with the key of the change that made it. When the
    history that comes has that change too, its number there takes the place at once. The number of a note is its
    month, and the settings have one number for good, so those stay.
  - What names nothing from after that version stays queued, and is compared like every other. What does waits
    for the change that made it (R29), which is a conflict with `only_here` by then. What is about something that
    no change made which could be kept, such as interest that the budget added, is a conflict with `unreadable`
    (R21). It says what the person did, so that they can make it again, and `mine` is not among its choices.
  - **Who can say what a number stood for.** The file here, when it has the last version that `queue.db` knows
    of. When it is an older one or one from before the last join, or is lost, nobody can, unless the history that
    comes has that version. See [Joining](#joining-a-main-server).
  - **Another file in the place of `kanz.db` says nothing about this machine.** Somebody may put one there while
    the new budget is on its way (R4). So it is looked at whether the file is still the one that was closed, before
    and after it is read. When it is not, a main server refuses: it stays one, nothing is replaced, and the file
    stays where it is. A copy goes on as with a budget that is lost, and the file goes into `backups/`.
  - **What both have.** A change with its key in both was brought there by another machine. A row of it is
    `dropped`, with the version it has there (R14), and one that has none here gets one when something that was
    made after it waits. So nobody is asked about it, and it covers nothing (R25).
- **R45.** A restored backup takes the later changes away on that machine. A row that was `saved` and whose
  key the backup does not have becomes `dropped` in the same transaction, without a version, so nothing undoes
  a backup by itself. It is taken out of the budget here, so its `until` is set (R25). What waits there stays.
  A row can say that it waits though its change is in the file that goes: Kanz was ended between the two files,
  or could not write `queue.db`. So each is looked for there first, and is over when it is found (R14). The same
  goes for a machine that joins (R44). The copies that are further offer the rest when they connect again. A
  backup without an identity, from before `0004`, takes the one in `queue.db` when its first version has the
  same stamp as that of the budget here. When the budget here is lost or cannot be read, there is nothing to
  compare, and it takes it too. One of another budget is refused on a machine that has a budget. A budget
  that was not started counts as none, as in joining.

### Two files, one server

A server on a copy changes the file it serves while clients ask. The budget on the screen, below, is
the file that is served.

- **R46. No request waits for a swap while it has a file.** A swap waits for the requests that have
  one, so the two would wait for each other. The copy changes files by itself and never inside a
  request:
  - The first change offline: the writes stop, `offline.db` is made of `kanz.db` and all that is in
    the queue by then, and it is swapped to. Then the change takes its file. It looks at the state
    again once it has it, and starts over when the state is another one.
  - From then on a change is made on `offline.db` at once and nobody is asked, also while the queue is sent.
  - A change that comes right after the start waits for the first try, since the main server may be there. On
    a server that stays that is half a second at most, and nothing when an `offline.db` is served: it sends
    the change later by itself. The server of a single `kanz` command waits until the try is over, 3 seconds
    when nobody answers. It has no other time to send anything, and it sends all that waits before the new
    change. A command that only reads asks nobody and waits for nobody.
  - A change that waits for the main server has let go of its file. Its row in the queue is what is
    left of it. For its answer it takes the file that is served then.
  - `connect_main`, `disconnect_main` and `settle_conflict` have no file while they wait for one to
    be replaced or made again.
- **R47. One at a time, on either file.** On `kanz.db` of a copy a change is checked, queued and
  sent before the next one is checked, and `kanz.db` has the one before by then. On `offline.db` it
  is checked, queued and made before the next one is checked. So two changes that are made at once
  on one machine see each other, and the second is refused with `stale` as it would be on a main
  server. A change that waits for its turn is not in the queue yet. When the connection goes, it is
  made on `offline.db` like a new one.
- **R48. The queue is looked at again for the way back.** A write that had its file before the swap can
  still add to the queue. So the swap to `kanz.db` looks once the writes have stopped, and `offline.db` stays
  when something waits. After it the copy looks once more, and only an empty queue makes the state
  `connected`.

  **A copy that serves an `offline.db` is never `connected`.** The server makes one by itself whenever a
  budget is put in its place and something waits (R2), in any state: when `kanz.db` is damaged and the
  connection is cut while a change is on its way, the budget comes again and the copy was `connected` all the
  time. So the copy looks at what is served and not at how it came to that. It is `syncing` then, which
  sends what waits and swaps back. While the main server is away, or a person has to look, an `offline.db`
  stays, also when nothing waits any more. It shows the same as `kanz.db` then, and ends as soon as hello
  fits.
- **R49. `based_on` is a version of one file.** The snapshot and every other answer say with
  `Kanz-Opened` which file they are of, at both addresses. That is the file the answer was read from, also
  when another one is served before the answer goes: a version with the name of another file could let a
  change through over something nobody saw. A 401 does not, since it goes to somebody
  who may be a stranger. A client sends it with each write, with the value it had
  when the form was opened. Another file is no reason to refuse. The records are compared, from this
  version on:

  | The form was opened on | The file now | Compared from |
  |---|---|---|
  | any file | the same one, also when the server was started again | `based_on` |
  | `kanz.db` | an `offline.db` | `based_on`: both are the same up to there |
  | an `offline.db` | `kanz.db`, or another `offline.db` | the version of `kanz.db` it was made from |
  | a file of another history (R50) | any | not at all: refused with `stale` |

  The number alone decides the first three, since the versions of `offline.db` have a range of their
  own (R20). The last one goes for every write, also one that only adds or has no `based_on`: its
  numbers may stand for other records by now (R52). The page then loads again and closes the form,
  since its record may be another one. It always says so in the notice, and also when a write or
  something that was typed is lost with it. An undo or a redo with `based_on` is compared like every
  other change, for each record it would touch. What was done with the change itself is left out, when
  the caller named it: who undoes a change that was undone and redone has it in front of them. The
  page names it also for an Undo or a Redo right after a write of its own, and sends the version of
  that write when it is the later one. A dry
  run is refused for another history too, but does not compare `based_on`.
- **R50.** `Kanz-Opened` is `<history>-<random>`. The first part is `history` in `queue.db`, and the
  second another text each time a file is served. The server compares the first part only. It is
  kept on the disk and outside the budget file, so it is right after a restart, and a file that is
  brought back cannot bring an old one. A restored backup, a join that leaves the last stamp behind
  and another budget make a new one. A swap, a download of the same history and `kanz promote` keep
  it. `history` is random on each machine, also for the same budget. So a copy compares the
  `Kanz-Opened` of a client itself and never hands it on to its main server, which would take it for
  another history and refuse the write.
- **R51.** An answer to a write is for the budget it was made on. When a client has loaded another
  one by then, the write is over for it, and it leaves the patch and the version of the answer out.
  The snapshot has the change, or the stream brings it. The same goes for an answer of a file that it
  has not loaded yet: it loads the budget then, without waiting for the stream to say so. A retry whose
  first answer is found in `kanz.db` while another file is served (R13) has the numbers of `kanz.db`,
  so its `Kanz-Opened` is `<history>-before`, which is the name of no file.
  That history is the one that the request came to. When the machine joined another budget while the retry
  waited, the answer is of the new one all the same, and what is made after it on the old numbers is refused.
- **R52. Where a number can stand for another record.** Only between two histories, and never
  between the files of one:

  | The file before | The file after | Can a number clash |
  |---|---|---|
  | `kanz.db` | `offline.db` | No. What is made offline has temporary numbers (R20) |
  | `offline.db` | `kanz.db` | No. A temporary number becomes its real one (R22) |
  | `offline.db` | the next `offline.db` | No. Each change keeps its numbers (R20) |
  | `kanz.db` | a download that has its last stamp | No. One history gives a number once |
  | `kanz.db` of a copy | the same file after `kanz promote` | No. It is the same history |
  | `kanz.db` | a download without its last stamp | Yes, those given after the last common version |
  | `kanz.db` | a restored backup | Yes, those given after the backup |
  | `kanz.db` | another budget | Yes, all of them |

  A server accepts a write for another file in the rows that say no, since the record is the same
  one, and refuses it in the rows that say yes (R49).
- **R53. A write without `Kanz-Opened` is for the file that was served when it came.** So one that
  waits behind a swap is never made on another record. While `kanz.db` is replaced none is served, and
  one that comes then is for the one before. An empty one counts as none. One that cannot be
  read, or two of them, names no history, and the write is refused with `stale`. `kanz mcp` keeps the
  name in the last answer that was no refusal and sends it with each write. A refusal does not count,
  or the same write would get through the second time, on another record. The first answer of another
  history says so to the assistant in `budget_replaced`, so that it reads again what it had before.
  A script that keeps numbers has to read them again after a backup was restored or the machine
  joined another main server. Nothing tells the server how old they are.

## The states of a copy

| State | On the screen | A write |
|---|---|---|
| `connected` | `kanz.db` | is made there, and the caller waits for the log |
| `syncing` | `offline.db` when there is one, else `kanz.db` | on `offline.db` it is answered with `queued`. On `kanz.db` the caller waits for its turn |
| `offline` | `offline.db` when there is one, else `kanz.db` | makes `offline.db` when there is none, and is answered with `queued` |
| `needs_attention` | as in `offline` | as in `offline` |

A copy starts in `offline`, with a `try` at once. The state is not kept on the disk.

After every `connect_main` and `disconnect_main`, also after one that failed, the follower reads from
`queue.db` whom this machine follows, and drops the connection and what it knew. A join may be decided
although its answer was a refusal (R4). When it is still the same join, hello is said at once and nobody is
told. While `queue.db` or the budget cannot be read it looks again every 2 seconds. It looks as often
whether the computer slept, and then says hello at once, and whether `kanz.db` is still there and whole
(R4).

`crates/kanz-sync/src/states.rs` decides it, and nothing else does. It has no input, no output and no
clock: a state, an event and the time go in, and the next state and what to do come out. A state is an
`enum`, and no `match` on one has an arm for "the rest". So whoever adds one is asked by the compiler
what it means at each place. `tests/states.rs` reads the tables below and holds it against them.

`offline.db` is made at the first change that needs it, when the connection goes while one waits, or at a
start with something in the queue. So someone who only looks pays nothing. It goes when nothing waits any more (R48). An `offline.db`
that is not served any more is over: it is deleted when `kanz.db` can be read (R2), and the next one is made
new. A swap sends `restart` to the page, which reads the budget again.

| Reason of `needs_attention` | What to do | Tries by itself |
|---|---|---|
| `other_format` | Update the machine that is behind. The sentence names it. A newer file counts too when it has to be downloaded | every 30 seconds |
| `other_budget` | Correct the address, or connect again and choose which budget to keep | every 30 seconds |
| `replaced` | Connect to the new main server, or to this one again | every 30 seconds |
| `disk_full` | Make room on the machine it names | every 30 seconds, once a megabyte can be written here |
| `revoked` | Make a new file on the main server with `kanz devices add`, and connect with it | no |
| `unable` | Look that the data folder may be written to and that the disk works, then sync now | every 30 seconds it says hello, and goes on when it can. A main server that made the whole file for nothing makes another one only when somebody asks. So does one whose file was lost here a second time within 24 hours (R4) |
| `damaged` | Run `kanz check` on the main server | every 30 seconds it says hello. It goes on once hello names another version or another count than when it broke, or when somebody asks |

When several are true, the first in this order is named: `revoked`, `other_budget`, `other_format`,
`replaced`.

| Event | When |
|---|---|
| `try` | It is time to try again, the computer woke up, or `sync_now` was asked |
| `fits` | hello was answered: this budget, this format, `current` and `known` |
| `unfit` | hello was answered, and one of these is not so. When the log or a write is refused for one of them, the connection counts as broken, and hello says what it is. A log or a file that is refused with `replaced` twice in a row is `unfit` too, whatever hello said (R42) |
| `unauthorized` | Anything was answered with 401, in the words of Kanz |
| `silent` | For 3 seconds nothing came: no beat, or no answer to hello or to a change, or hello was answered with something else than Kanz answers, or anything was answered with `busy`. A connection that broke is made again within them, with hello first, and nobody is told of it. It waits a quarter of a second before each. The fourth log in a row that ends before it said anything whole, a change or a beat, counts as `silent` too |
| `record` | The log brought a change, and it is the next one |
| `gap` | The log brought one that does not fit `kanz.db`, or `kanz.db` is missing or damaged, also when it was just downloaded |
| `broken` | A file that was just downloaded does not pass `check`, or the log does not fit it while it is as it came, or the log brought `event: damaged`. Or it was `damaged` before, nobody asked, and hello names the same version and count as then: `fits` would only lead there again |
| `write` | A change is made on this machine |
| `saved` | The change on its way was answered: saved |
| `refused` | It was answered with a refusal that is no other event here |
| `stale` | It was answered with `stale` |
| `fault` | It was answered with a 5xx other than 507 and `busy` |
| `full` | The disk is full here, or the main server answered 507 |
| `unable` | A file on this machine cannot be read or written, and the disk is not full. Or `kanz.db` came again less than 24 hours ago, and is lost once more. It says nothing about the main server, so it is not `silent`. What failed on an `offline.db` that is not served any more does not count: another one was made |
| `able` | This machine could not write, and now it can: a change was made on `offline.db` or that file was made, or the disk that was full has a megabyte again as hello is said |
| `empty` | `kanz.db` has the version hello named and no row is `queued` or `sent`, while `offline.db` is served |
| `done` | The same, while `kanz.db` is served |
| `ahead` | An `offline.db` is served, however that came. It is looked at while the copy is `connected`, before anything is sent and at the latest every 2 seconds |
| `mine` | A conflict, or a change that was dropped, was settled with `mine`. Or the log let go of changes that waited for the one it brought (R29) |
| `theirs` | A conflict was settled with `theirs` |
| `connect` | `connect_main` is done |
| `disconnect` | `disconnect_main` is done, or the copy was promoted |

Tries come after 1, 2, 5 and 10 seconds, then every 30. The connection is closed on every move to
`offline` and to `needs_attention`, so an answer that comes later is not read. The pairs that cannot
happen are in the table with what is done should they come all the same.

| State | Event | Next state | What is done |
|---|---|---|---|
| `connected` | `try` | `connected` | Nothing is needed. `sync_now` is answered |
| `connected` | `fits` | `connected` | After a short cut. The log is opened after the last version. A change on its way is sent again if the log did not bring it. When `kanz.db` is missing or damaged it is downloaded first (R4) |
| `connected` | `unfit` | `needs_attention` | As for `silent`, without the next try |
| `connected` | `unauthorized` | `needs_attention` | As for `silent`, without the next try |
| `connected` | `silent` | `offline` | When a change is on its way, the copy makes `offline.db` with it and swaps. Then the caller is told `queued` (R46). The next try is in a second |
| `connected` | `record` | `connected` | It is written to `kanz.db` and sent to the page. If it has the key of a row, that row is saved and its caller answered |
| `connected` | `gap` | `syncing` | The file is downloaded again (R4) |
| `connected` | `broken` | `needs_attention` | The main server cannot read its own history. As for `silent`, without the next try. The old file stays |
| `connected` | `write` | `connected` | When its turn comes it is checked on `kanz.db`, queued and sent (R47) |
| `connected` | `saved` | `connected` | Nothing. The log brings the change |
| `connected` | `refused` | `connected` | The caller of a new change gets the refusal and the row goes. Otherwise it is set aside (R31) |
| `connected` | `stale` | `connected` | The write is checked again from the start, the caller's own `based_on` too, as soon as `kanz.db` is past the version it was sent with. That may already be so |
| `connected` | `fault` | `connected` | It is sent again. The third time it is as `refused` |
| `connected` | `full` | `needs_attention` | A change that is not in the queue is refused. When one is on its way, as for `silent`, without the next try. When it is the disk here that is full, its caller is told `queued` all the same |
| `connected` | `unable` | `needs_attention` | As for `silent`, without the next try. A change that cannot be written to the queue is refused |
| `connected` | `able` | `connected` | Cannot happen: it comes from an `offline.db`, and with one of those the copy is `syncing`. Nothing |
| `connected` | `empty` | `connected` | Cannot happen: with an `offline.db` it is `syncing`. It is left |
| `connected` | `done` | `connected` | Nothing |
| `connected` | `ahead` | `syncing` | What waits is sent, and the server swaps to `kanz.db` after it (R48) |
| `connected` | `mine` | `syncing` | The rows go to the end of the queue and are sent |
| `connected` | `theirs` | `connected` | The rows are dropped |
| `connected` | `connect` | `syncing` | It starts with the new main server |
| `connected` | `disconnect` | none | The machine is a main server. It makes what is `queued` or `sent` itself (R43) |
| `syncing` | `try` | `syncing` | Nothing. It is under way |
| `syncing` | `fits` | `syncing` | After a short cut. The log is opened after the last version, and a change on its way is sent again if the log did not bring it |
| `syncing` | `unfit` | `needs_attention` | The rest stays queued, in its order. When `kanz.db` is served and something waits, `offline.db` is made as from `connected` |
| `syncing` | `unauthorized` | `needs_attention` | The same |
| `syncing` | `silent` | `offline` | The same. An `offline.db` that is served stays |
| `syncing` | `record` | `syncing` | It is written to `kanz.db`. If it has the key of a row, that row is saved, its numbers are paired (R21), and the next row is compared and sent |
| `syncing` | `gap` | `syncing` | The file is downloaded again (R4). The queue stays |
| `syncing` | `broken` | `needs_attention` | The old file stays |
| `syncing` | `write` | `syncing` | On `offline.db` it goes to the end of the queue. On `kanz.db` it waits for its turn (R47) |
| `syncing` | `saved` | `syncing` | Nothing. The log brings the change |
| `syncing` | `refused` | `syncing` | It is set aside with what depends on it, and the next one is sent. The caller of a new change gets the refusal and the row goes (R31) |
| `syncing` | `stale` | `syncing` | It is compared again as soon as `kanz.db` is past the version it was sent with. That may already be so |
| `syncing` | `fault` | `syncing` | It is sent again. The third time it is as `refused` |
| `syncing` | `full` | `needs_attention` | As for `unfit`, and as from `connected` when it is the disk here |
| `syncing` | `unable` | `needs_attention` | The same |
| `syncing` | `able` | `syncing` | Nothing |
| `syncing` | `empty` | `syncing` | The server swaps to `kanz.db` and deletes `offline.db`, unless something came in meanwhile. The queue is looked at again (R48) |
| `syncing` | `done` | `connected` | The changes that wait for their turn go on |
| `syncing` | `ahead` | `syncing` | Cannot happen: only a `connected` copy looks for it. Nothing, since it is under way |
| `syncing` | `mine` | `syncing` | The rows go to the end of the queue. If there is an `offline.db`, it is made again |
| `syncing` | `theirs` | `syncing` | The rows are dropped. If there is an `offline.db`, it is made again |
| `syncing` | `connect` | `syncing` | It starts again with the new main server |
| `syncing` | `disconnect` | none | As from `connected` |
| `offline` | `try` | `offline` | hello is sent |
| `offline` | `fits` | `syncing` | The file is downloaded when there is none. The log is opened. When it has reached the version of hello, the queue is sent |
| `offline` | `unfit` | `needs_attention` | The queue stays |
| `offline` | `unauthorized` | `needs_attention` | The same |
| `offline` | `silent` | `offline` | The next try is set |
| `offline` | `record` | `offline` | Cannot happen: the log is closed. It is left, and comes again with the next log |
| `offline` | `gap` | `offline` | Only a `kanz.db` that is missing or cannot be read. It is downloaded after the next `fits` (R4) |
| `offline` | `broken` | `offline` | Cannot happen: nothing is downloaded. It is left |
| `offline` | `write` | `offline` | When there is no `offline.db`, it is made and swapped to first (R46). Then the change is checked on it, queued, and made on it |
| `offline` | `saved` | `offline` | Cannot happen: the connection is closed. It is left, and the log brings the change |
| `offline` | `refused` | `offline` | Cannot happen. It is left: the change is sent again and refused again |
| `offline` | `stale` | `offline` | Cannot happen. It is left in the same way |
| `offline` | `fault` | `offline` | Cannot happen. It is left in the same way |
| `offline` | `full` | `needs_attention` | The change that found it full is refused |
| `offline` | `unable` | `needs_attention` | It could not even look at what it has. A change that cannot be written to the queue is refused |
| `offline` | `able` | `offline` | Nothing |
| `offline` | `empty` | `offline` | Cannot happen without hello. It is left |
| `offline` | `done` | `offline` | Cannot happen without hello. It is left |
| `offline` | `ahead` | `offline` | Cannot happen, as for `syncing`. Nothing, since it ends once hello fits |
| `offline` | `mine` | `offline` | The rows go to the end of the queue. `offline.db` is made, or made again |
| `offline` | `theirs` | `offline` | The rows are dropped. `offline.db` is made again |
| `offline` | `connect` | `syncing` | It starts with the new main server |
| `offline` | `disconnect` | none | As from `connected` |
| `needs_attention` | `try` | `needs_attention` | hello is sent |
| `needs_attention` | `fits` | `syncing` | What was wrong is over. As from `offline` |
| `needs_attention` | `unfit` | `needs_attention` | With the reason of now |
| `needs_attention` | `unauthorized` | `needs_attention` | With `revoked` |
| `needs_attention` | `silent` | `needs_attention` | The reason stays: it is not over because nobody answers. What this machine could not do is over with `able` |
| `needs_attention` | `record` | `needs_attention` | Cannot happen: the log is closed. It is left |
| `needs_attention` | `gap` | `needs_attention` | As from `offline` |
| `needs_attention` | `broken` | `needs_attention` | Nothing has changed on the main server since. The next try is set |
| `needs_attention` | `write` | `needs_attention` | As from `offline`. When the disk here is full it is refused |
| `needs_attention` | `saved` | `needs_attention` | Cannot happen: the connection is closed. It is left |
| `needs_attention` | `refused` | `needs_attention` | Cannot happen. It is left |
| `needs_attention` | `stale` | `needs_attention` | Cannot happen. It is left |
| `needs_attention` | `fault` | `needs_attention` | Cannot happen. It is left |
| `needs_attention` | `full` | `needs_attention` | With `disk_full` |
| `needs_attention` | `unable` | `needs_attention` | With `unable` |
| `needs_attention` | `able` | `offline` | After `disk_full` here and after `unable`, which are over. A try comes in a second. Every other reason stays |
| `needs_attention` | `empty` | `needs_attention` | Cannot happen without hello. It is left |
| `needs_attention` | `done` | `needs_attention` | Cannot happen without hello. It is left |
| `needs_attention` | `ahead` | `needs_attention` | Cannot happen, as for `syncing`. Nothing |
| `needs_attention` | `mine` | `needs_attention` | As from `offline` |
| `needs_attention` | `theirs` | `needs_attention` | As from `offline` |
| `needs_attention` | `connect` | `syncing` | It starts with the new main server |
| `needs_attention` | `disconnect` | none | As from `connected` |

## When something fails

The steps of a write that waits for the main server: **1** check and make exact, **2** queue it as
sent, **3** send, **4** the main server saves and answers, **5** the log brings it to `kanz.db`, **6** the
caller is answered, **7** the row is saved. One that had to wait is queued in 2, and marked as sent in 3
before it goes. Offline they are 1 and 2, then **3** make it on `offline.db` and **4** answer.

The disk is waited for four times before 6: for the row, for the main server, for the version that
`queue.db` knows first (R10), and for `kanz.db`.

| Failure | What is on the disks | What happens |
|---|---|---|
| Crash before 2 is done | Nothing | The caller got no answer. When it asks again with its key, the change is made |
| Cut before sending | `queued` | It is made on `offline.db`, answered with `queued`, and sent when the main server is back |
| Cut while sending | `sent`, nothing on the main server | The same. It is sent again with the same key |
| Cut before the answer | `sent`, saved on the main server | The log brings the key and the row is saved. If it is sent again first, the main server answers with the first result and writes nothing |
| Crash between 3 and 5 | `sent` | At the start it is as after a cut |
| Crash while several changes of the log are written | `queue.db` knows the last version, and `kanz.db` has all of them or none | The log goes on after what `kanz.db` has |
| Crash between 5 and 7, before the caller was answered or after it | `sent`, and `kanz.db` has it | At the start its key is found in `kanz.db` and the row is saved. The caller asks again with its key and gets the answer |
| 7 cannot be written, as on a full disk | `sent`, and `kanz.db` has it | Nobody hears of it. It is written with what comes next, or found at the next start |
| Crash offline, between 2 and 4 | `queued` | `offline.db` is made again with it |
| No room for `offline.db`, or it cannot be made | `queued` or `sent`, or nothing of a new change | Whoever waits for a change that is in the queue is told `queued`, without a number. A new one is refused. The file is looked at again after each try, and then what waits is shown |
| Offline, the change is queued and cannot be made on `offline.db`, or cannot be read there | `queued` | The same (R12). The file is made again before the next change |
| `kanz.db` came again and cannot be opened, as when something else has the name of `offline.db` | `queued` or `sent` | Whoever waits is told `queued`, without a number: `queue.db` says what the change did (R12). The budget is tried again every 2 seconds |
| Power cut on the copy | Every row, and every change the log brought: both files are written in full (R8) | As after a crash |
| `kanz.db` of the copy is lost | `queue.db` has the rows, and the last version with its stamp | It is downloaded again. When the main server does not have that stamp, see [Joining](#joining-a-main-server) |
| The same while an `offline.db` is served | The same, and the `offline.db` is the last whole budget | It is served on, and changes are made on it. A start keeps it under a name of its own (R2), and has no budget until the main server answers |
| `queue.db` of the copy is lost | `kanz.db` | What was not sent is lost. The machine is a main server with a new name, and `kanz connect` makes it a copy again |
| The main server is lost for good, and this copy is promoted | `queued`, and `sent` for the one that was on its way | This machine makes both, in their order and with their keys (R43) |
| Refused, the caller of a new change waits | The row is removed | The caller gets the refusal |
| Refused later | `conflict` | It is set aside with what depends on it, and the rest is sent |

## The hard places

Each was walked through the table above.

- **The lost answer.** The log is still open: `record`, and the caller is answered from `kanz.db`.
  The log is lost too: `silent`, `try`, `fits`, `record`, `empty`, `done`. The change is in History
  once (R12 to R15).
- **Sent again after the record was changed again.** The main server knows the key before it looks
  at `based_on`. It answers with the first result and writes nothing, and the later change stands.
  The copy takes the record from the log, where the later change comes after its own (R15).
- **A late request.** A change that was cut may still reach the main server after the copy has said
  hello again. The key makes the second one harmless. When something was saved there since, the late
  one is `stale` and does nothing (R26). When the copy set the change aside and the late one was
  made all the same, the log takes it out of the list (R14).
- **The main server is changed all the time,** by an import or an assistant. Each `stale` means that
  another change was saved there, and the next try has that one. The queue goes slower and nothing
  is wrong. A copy follows as fast as it can work the changes out, since it writes those that came together
  at once (R10). A change of its own is only sent when nothing of the log waits to be read, because it would
  be `stale` for sure. So the queue goes on once the changes there come more slowly than one round to the
  main server takes: from `kanz.db` to the main server, which compares it, and back.

  Measured on a copy where one wait for the disk takes 19 ms: it takes in 1 000 changes that came together
  in about a second. With 40 changes a second on the main server it stays a fifteenth of a second behind. One
  round takes about as long there, since the disk is waited for twice for the log and once for what the
  change does now. So with 10 changes a second a change of its own is saved after about a tenth of a second,
  and with 15 it waits until they come more slowly.
- **An update between sending and the answer.** The row is brought to the new format and sent with
  the same key. A main server that has it answers `key_reused`, and the log brings it (R17).
- **A change made while the queue is sent.** It is made on `offline.db`, with the `based_on` that
  budget was made from, and goes to the end. `empty` comes only after it is sent too.
- **A change made while the server swaps back.** It had `offline.db` before the swap: it is in the
  queue, and its caller was told `queued`. The look after the swap finds it and it is sent, and
  until then the state is `syncing` (R48). It came during the swap: it waits, gets `kanz.db`, and is
  sent in its turn. When the connection goes just then, a new `offline.db` is made with it.
- **A form that was open during a swap.** It is compared from the last version that both files have
  (R49). When this machine changed the same record in between, it can be refused although the person
  had seen that. It is never let through over something they had not seen.
- **A write that waits behind a swap.** It names category 5. When both files have the same history,
  5 is the same category and it is made. When the history was replaced, it is refused, because 5 may
  be another one (R49, R52, R53).
- **A retry on the other side of a swap.** The first try was made on `offline.db` and the retry
  comes to `kanz.db`. Its key is in `queue.db`, or in `kanz.db` once it was sent, so it gets the
  first answer and nothing is made twice (R13).
- **An app that is revoked while offline.** It is revoked in `queue.db`, the only place where a
  server looks. The swap back to `kanz.db` changes nothing about it (R3).
- **The connection goes while the queue is sent.** `silent`. The rest is queued, in its order. What
  was saved is found by its key, and its temporary numbers have their real ones by then.
- **Undo of a change that is still queued.** Both are sent, first the change and then its undo with
  the real number (R21). Both are in History, as they would be on one machine. When the change is
  set aside, its undo waits with it, and `theirs` drops the two.
- **Undo with no number.** It takes the change that was the latest on the machine where it was
  asked, whatever came to the main server since (R18). The latest is the one that was made last, and not the
  one with the highest number: a change that a person keeps is made again on `offline.db`, last of all and with
  the number that it had (R20, R29). So an undo right after `mine` takes back what was kept, there and on the
  main server, and History has it first. When someone else changed what it would give
  back, or what it would take with it, that is a conflict (R24, R25).
- **`based_on` for what adds and what replaces.** Adding 50 to a category on both machines adds
  both. Setting it to 300 on one and 450 on the other is a conflict. Setting it on one and adding on
  the other is a conflict when the one that sets is sent last, and otherwise both stand.
- **A change of its own in between.** Two edits of one transaction, both queued, do not conflict
  with each other: whoever made the second had the first in front of them (R25). When the first is
  set aside, the second waits with it (R29). When `mine` puts the first over the change of somebody else,
  nobody is asked about that change again for the second.
- **Two changes of this machine that never saw each other.** The first waits for something that was set aside,
  and the second changes the same record without it. When the first is released it is compared with the
  second, as with the change of somebody else (R25). It is the same the other way round when another machine
  sends the first one. After `mine` nobody is asked: the second was in `theirs`, and the person chose over it.
- **A choice right before a crash.** Each choice is one transaction in `queue.db`. After it the change is
  queued or dropped, and the next start sends it like any other. Whoever asks again is told that there is no
  such conflict any more.
- **One change waits for two.** A transaction was made here, and so was a category, and a third
  change puts the one in the other. Both are set aside. The person keeps the category: the third
  change stays in the list, since the transaction is not there yet. Then they keep the transaction,
  and the third goes with it.
- **Interest.** The month begins while the copy is offline: it sees its own interest, which cannot
  be edited (R33). The main server adds its own, the log brings that, and the first goes with
  `offline.db`. It may differ by the payments that were still queued. Interest conflicts with
  nothing (R25, R32).
- **Two copies make the same change.** The same new title for a transaction: the second has nothing
  left to do. The same transaction deleted on both: the same. The same new category: one category,
  and what each put in it (R28). The same new transaction: two transactions, since nobody can tell
  one purchase entered twice from two. The same account: the second is refused for its name, with
  what depends on it. `next` says to rename the first one, and then to keep mine.
- **A backup is restored on the main server.** The count goes up. A copy that is no further than the
  backup goes on. One that is further needs attention with `replaced`, also when the file was put
  back by hand and the count is the same, since its last stamp is not there. Connecting again puts
  the changes that only it has in the list of conflicts. What was queued stays queued, and is sent, as long as
  it has nothing to do with what was made after the backup. The rest waits for that in the list, and is made
  with it (R44).
- **An old main server comes back.** The new one keeps its address and tells it, so it stops (R41), also when
  a backup was restored there and it counts more. Until then both make changes: who promotes a copy is told to change nothing there.
  Its copies hear of it from its hello, where `current` is false. When it joins, what only it has
  becomes conflicts, and what a copy had sent to it without an answer is known by its key.
- **One lost change in two lists.** A copy of the old main server has its changes too, so both
  machines offer them. The key is the same on both (R7). When one keeps it, the log takes it out of
  the list of the other, and a main server takes it out of its own (R14). When both keep it, it is
  saved once. When one keeps it and the other drops it, it is kept.
- **A number that comes back.** After a restored backup the main server gives number 512 to another
  transaction. A change that waited for the old 512 has a temporary number by then, and never
  touches the new one (R44).
- **Two copies are promoted.** Both have the same count, and their stamps differ. No copy goes from
  one to the other unnoticed. When one of them gets to the other at the address of the old main server it
  leaves it alone, and says `two_main_servers` (R41). A person says which one stays. When none of them gets to the
  other nobody notices.
- **The disk is full.** On the copy, a change is refused before anyone is told that it is safe. One
  that is on its way is in the queue already, so its caller is told `queued`. On the main server,
  the change stays in the queue.

## The first time

One computer has the budget, and another one is going to be the main server. Both have this version
of Kanz or a later one, so that the file has its identity. The guide for a person is
[`guides/main-server.md`](../guides/main-server.md).

1. On the computer with the budget: stop Kanz, make a backup with `kanz backups make`, and bring the
   file to the other machine.
2. On the other machine, where no budget was started: `kanz backups restore <file>`. It keeps the
   identity and the count goes up. It is the main server. No connected app came along, and nothing
   that belongs to the first computer. Then `kanz service install`, so that it runs with nobody signed
   in. It is refused where there is no budget: a new one would be in the way of the backup.
3. There, turn on the network address, and run `kanz devices add laptop --to laptop.kanz`.
4. Bring that file to the first computer, and run `kanz connect laptop.kanz`. It joins as below. Its
   connected apps stay, because they are in its own `queue.db`.

A change that is made on the first computer after the backup is not lost: it comes up in the list of
conflicts with `only_here`. To have none, stop there until step 4. Without the higher count both
machines would be a main server for good. The first computer hears of it in step 4 at the latest.

A budget is never brought by copying the whole data folder. `queue.db` would come along, and two
machines would have one name.

## Joining a main server

`connect_main`, on any machine.

1. The file is read, and hello is sent with the headers of the budget here. Another format, a
   machine that is not `current` or has no budget, and a wrong token are refused, and nothing
   changes. So is a main server with the name of this machine: it is this very machine, or its data
   folder was copied. `next` says to begin on one of the two with an empty data folder, and to keep
   the old one. When the count here is the higher one, the other machine stops (R41), and it is
   refused too. It is not when this machine is a main server that never heard of the count there: the person
   chooses between the two then (R41). This machine can be a copy that heard of a newer main server, so `next` never says to
   run `kanz promote`: it says to make the file on the machine that is the main server now.
2. What is on this machine:
   - **No budget, or one that was not started:** nothing to ask.
   - **Another budget:** refused with `needs_choice`. The message says how many accounts and changes
     it has, how many changes wait in its queue, how many conflicts are not settled, when it was
     last changed, and where it would be kept. What waits is not in the file that is kept (R1), is
     never sent, and leaves the list, and the message says so. To keep it, the person disconnects
     first: the changes are then made in the budget here. With `replace` it goes on: `queue.db` is
     copied beside the replaced file under the same name, with mode 0600 and without the tokens for other
     machines, and the queue here starts empty. The answer says where both are.
   - **Another budget whose file is missing or damaged:** the file is no reason to ask, since nobody can
     keep what is lost. What waits in `queue.db` is one: with something queued or not settled it is
     `needs_choice` all the same. The message says so in the place of the accounts and changes. There is
     no budget to make the changes in, so `next` says to get it from its own main server again first.
     With `replace` it goes on, and the queue is kept also when there is no budget file to keep.
   - **The same budget:** nothing to ask either, since nothing is lost: what only it has comes into the
     list of conflicts, and the file is kept in `backups/`. The answer says how many changes that are, in
     `only_here`. When the file of a main server cannot be read, it is refused and nothing changes: nobody
     would hear of what only that one had. A copy whose file is lost gets the budget all the same.
3. The file is downloaded beside `kanz.db`, and checked. When hello said `known` and
   `kanz.db` can be read, this is not needed: one transaction in `queue.db` writes the address, the
   token, the count, and the last version of `kanz.db` with its stamp, and the machine is a copy.
4. From here on it is the replacement of R4. Nothing is served, so no write can come between the
   comparison and the new file. A change of the same budget that was made since hello was said is one of
   those that only it has. A budget that was started here since then is another one: the answer is `stale`, and
   nothing is done, but with `replace`. When the budget here is to stay as it is, and was changed since, 1 to 3
   are done again, three times. All that is needed of the file here is read first. The one transaction in
   `queue.db` does all of this:
   - The last version with the same stamp in both files is found. The numbers given after it become
     temporary (R44).
   - Each application after it that has a key, and whose key the downloaded history does not have,
     becomes a conflict with `only_here`, with its own key and before the rows that are there. An undo
     that took later changes with it is several applications and one change. Its
     `based_on` is the last version with the same stamp, unless it has an earlier one. If it
     has a row here already, that row is used, and loses its version. One from before `0004` has no
     `input`: it is `unreadable`, with `old/<stamp>` as its key.
   - What depends on one of these waits with it (R29).
   - The address, the token, the count and the last version with its stamp are written. **With this
     transaction the machine is a copy.**
5. The downloaded file takes the place of `kanz.db`, and the server goes on.

When `kanz.db` was lost here and the main server does not have the stamp in `queue.db`, there is
nothing to compare with, and nobody can say which real numbers still mean the same. Every row that
still has its input and names a real number becomes a conflict with `unreadable`. The others name
only what was made here, and are compared from the beginning: their `based_on` becomes 0. Every pair
in `numbers` is undone, and made again when the new history has its key. A `saved` row with a
version whose key is not in the new history becomes `unreadable` too, so that the person hears of
it. It has no input any more.

The same goes for a backup that is restored where `kanz.db` cannot be read. Only the `saved` rows
that the backup does not have become `dropped`, as after every restored backup (R45).

After a crash before the end of 4 the machine is what it was. After it, the next start finishes 5.

`disconnect_main` is one transaction too: the address and the token go. The server then makes what is
`queued` or `sent` on `kanz.db` (R43) before it serves it. Without a `kanz.db` that can be read it is
refused, as `kanz promote` is.

When `kanz.db` is older than what the machine had (R10), it never gets the rest now, and gives those numbers
to something else. So the same transaction sets aside what waits and was made on a later version, with
`unreadable`, and undoes each pair in `numbers` from after the version of `kanz.db` (R44). This goes for the
versions of an `offline.db` too, so a form that was opened there is compared from the beginning.

## Making a copy the main server

`kanz promote`, on the copy, on its files and under the lock.

1. It finishes a replacement that was not finished (R4). A copy without a `kanz.db` that can be read
   cannot be promoted. The refusal says where a whole budget is kept, when there is one (R2).
2. It says hello to the main server, and says when the copy last synced, how many changes are queued and
   how many conflicts there are, and what the main server has that is not here. **Without `--yes` it ends
   here** with the code `needs_choice` and nothing changed. When the main server answers, `--yes` is not
   enough: it needs `--even-if-it-answers` beside it. With `--json` the refusal has all of this in `about`, so
   that an assistant can show it to the person. An answer is anything but silence, also a refused token, a 503
   and what is not of Kanz. It says when the token is refused: that machine cannot be told then.
   After a power cut `queue.db` can know of versions that `kanz.db` does not have (R10). It says how many
   are missing for that, since the copy was synced and does not have them.
3. `kanz.db` is copied to `backups/`.
4. One transaction in `queue.db`: the count goes up (R40), the count of a main server that answers
   included, and the address, the token and the name of the main server become `old_address`, `old_token`
   and `old_name`. What was made on a later version than `kanz.db` has is set aside, and its pairs in
   `numbers` are undone, as when a copy [leaves](#connect_main-and-disconnect_main). **With this the machine is the main
   server.**
5. It writes the count to `kanz.db`, and makes what is `queued` or `sent` (R43). Conflicts stay in
   the list.
6. It tells the old main server (R41), at once and from then on as a server runs here, and says what to do
   next.

| Killed | What the next start finds |
|---|---|
| Before 3 | A copy, and nothing changed |
| Between 3 and 4 | A copy, with one more backup. It tells no one of a higher count |
| After 4 | The main server. It does 5 before it answers anyone, and then goes on with 6 |

Somebody can put another file in the place of `kanz.db` meanwhile, as in R4. The file is looked at right before 4,
and the machine stays a copy then. When it comes between 4 and 5 the machine is the main server: nothing is
written to that file, and what waited goes on waiting. Whatever raises the count later looks at the file first
too, so that no count goes up in `queue.db` for a budget that is not there (R40).

`kanz promote` once more does what is left too, and says what to do next. On a main server that has nothing
left it changes nothing and says so. The count goes up once. Only with `two_main_servers` and `--yes` it goes up
again (R41). When it hears that a person made the old one the main server again, this machine stops (R41). It
says that, and how to connect here or to take the place once more.

Nothing moves with the role: the name, the connected apps and the queue are where they were. On a main server
that was stopped (R41) `kanz promote` does the same, without an old address. It does not know where the one
is that took its place, so it says that this one has to be connected here. The other copies need a file of
`kanz devices add` from the new main server each: tokens never go from one machine to another. They connect
and keep their queues.

It is a command and nothing else: no route, no tool of an assistant and no button. It works on the files while
no server has them, and no token may make a second main server. An assistant that may use the command line on
that computer can run it, and has the same numbers to show and the same two yeses to be given.

## Tests

- The states are a machine without input or output: a state, an event and the time give the next
  state and what to do. A test reads the table above, holds the machine against it, and fails for a
  pair that is missing.
- `crates/kanz-relay` is a bad network. It stands between two servers and cuts at any byte, waits, is
  silent, brings a request late, loses it or an answer, or says something else than the main server did. The tests start
  it in their own process, and it is a program too, for two computers.
- `crates/kanz-api/tests/follow` has a copy and its main server in one process, with the relay between
  them: the log within a second, a cut at any byte of the download, of hello and of the log, writes while
  a machine joins, a join that is decided and cannot be finished, a sleep, and each reason of
  `needs_attention`. `writing.rs` there has the changes of a copy: an answer that is cut at any byte, one
  that never comes and its retry a restart later, a main server that saves something of its own first,
  many changes at once, and a copy that leaves or joins another budget while one waits. `waits.rs` counts how
  often the disk is waited for, by the file: for 3 000 changes that come together, for one of the main server
  and for one of the copy. There a disk is slow or fails too.
- `crates/kanz/tests/sync.rs` kills the program at every step of joining and of leaving, the copy at every
  step of a change and while it writes many of the log together, and the main server when it has saved one and
  told nobody.
- `crates/kanz/tests/promote.rs` kills `kanz promote` at every step. What was queued and what was on its way
  is in History once, and running it again finishes. It has the two yeses, a second copy that keeps its queue
  with the new main server, and the old one that comes back. `follow/promoted.rs` has two and three servers
  for R40 and R41: the old one with a lower, with the same and with a higher count, one that was promoted after
  it heard, another machine at its address with each way out of `two_main_servers`, one that does not say what it
  heard, one whose name is not known, one that refuses the token, one machine promoted after the other and back,
  and one that joined and left again.
- `alone.rs` in the `follow` folder has a copy that works without its main server: a day of changes and a
  restart in it, first changes at the same moment, a change on its way when the connection goes, retries in
  either file, a budget that comes again while something waits, and writers that go on while the connection
  comes and goes. `crates/kanz/tests/alone.rs` has the same as programs: killed at every step, a disk that is
  full on either side, `kanz mcp` and the command line side by side, and a computer with no server.
- `lost.rs` in the same folder has a copy whose `kanz.db` is lost while it works on an `offline.db`: what is
  said, that the last whole budget is kept through starts and through a join, and that it is served until
  another one can be made. `crates/kanz-store/tests/lost.rs` cuts each step of keeping it, and
  `crates/kanz/tests/alone.rs` kills the program at each and has the disk full from each write on.
- `crates/kanz-sync/tests/alone.rs` has a copy that finds no room for `offline.db`, and what it says of itself.
- `crates/kanz-commands/tests/queue/` has the rules of the queue and of `offline.db` without a network.
  `exact.rs` holds R18 for every operation, and that each one does the same on an `offline.db` as online.
  `lifecycles/later.rs` makes random changes on a copy, starts it again at any moment and sends them: the main
  server has the same budget as if they had been made there. Interest is compared by its loan and its day, with the
  real number of a loan that was made on the copy. What only one of the two has fails the test. Three walks with
  such a loan are made every time.
- `conflicts.rs` in that folder has the pairs of changes that can meet, and what waits for what (R23 to R29).
  `settle.rs` has the list, what it says of each choice, and that both choices leave what was said.
  `crates/kanz-store/tests/conflicts.rs` sets the same changes aside in two random orders, and ends with the
  same rows.
- `follow/conflicts.rs` has two servers that changed the same thing while they were apart: the person is asked,
  chooses while the main server is there or away, starts the computer again, and loses the connection in the
  middle of the queue. It has a main server with conflicts from when it was a copy too. In
  `crates/kanz/tests/alone.rs` an assistant and the command line settle them, with a server on that computer
  and without.
- `crates/kanz-commands/tests/formats.rs` has a made-up format, and opens the queue of every release:
  `tests/files/queue-X.Y.Z.sql`, which `scripts/release.sh` writes. `follow/formats.rs` has a relay that
  says another format in hello, in both directions, and a copy that works on meanwhile.
- `scripts/between-versions.sh` runs `crates/kanz/tests/updated.rs` with an older program and this one:
  the last release that can sync, or develop before the pull request while there is none. A change
  waits while both are updated, in either order: once an `assign`, and once a change of a kind that the
  newest step converts. The script fails when it cannot find the older version. CI runs it with every
  pull request.
- `crates/kanz/tests/journal.rs` leaves a file as a power cut does in the middle of a write, and goes
  through every command with it. It also kills the program at that moment as it joins.
- `scripts/two-machines.sh` tries it on two real computers: see [below](#on-two-computers).
- `crates/kanz-api/tests/three` has a main server, two copies and the main server of another budget in
  one process, with a connection that is cut, is slow, loses answers and brings a request twice or long
  after. The test takes the place of `Around` in `kanz-sync`: the network, and the threads for files. A
  run is made from a number: writes and retries on every machine, kills at each step of a write or of
  a download, lost and damaged files, restored backups, a new main server from a backup or from a budget
  that was brought, joining, leaving, a copy that is promoted while the old main server is lost or goes on, an
  old main server that comes back, revoked devices and wrong clocks. A copy that is away goes on with its
  `offline.db`, and works on what it made there. Then all is well again and everybody connects. At the end all
  have the same budget and the same stamps, `check` finds nothing, no `offline.db` is left (R48), and these
  hold. The machine that knows of the most replacements is promoted for that, when it is a copy or was stopped.
  - every change someone made is in History once, had nothing left to do, was taken away by a
    restored backup, or was dropped by a person. One that a person dropped was not made after that;
  - no change replaced what its maker had not seen, or left out a part of what it was made for,
    unless a person chose it. This goes for the changes of its own machine too. A part is what the
    change had something to do for when it was made. It counts as left out only when that happened while
    the change was in the queue: whoever waits for the answer reads it in the note there;
  - every change touched the record its maker meant, whatever its number is now. For one that had a temporary
    number on the screen, that is what the same change made at the main server (R21);
  - a change that had nothing left to do left the budget as it would have;
  - a retry got the first answer;
  - whoever was told that there is nothing to do, or that it cannot be done, was told what is so on the budget
    that they were shown;
  - what waits on a copy is in the budget that it shows (R2). In an `offline.db` it always is, but for one made
    from a file that is older than what the copy had (R25). A copy that is alone shows its `kanz.db` without it
    for a few seconds at most (R46);
  - a list of changes that left with its budget was named in the answer to the person who joined;
  - a change that was told `queued` and is not in History has a row that says why, and the test found it to
    be so on the budget of that moment, which is the new `offline.db` for one that is made again there: nothing
    was left to do, somebody else had changed the same, it could not be done, the machine took a budget with
    another history (R44), what it is about is made by nothing in the queue any more, or it needs a change that
    is set aside itself;
  - nobody was told to look after a main server for `revoked`, `replaced` or `other_budget` without
    somebody having revoked, restored or replaced something, and a copy that can go on by itself does so
    without being told;
  - a restored backup counts more than all that the machine knew of (R40), a main server that was told of a
    higher count makes nothing (R41), and a change keeps the day it was made on (R19);
  - when a history is replaced, each change that only the old one had is in the list, nothing comes into it after
    a restored backup, and nothing loses its numbers while a file still says what they meant (R44, R45);
  - no change was set aside on a file that is older than the one it was made on;
  - no machine undid a restored backup by itself, and none knows of a replacement that nobody made;
  - no change had to be given up while the one it needs was still in the queue, also when that one is set aside.
- A second kind of run has one copy. Its requests, retries, joins, the work on its files and the connection
  go on step by step, and what goes first is random. Nothing waits for ever, two changes at once
  see each other, a retry gets the first answer, and no answer is of a file that another one took the
  place of. After a swap between `kanz.db` and `offline.db` only somebody who had asked before may still have the
  other file. It counts how often two changes, a retry and its first try, a new file and somebody who
  asks, or a swap and somebody who looks came at the same time, and 100 runs have to come to each of these.
- A check that does not know enough to hold a rule says so, with the reason. The runs print how often that
  was, as `not held`, so that a check which never holds anything is seen.
- A run goes the same way each time. Names, stamps, tokens and histories are random in it, and no order
  depends on them. A run that fails is made as short as it can be and printed, one of the second kind with
  its order and with all that happened. One that found something becomes a test in `kept.rs`. A number
  stands for other steps once the steps of a run are made in another way.
- `broken.rs` leaves out each rule that can be left out, and needs the run to fail: R10, R12, R13,
  R16, R24, R25, R43 and R44. Most are broken from the outside, by the connection or by a trigger in
  `queue.db`. For R10 `kanz-store` has a switch that only a test can call. A release has none, and
  does not compile with one (`crates/kanz-api/tests/timing.rs`).
- The runs count how often each row of the table was taken, and fail when the table says that it cannot
  happen. Some rows are so rare that thousands of runs miss them, so `rows.rs` has a short run for each kind of
  row, and together they come to every row that can happen.

These rules are held by other tests, and the random runs do not look at them, or only by the way:

| Rule | Held by |
|---|---|
| R3 | `neither_the_file_nor_the_log_has_anything_of_this_machine` in `crates/kanz-api/tests/copy.rs`, `a_device_gets_in_whichever_file_is_served` in `network.rs` |
| R5 | `a_copy_makes_no_backup_of_the_day` in `crates/kanz-commands/tests/follow.rs`, `a_file_with_temporary_numbers_is_no_backup` in `restore.rs`, `a_copy_that_leaves_backs_up_on_that_day` in `crates/kanz-api/tests/swap.rs` |
| R9 | No test yet. There is one version of hello so far |
| R16 | `what_waits_comes_back_in_its_order_after_a_start` in `crates/kanz-store/tests/queue.rs`, `changes_that_are_made_at_once_go_one_after_the_other` in `crates/kanz-api/tests/follow/writing.rs` |
| R18 | `crates/kanz-commands/tests/exact.rs`. The random runs follow the numbers in an input, and no names |
| R34 | `an_assistant_is_held_to_its_limits_before_anything_is_queued` in `crates/kanz-commands/tests/queue.rs` |
| R35 | `a_refusal_goes_to_the_caller_and_the_row_goes` in `crates/kanz-api/tests/follow/writing.rs` |
| R36 | `crates/kanz-commands/tests/data_format.rs` |
| R39 | No test yet. It comes with the first migration that it is about |
| R40, a count as high or higher | `an_old_main_server_with_the_same_count_stops_too`, `an_old_main_server_that_counts_more_stops_when_it_never_heard_of_this_one`, `another_machine_that_is_a_main_server_is_left_alone_until_a_person_chooses` and `an_old_main_server_without_a_name_is_left_alone_when_it_counts_the_same`, all in `crates/kanz-api/tests/follow/promoted.rs` |
| R41, what it heard of | `the_one_that_a_person_made_the_main_server_last_stays` in `crates/kanz-commands/tests/follow.rs`, `an_old_main_server_that_is_promoted_after_it_heard_stays` and `an_old_main_server_that_does_not_say_what_it_heard_is_left_alone` in `promoted.rs` |
| R41, who tells whom | `an_old_main_server_that_comes_back_stops`, `the_last_one_that_was_promoted_stays_the_main_server` and `an_old_main_server_that_joined_and_left_again_goes_on` in the same file |

### On two computers

`scripts/two-machines.sh <main> <copy>` runs release programs on two computers, over ssh and their private
network. The relay is in front of the main server, so nothing else of the network is touched. It works in
a folder of its own with the sample budget, and refuses the usual data folder. CI has no two computers, so
a person runs it.

| Case | What |
|---|---|
| `t00` | Nothing goes wrong: each door, and changes on both |
| `t01` | Cut while a change is sent: at a byte of the request, each time, and at any moment |
| `t02` | The answer is lost, and then the log with it. The key is found, and the change is not sent again |
| `t03` | The main server is killed while both are changed. Each caller was told what is so |
| `t04` | The copy is killed at many moments of a change. It says in which state the change was on the disk |
| `t05` | A server that is paused, and a network that holds what both say |
| `t06` | The access is taken away, while the copy is connected and while it is offline |
| `t07` | `kanz.db` of the copy is lost, also with a change on its way and a download that stops |
| `t08` | `queue.db` of the copy is lost |
| `t09` | A backup is restored on the main server |
| `t10` | Two time zones, the end of a month, and a clock that is wrong |
| `t11` | Random trouble for `MINUTES`, while both machines make changes of every kind: cuts, silence, late and lost answers, pauses, and kills of one server or both. It stops every 5 minutes and compares everything |
| `t12` | Lines are imported on the main server at several speeds: how long a change on the copy waits |
| `t13` | `kanz.db` of the copy is damaged or removed while its server runs, and `offline.db` too |
| `t14` | Both change the budget with no network, also the same things, and meet again: what fits is on both once, and the rest is set aside with its reason |
| `t15` | The disk of the copy is full, connected and alone, and then the one of the main server. The real disk is left alone: `crates/kanz/tests/files/faults.c` answers for it |
| `t16`, `t17` | An older version on both, with changes that wait. The copy is updated first, or the main server. `OLDER` says where the older `kanz` is |
| `t18` | The page in a browser on the copy, while the main server is off and after it is back. The pictures of the notice, History and Settings are for somebody to look at |
| `t19` | The connection is cut again while the queue is being sent, in three ways: the rest stays queued, in its order, and a new change goes behind it |
| `t20` | Conflicts are settled on the copy: in the page, by command, over MCP and at the API, both ways, connected and with the main server away. Every door has the same list. Also another mind, an old list, and somebody who was quicker. An assistant adds and undoes as the app does |
| `t21` | The same on a main server: a copy that left with its conflicts |
| `t22` | Conflicts that cannot be kept as they are: deleted there, and a name that is taken. And what a backup took away on the main server, with what was made on it here |
| `t23` | The main server is lost for good with a change on its way to it, `kanz promote` on the copy, and the old one that comes back and becomes a copy |
| `t24` | The same, when that change had arrived, and the new main server finds the old one by itself within five minutes |

**After each case** both budget files are compared row by row, with the stamps, then both Histories as
`kanz log` has them, and `kanz check` on both. The changes are made at the app's API, with `kanz mcp` and
with `kanz` in turn. Each has a text of its own as its key and as its reason, so it can be counted in History.

**What a caller was told has to be so.** A change that was told as saved is there once, with the number that
was told. One that was `queued` is there once, or was set aside. One that was refused is nowhere, and one
without an answer is there once at most. `t03` and `t11` hold every answer of both machines against that.
`SEED` gives the same trouble and the same changes again, as far as the network allows it.

**A case is a file** in `scripts/two-machines/cases`. Its first line says what it is about, and its function
`the_case` begins with `two`, which makes the two machines, and ends with `the_same`. `on main …` and `on
copy …` call the functions of `scripts/two-machines/there.sh` there, and `tell …` gives the relay a line.
A case that needs more, such as another version of Kanz, brings it in the same way.

**The cases are for a copy that works alone** ([#119](https://github.com/timscave/kanz/issues/119)): a change
without a main server is expected to be `queued`. To try a case while writing it, `here here` runs both on
one computer, each with a folder of its own.

**What it says at the end** is a table of the cases, the states the copy was in, and its moves. They come
from `event: sync`, so a state that is over at once is not among them.
