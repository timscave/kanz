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
| Identity, stamps, writes that are on the disk | [#110](https://github.com/timscave/kanz/issues/110) |
| The network address, devices | [#111](https://github.com/timscave/kanz/issues/111) |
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
              ├── queue.db   ───────── one change at a time ─────────►│
              └── offline.db                                          └── kanz.db, backups/
```

A machine is a copy when its data directory has `sync.json`. Every other machine is a main server,
also one that never heard of syncing.

## The files of a copy

| File | What is in it | Who writes it | When it is lost |
|---|---|---|---|
| `kanz.db` | The budget and its History, as the main server confirmed them | Only the log and the download | It is downloaded again |
| `offline.db` | `kanz.db` with the queued changes made on it. It is there only while changes wait | The ordinary code of the budget | It is made again |
| `queue.db` | The changes the main server has not confirmed, the conflicts, the temporary numbers, and the connected apps and admin log of this machine | The queue | The changes that were not sent are lost |
| `sync.json` | The address of the main server, the token of this machine, the identity of the budget. Mode 0600 | `connect_main` | Connect again |

```json
{ "address": "http://100.64.0.10:4765", "token": "3f9c…", "budget": "b7f0c3…" }
```

- **R1.** On a copy only the log and a download write `kanz.db`. No temporary number is ever in it.
- **R2.** `offline.db` is never trusted: it is made again from `kanz.db` and the queue at each
  start. Nothing is only in `offline.db`. Each change is compared and planned again then, as before
  it is sent (R25), and set aside when it does not fit any more.
- **R3. A machine keeps its own tokens.** A main server has its connected apps and its admin log in
  `kanz.db`, and a copy has them in `queue.db`. A copy looks a token up in `queue.db` and nowhere
  else, whichever budget is on the screen: its `kanz.db` and `offline.db` have no connected apps. So
  a swap lets nobody in and shuts nobody out, an app that is connected while offline stays
  connected, and one that is revoked never works again on that machine.
- When a machine changes its role, the whole list goes to the other file and takes the place of the
  one there, revoked apps included. A restored backup keeps out whoever was revoked since. No token
  goes to another machine.
- **R4.** A file that is served is never written over. The new one is made beside it under another
  name, the server swaps to it, and the old one is closed by then. So a new `offline.db` takes turns
  with `offline.new.db`. A download is served as `kanz.new.db` until the old `kanz.db` has gone to
  `backups/replaced-…` with its `-wal` and `-shm`. Then it is copied to `kanz.db`, and the server
  swaps once more. Only a file that passed `check` is swapped to. A `kanz.db` that is missing at a
  start is downloaded again.
- **R5. Only a confirmed budget is backed up.** The backup of the day is made by a main server, of
  its `kanz.db`, and by no copy. One that is asked for on a copy is of its `kanz.db`, also while
  `offline.db` is served. `offline.db`, `offline.new.db` and `queue.db` never go to `backups/` under
  the name of a budget. `kanz backups restore` refuses a file that has a temporary number in it, and
  it is refused on a copy: a backup is restored on the main server.

### What `kanz.db` has for syncing

Migration `0004` adds these on every machine.

```sql
CREATE TABLE budget (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    -- Random, made once. A copy of the file keeps it.
    identity TEXT NOT NULL,
    -- The name of the main server that writes this file: random, 16 hexadecimal digits.
    name TEXT NOT NULL,
    -- How many times the main server was replaced.
    replaced INTEGER NOT NULL,
    -- The highest count another machine told of. Above `replaced`, this one is no longer the main
    -- server.
    seen INTEGER NOT NULL
) STRICT;

-- In `applications`:
--   stamp   TEXT NOT NULL   random, given when the main server saves it
--   made_at INTEGER         when the person made it. `at` stays the moment it was saved
--   made_on TEXT            the day it was then, where it was made
--   input   TEXT            what was asked, exact (R18). Nothing for what the budget does itself,
--                           and for what is older than this migration
```

What is in the file already gets `version || '-' || at` as its stamp, so that two files of one
budget that are migrated apart still agree.

- **R6.** Every application gets a new random stamp when it is saved. Two files that have the same
  stamp at a version have the same history up to that version. That is the only way histories are
  compared: two histories can have the same number for two different changes.
- **R7. One key for each change, everywhere and for good.** Every write is logged with its exact
  input and with the key `<name>/<key of the caller>`. The name is that of the machine where the
  change was made, a main server or a copy. When the caller sent no key, a random text takes its
  place. No machine ever gives a change another key. Only what the budget does by itself, such as
  interest, has none.
- **R8.** `synchronous = FULL`. A change is on the disk before it is answered and before the log
  sends it.

### `queue.db`

It has migrations of its own, WAL and `synchronous = FULL`. Beside these tables it has `connections`
and `admin_log`, as they are in `kanz.db`.

```sql
-- One row.
CREATE TABLE copy (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    -- The name of this machine. A main server that becomes a copy keeps the one it had, and a copy
    -- that becomes the main server puts its own in `kanz.db`.
    name TEXT NOT NULL,
    -- The next temporary numbers. They only go up.
    next_record INTEGER NOT NULL,   -- from 4 000 000 000 001
    next_change INTEGER NOT NULL,   -- from 5 000 000 000 001
    next_version INTEGER NOT NULL,  -- from 6 000 000 000 001
    -- The version of `kanz.db` that `offline.db` was made from last.
    made_from INTEGER,
    -- When this machine last had everything the main server had.
    synced_at INTEGER,
    -- The `sync.json` of a join that is not finished. See "Joining a main server".
    joining TEXT
) STRICT;

CREATE TABLE queue (
    -- The number of a conflict in `list_conflicts`. It is never used again.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    -- The order they are sent in.
    position INTEGER NOT NULL UNIQUE,
    -- What the main server gets as `idempotency_key` (R7).
    key TEXT NOT NULL UNIQUE,
    -- The data format of `operation` and `input`.
    format INTEGER NOT NULL,
    operation TEXT NOT NULL,
    -- The input, exact (R18). Nothing once the row is over and nobody can bring it back.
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
    -- starts there.
    based_on INTEGER NOT NULL,
    -- What it did here, in its own sentence, and the records it touched here:
    -- [["transaction", 512, "replaces"], ["assignment", 1424323, "adds"]].
    did TEXT NOT NULL,
    touches TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('queued', 'sent', 'saved', 'conflict', 'dropped')),
    -- For a conflict that is there only because another one is: that one.
    waits_for INTEGER REFERENCES queue,
    -- The version the main server saved it at. Nothing for a saved one that had nothing left to do.
    version INTEGER,
    -- Why it is a conflict: changed, refused, only_here or unreadable.
    why TEXT,
    -- And the refusal, as every refusal is written.
    problem TEXT,
    -- When it was saved or dropped.
    ended INTEGER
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
    UNIQUE (key, kind, place)
) STRICT;
```

| State of a row | Meaning |
|---|---|
| `queued` | On this disk. It was never sent |
| `sent` | It was sent at least once and no answer is known. The main server may have it |
| `saved` | The main server has it, or it had nothing left to do there |
| `conflict` | Set aside. A person has to choose |
| `dropped` | A person chose the other side. It can be brought back for a day |

A `saved` row with a version goes a day after it ended, once nothing waits any more: `kanz.db` has
its key. The other rows that are over stay without their input, and so does `numbers`, so that their
keys are known (R13). A `dropped` row keeps its input for the day in which it can be brought back.

## Who may ask what

| Token | Listener | The budget | Limits | `/v1/sync` | `/v1/admin` | `/v1/copy` |
|---|---|---|---|---|---|---|
| The owner's, of `server.json` | local | yes | none | yes | yes | no |
| The assistant's, kind `mcp` | local | yes | those under `[assistant]`, none at first | yes | what has the assistant as a door | no |
| A script's, kind `token` | local | yes | `[limits]` | `get_sync` and `list_conflicts` | no | no |
| A device's, kind `device` | network | yes | none | no | no | yes |

A token on the other listener is answered 401, like one that is not known. A device token lets one
machine in. `kanz devices add <name>` shows it once, and the file keeps its hash.

The network listener is `kanz serve --host <address> --port <port> --allow-remote`, or the same
names under `[network]` in `kanz.toml`. It has `/v1` and `/health`, and never the page. Its address
is a private one or in 100.64.0.0/10.

A copy speaks plain HTTP to such an address only. A name is looked up at each connection, and every
address it stands for has to be one of these. It follows no redirect and uses no proxy.

## Between the two servers

These three routes are for servers only. They are in no registry and no assistant has them.

A copy sends these with every request, and an ordinary client of the network address may leave them
out:

| Header | What |
|---|---|
| `Kanz-Budget` | The identity of its budget |
| `Kanz-Format` | The number of its data format |
| `Kanz-Replaced` | The replacement count it knows |
| `Kanz-Door` | For a write: `app`, `api`, `mcp` or `cli`, as it was on the copy |

The main server looks at them in this order, before it reads the body, and refuses with 409:

| Code | When |
|---|---|
| `other_budget` | The identity is another one |
| `other_format` | The format is another one |
| `replaced` | The count is another one, or this machine is no longer the main server. A higher count is kept in `seen` first |

hello is never refused for its headers, since it is how a copy finds out. It keeps a higher count in
`seen` too, when the identity is its own.

- **R9.** hello and these headers only ever get more fields. Two versions of Kanz have to understand
  each other here before they know that they do not elsewhere.

### `GET /v1/copy/hello?version=849&stamp=9d41…`

```json
{ "budget": "b7f0c3…", "replaced": 0, "current": true, "known": true, "version": 852, "format": 1,
  "kanz": "0.3.0", "at": 1797325920, "today": "2026-12-15" }
```

- `current` is false on a machine that knows it was replaced, and on one that is itself a copy.
- `known` says whether this machine has that stamp at that version, so whether its history begins
  with the one of the copy (R6). A copy without a version leaves the two out, and `known` is true.
- A full disk is answered with 507 and the code `disk_full`.

### `GET /v1/copy/file`

The whole `kanz.db`, as `application/vnd.sqlite3` with `Content-Encoding: gzip`. `Kanz-Version` says
the version it is at. The tables `connections` and `admin_log` are empty in it, every
`connection_id` is null, and it is vacuumed after that, so that nothing of them is left in its
bytes. A download that was cut starts again from its beginning.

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
       "input": {"category": 14, "add": 300},
       "change": {"id": 848, "operation": "assign", "area": "budget", "door": "app",
                  "did": "Assigned 300.00 to Groceries", "reason": null, "automatic": false},
       "rows": [{"entity": "assignment", "before": null,
                 "after": {"category": 14, "month": "2026-12", "amount": 300000}}]}

: beat
```

`data` is one line. A beat comes when nothing else was sent for a second. An undo that takes later
changes too is several applications, and the last one has the key.

- **R10.** A copy writes the log to `kanz.db` in order, each application in one transaction, with
  every number as the main server gave it, after proving the balance identity. A version that is not
  the next one is refused.
- **R11.** A budget made from the log alone is the one the file has. The connected app that asked is
  in neither.

### A write

A copy sends a change to the route its operation always had, with the fields every write takes and
two more:

```
POST /v1/assign

{"category": 14, "add": 300, "idempotency_key": "c41d…/5b0e…", "reason": null,
 "made_at": 1797325918, "made_on": "2026-12-15"}
```

The answer is the usual one, and so are the refusals. `made_at` and `made_on` are refused from
anyone but a device, and MCP does not show them. With them the key is taken as it is. Without them
the main server puts its own name before it. `made_on` may be two days after the day of the main
server at most, which is as far as two time zones can be apart.

`nothing_to_do` (R27) and the three codes above are answered with 409, and `disk_full` with 507.

## For the app, an assistant and a script

| Operation | Route | MCP | Command |
|---|---|---|---|
| `get_sync` | `GET /v1/sync` | `get_sync` | `kanz sync status` |
| `sync_now` | `POST /v1/sync/now` | `sync_now` | `kanz sync now` |
| `list_conflicts` | `GET /v1/sync/conflicts` | `list_conflicts` | `kanz conflicts list` |
| `settle_conflict` | `POST /v1/sync/conflicts/{conflict}` | `settle_conflict` | `kanz conflicts settle <number> --keep mine` |
| `connect_main` | `PUT /v1/sync/main` | `connect_main` | `kanz connect <address>` |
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

`event: sync` on `/v1/events` has the same body, each time something in it changes. It has no `id`.
`sync_now` answers with it too, once the try it started is over or after 10 seconds.

- `role` is `main` or `copy`. On a main server `state` is null, and `reason` is `replaced` once it
  was told that it was replaced.
- `reason` is there with `needs_attention`. `next` then says what to do.
- `queued` counts the rows that are `queued` or `sent`. `conflicts` counts the choices there are to
  make: what waits for another conflict is part of it.

A write that is not on the main server yet answers with `"queued": true` beside its usual fields,
and has temporary numbers. `list_changes` has the same field on a change whose latest version is a
temporary one.

### `list_conflicts`

```json
{ "conflicts": [
  { "conflict": 12, "why": "changed",
    "message": "It changed in the meantime.",
    "next": "Look at both, and keep one.",
    "mine": { "operation": "edit_transaction", "input": {"transaction": 512, "amount": 48},
              "did": "Changed the amount to 48.00 for Pharmacy",
              "when": {"at": 1797325918, "text": "today at 09:11"},
              "leaves": "Leaves 252.00 in Health." },
    "theirs": [ { "change": 846, "did": "Changed the amount to 45.00 for Pharmacy",
                  "when": {"at": 1797325800, "text": "today at 09:10"} } ],
    "with": [ { "conflict": 13, "did": "Deleted −48.00 for Pharmacy in Health",
                "when": {"at": 1797325930, "text": "today at 09:12"} } ],
    "choices": ["mine", "theirs"] } ] }
```

| `why` | What happened | `theirs` |
|---|---|---|
| `changed` | Someone else changed what this change replaces | The changes that did it |
| `refused` | The main server did not allow it. `message` is its refusal | Those the refusal names |
| `only_here` | It was made on a main server that was replaced, or taken away by a backup | None |
| `unreadable` | It could not be brought to the data format of this version | None. `choices` has `theirs` alone |

`mine.leaves` is what keeping it would leave now, from a dry run. It is null when that is refused.

### `settle_conflict`

`{"keep": "mine"}` answers with what it did and the changes that came of it, for the notice and its
Undo:

```json
{ "did": "Changed the amount to 48.00 for Pharmacy", "changes": [851, 852], "queued": false,
  "conflicts": 0 }
```

| `keep` | What |
|---|---|
| `mine` | It and all that wait for it go to the end of the queue, in their order, with the version of `kanz.db` now as `based_on` |
| `theirs` | They are dropped |
| `undecided` | Brings back what `theirs` dropped, for a day. It is the Undo of `theirs` |

When `mine` is refused again, the answer is the refusal, and it stays in the list with that reason.

### `connect_main` and `disconnect_main`

```json
{ "address": "http://100.64.0.10:4765", "token_file": "/media/usb/kanz.token", "replace": false }
```

`token` can be given in place of `token_file`. A file is there so that the token does not pass
through a conversation. What it holds is sent only when it has the form of a token, 64 hexadecimal
digits, and a refusal never quotes it. Joining is described [below](#joining-a-main-server).

`disconnect_main` takes `even_if_queued`. Without it, it is refused with `needs_choice` while
changes wait. After it the machine is a main server on its own, with the same identity: the changes
that waited are made there, and joining again later finds what only it has.

## The rules

### A change is saved once

- **R12. Queue first.** A change is in `queue.db`, on the disk, before its first byte is sent and
  before its caller is told `queued`. A row is `sent` on the disk before the bytes go.
- **R13. A retry gets the first answer, across every swap.** The key never changes, however often
  and in whatever form the change is sent (R7). A copy looks for the key of a caller in `queue.db`
  first and then in `kanz.db`, whichever file is served, and never only in the served one. It looks
  once the retry has its file, so a first try that still runs is found, and before it compares
  `based_on` or `Kanz-Opened`:

  | Found | The answer to a retry |
  |---|---|
  | `queued` or `sent`, and its first caller waits | The same as the first caller gets, at the same time |
  | `queued` or `sent` | The first answer, with `queued` |
  | `saved` with a version, or in `kanz.db` alone | The first answer, with the numbers of the main server |
  | `saved` without a version | `nothing_to_do` |
  | `conflict` or `dropped` | The refusal in `problem`. `next` names the conflict |
  | Nowhere | It is a new change |

  A main server does the same: its `queue.db` if it has one, then `kanz.db`. A key from before
  `0004` has no name and is looked for as it was given. A change that a restored backup took away is
  a new one when it is sent again.
- **R14. The log wins.** When `kanz.db` has the key of a row, the row is over, whatever its state.
  One that is `sent` becomes `saved`. Any other one goes, since another machine sent that change.
  What waited for it is queued again. This is looked at when a change comes with the log, when a
  main server saves one, and for every row at each start.
- **R15. The log, never the answer.** What the main server answers to a write is not applied to
  anything. The caller's answer is read from `kanz.db`, by the key, once the log has brought it.
- **R16. One at a time.** Changes are sent in the order of `position`. The next one goes when
  `kanz.db` has the last one, or that one was set aside or had nothing left to do.
- **R17. Not every answer is a refusal.** `key_reused` for its own key means that the main server
  has the change: the row waits for the log. `stale` is compared again (R25). A 5xx is sent again
  after a second, three times in all, and only then counts as refused.

### A change means the same there as here

- **R18. An input is made exact before it is queued.** Every name becomes the number it stood for,
  with 0 for Ready to assign. What the operation would look up in the budget is written out: the
  account that was left out, the category a title had last, the amount and the account of a loan
  payment, the change that Undo or Redo takes. The day and the month stay out when they were left
  out, since `made_on` gives them. Without this a category that was renamed there would take, or
  lose, what was meant for it. A test holds that the exact input plans the same change as the one
  the caller sent, for every operation.
- What an operation works out from the figures is worked out again there: what targets still need,
  what is overspent. History has what it did in the end.
- **R19. A change keeps its day.** `made_on` is today for the operation when the main server makes
  it, so a change made on 31 December and sent on 2 January is in December. When the clock of the
  copy is ahead, and `made_at` is later than the `at` of hello, the change is sent with that moment
  and its day here.
- **R20. Temporary numbers.** On `offline.db` records, changes and versions get numbers from three
  ranges, so that no number can be taken for one of another kind or for a real one. Each is given
  once. When `offline.db` is made again, every change gets the numbers it had.
- **R21.** No temporary number is sent. When a change is saved, the numbers it made there are paired
  with the ones it made here, in order within each kind, and take their place in every input that
  waits. Which fields hold the number of a record or a change is read from the schemas. A change
  that still has one without a pair is set aside.
- **R22.** Someone may still have a temporary number after the sync. In every input that comes in, a
  read or a write, it is replaced by the real one. A temporary `based_on` is replaced by the version
  its budget was made from (R49): this may refuse a write that was fine, and never lets one through
  that was not.

### Conflicts

- **R23. What adds never conflicts.** Each record that a change touches is added to or replaced:
  - it **adds** when it makes an account, a group, a category or a transaction, and when it changes
    an assigned amount by a difference. That is every change to an assigned amount but `assign` with
    `amount` or `like`;
  - it **replaces** in every other case. A target, the terms of a loan, a note and the settings are
    replaced also when there was none before, because two machines can each make the first one.
- **R24. What a change rests on.** The records it replaces. For `reconcile` with `adjust`, also
  every transaction of the account, because the adjustment is worked out from them.
- **R25. The comparison.** Before a queued change is sent it is planned on `kanz.db` as it is now.
  It is in conflict when a change after its `based_on` touched something it rests on. Two kinds are
  left out: what the budget does by itself, and what this machine sent. It sent a change when the
  key has its name, or has a row here that is `sent` or `saved`.
- **R26.** A change that replaces something is sent with the version it was compared at as
  `based_on`, and one that only adds without it. The main server refuses with `stale` more often
  than R25 does, so `stale` is no conflict yet: the copy waits for the log to bring what changed and
  compares again.
- **R27. Nothing left to do is no conflict.** When the budget is already as the change would leave
  it, the refusal has the code `nothing_to_do`, the row is `saved` without a version, and nobody is
  asked. This comes before R25. A loan that is paid off already is a plain refusal: money was paid.
- **R28.** The same goes for a new group, or a new category in the same group, with a name that
  someone else gave to one after `based_on`: it counts as that one, and its temporary number becomes
  that one's. The changes that use this number get 0 as `based_on`. Whoever made them has not seen
  what the other machine did there, so setting an amount is a conflict and adding to it is not.
- **R29. What depends on it waits with it.** When a change is set aside, so is each later one that
  uses a number it made, that undoes or redoes it, or where one of the two rests on a record that
  the other touches, and what depends on those. That goes for the changes in the queue then, and for
  each one made later on the same `offline.db`, which still shows the change that was set aside. The
  others are sent.
- **R30.** A change that is set aside is in no budget once `offline.db` is left or made again. It
  stays in the list, through restarts and updates, until a person settles it or the log brings it.
- **R31.** While its caller waits for the main server, a refusal goes to the caller and the row is
  removed. Afterwards it is set aside. A caller waits only for a change that was made on `kanz.db`.

### Interest, limits and dry runs

- **R32. Only the main server adds interest for good.** A copy adds none to `kanz.db`: not when it
  is opened, not when the server swaps to it, and not in the work of each day. On `offline.db` it is
  added as on a main server, also between two queued changes when that file is made again, and goes
  with the file.
- **R33.** Interest on `offline.db` is paired with the one the main server adds to the same loan for
  the same month. A queued change to it is made on that one. The main server adds the interest of a
  month when the month begins, whatever still waits on a copy: a payment that comes later leaves it
  as it is, as when it is entered late on one machine.
- **R34. Limits are checked where the assistant runs,** before the change is queued, with the
  changes its connection made in the last hour by `made_at`. The main server has none for a device.
- **R35.** A dry run is answered by the copy and queues nothing. So is every read.

### Two versions of Kanz

- **R36.** `DATA_FORMAT` is one number, for the inputs of the writes and the record of the log. It
  starts at 1 and goes up when either changes. A new version of Kanz alone does not pause syncing.
- **R37.** With two formats nothing is sent in either direction. Both machines go on, and the copy
  queues.
- **R38.** When `queue.db` is opened by a newer version, each row that is not over is brought from
  format to format, one step for each, in one transaction and after a backup of the file. One that
  cannot be becomes a conflict.
- **R39.** From `0005` on, a migration of `kanz.db` gives the same result on every machine and adds
  no version. A copy keeps its file through an update.

### One main server

- **R40.** The replacement count goes up when a copy is promoted and when a backup is restored: to
  one above every count the machine knows, the backup's and `seen` included. A backup without an
  identity, from before `0004`, takes that of the budget it replaces.
- **R41.** A main server that was told of a higher count makes no change any more, for anyone, also
  after a restart. It answers `replaced` and still reads. It becomes a copy with `kanz connect`, or
  the main server again with `kanz promote`.
- **R42.** A copy goes on when hello says `known`, and takes over a higher count. Otherwise it needs
  attention, also when the count is the same.
- **R43.** A main server takes over what is in its `queue.db`, at once and at each start: its name
  and the connected apps go to `kanz.db`, and the queued changes are made in order, with their keys
  and by the same rules. One that R41 stops makes none.
- **R44. A history that is replaced takes its numbers with it.** When a backup is restored, and when
  a machine joins, the records and changes made after the last version with the same stamp lose
  their numbers: the main server will give the same ones to others. In every row that waits or was
  dropped, they become temporary again, and `based_on` becomes that version when it was later. A
  pair in `numbers` that pointed to one of them is undone, and made again when the history has its
  key. The queue is written first and the file is replaced after it. The pairs are looked at again
  at each start, so a crash between the two leaves everything as it was.
- **R45.** A restored backup takes the later changes away on that machine, those of its own queue
  that were `saved` too. What waits there stays. The copies that are further offer the rest when
  they connect again.

### Two files, one server

A server on a copy changes the file it serves while clients ask. The budget on the screen, below, is
the file that is served.

- **R46. No request waits for a swap while it has a file.** A swap waits for the writes that have
  one, so the two would wait for each other. The copy swaps by itself and never inside a request:
  - The first change offline: `offline.db` is made and swapped to, and then the change takes its
    file. It looks at the state again once it has it, and starts over when the state is another one.
  - A change that waits for the main server has let go of its file. Its row in the queue is what is
    left of it. For its answer it takes the file that is served then.
- **R47. One at a time on `kanz.db`.** While a copy serves `kanz.db`, a change is checked, queued
  and sent before the next one is checked, and `kanz.db` has the one before by then. So two changes
  that are made at once on one machine see each other, and the second is refused with `stale` as it
  would be on a main server. A change that waits for its turn is not in the queue yet. When the
  connection goes, it is made on `offline.db` like a new one.
- **R48. The queue is looked at again after a swap.** A write that had its file before the swap can
  still add to the queue. So the copy looks once more when the swap to `kanz.db` has returned, and
  only an empty queue makes the state `connected` and deletes `offline.db`.
- **R49. `based_on` is a version of one file.** The snapshot and every other answer say with
  `Kanz-Opened` which file they are of. A client sends it with each write, with the value it had
  when the form was opened. Another file is no reason to refuse. The records are compared, from this
  version on:

  | The form was opened on | The file now | Compared from |
  |---|---|---|
  | any file | the same one, also when the server was started again | `based_on` |
  | `kanz.db` | an `offline.db` | `based_on`: both are the same up to there |
  | an `offline.db` | `kanz.db`, or another `offline.db` | the version of `kanz.db` it was made from |
  | a file whose history was replaced (R44), or of another budget | any | not at all: refused with `stale` |

  The number alone decides the first three, since the versions of `offline.db` have a range of their
  own (R20). The last one goes for every write, also one that only adds or has no `based_on`: its
  numbers may stand for other records by now (R52). The page then loads again and closes the form,
  since its record may be another one.
- **R50.** `Kanz-Opened` is `<replacement count>-<random>`, with another random part each time a
  file is served. A server knows the ones it gave since it started. It takes an older one for the
  same history when the count is its own, unless it finished a join at this start.
- **R51.** An answer to a write is for the budget it was made on. When a client has loaded another
  one by then, the write is over for it, and it leaves the patch and the version of the answer out.
  The snapshot has the change, or the stream brings it.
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
  waits behind a swap is never made on another record. `kanz mcp` keeps the name in the last answer
  it got, sends it with each write, and tells the assistant to read again when it is refused for it.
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

`offline.db` is made at the first change that needs it, or when the connection goes while one waits,
so someone who only looks pays nothing. It goes when nothing waits any more (R48). A swap sends
`restart` to the page, which reads the budget again.

| Reason of `needs_attention` | What to do | Tries by itself |
|---|---|---|
| `other_format` | Update the machine that is behind. The sentence names it | every 30 seconds |
| `other_budget` | Correct the address, or connect again and choose which budget to keep | every 30 seconds |
| `replaced` | Connect to the new main server, or to this one again | every 30 seconds |
| `disk_full` | Make room on the machine it names | every 30 seconds, once a megabyte can be written here |
| `revoked` | Make a new token on the main server with `kanz devices add`, and connect again | no |
| `damaged` | Run `kanz check` on the main server | no |

When several are true, the first in this order is named: `revoked`, `other_budget`, `other_format`,
`replaced`.

| Event | When |
|---|---|
| `try` | It is time to try again, the computer woke up, or `sync_now` was asked |
| `fits` | hello was answered: this budget, this format, `current` and `known` |
| `unfit` | hello was answered, and one of these is not so. When the log or a write is refused for one of them, the connection counts as broken, and hello says what it is |
| `unauthorized` | Anything was answered with 401 |
| `silent` | For 3 seconds there was no beat, or no answer to hello or to a change. A connection that broke is made again within them, with hello first |
| `record` | The log brought a change, and it is the next one |
| `gap` | The log brought one that does not fit `kanz.db`, or `kanz.db` cannot be read |
| `broken` | A file that was just downloaded does not pass `check`, or the log does not fit it |
| `write` | A change is made on this machine |
| `saved` | The change on its way was answered: saved |
| `refused` | It was answered with a refusal that is no other event here |
| `stale` | It was answered with `stale` |
| `fault` | It was answered with a 5xx other than 507 |
| `full` | The disk is full here, or the main server answered 507 |
| `empty` | `kanz.db` has the version hello named and no row is `queued` or `sent`, while `offline.db` is served |
| `done` | The same, while `kanz.db` is served |
| `mine` | A conflict was settled with `mine` |
| `theirs` | A conflict was settled with `theirs`, or brought back with `undecided` |
| `connect` | `connect_main` is done |
| `disconnect` | `disconnect_main` is done, or the copy was promoted |

Tries come after 1, 2, 5 and 10 seconds, then every 30. The connection is closed on every move to
`offline` and to `needs_attention`, so an answer that comes later is not read. The pairs that cannot
happen are in the table with what is done should they come all the same.

| State | Event | Next state | What is done |
|---|---|---|---|
| `connected` | `try` | `connected` | Nothing is needed. `sync_now` is answered |
| `connected` | `fits` | `connected` | After a short cut. The log is opened after the last version. A change on its way is sent again if the log did not bring it |
| `connected` | `unfit` | `needs_attention` | As for `silent`, without the next try |
| `connected` | `unauthorized` | `needs_attention` | As for `silent`, without the next try |
| `connected` | `silent` | `offline` | The copy makes `offline.db`, with the change on its way in it, and swaps. Then the caller is told `queued` (R46). The next try is in a second |
| `connected` | `record` | `connected` | It is written to `kanz.db` and sent to the page. If it has the key of a row, that row is saved and its caller answered |
| `connected` | `gap` | `syncing` | The file is downloaded again (R4) |
| `connected` | `broken` | `needs_attention` | Cannot happen: a download is only made in `syncing`. The old file stays |
| `connected` | `write` | `connected` | When its turn comes it is checked on `kanz.db`, queued and sent (R47) |
| `connected` | `saved` | `connected` | Nothing. The log brings the change |
| `connected` | `refused` | `connected` | The caller gets the refusal and the row goes. Without a caller it is set aside |
| `connected` | `stale` | `connected` | Once the log has brought what changed, the write is checked again from the start, the caller's own `based_on` too |
| `connected` | `fault` | `connected` | It is sent again. The third time it is as `refused` |
| `connected` | `full` | `needs_attention` | A change that is not in the queue is refused. One that is stays there |
| `connected` | `empty` | `connected` | Cannot happen: `offline.db` is not served. It is left |
| `connected` | `done` | `connected` | Nothing |
| `connected` | `mine` | `syncing` | The rows go to the end of the queue and are sent |
| `connected` | `theirs` | `connected` | The rows are dropped, or brought back |
| `connected` | `connect` | `syncing` | It starts with the new main server |
| `connected` | `disconnect` | none | The machine is a main server. It makes the queued changes itself |
| `syncing` | `try` | `syncing` | Nothing. It is under way |
| `syncing` | `fits` | `syncing` | After a short cut. The log is opened after the last version, and a change on its way is sent again if the log did not bring it |
| `syncing` | `unfit` | `needs_attention` | The rest stays queued, in its order |
| `syncing` | `unauthorized` | `needs_attention` | The same |
| `syncing` | `silent` | `offline` | The same. What is on the screen stays |
| `syncing` | `record` | `syncing` | It is written to `kanz.db`. If it has the key of a row, that row is saved, its numbers take the place of the temporary ones, and the next row is compared and sent |
| `syncing` | `gap` | `syncing` | The file is downloaded again (R4). The queue stays |
| `syncing` | `broken` | `needs_attention` | The old file stays |
| `syncing` | `write` | `syncing` | On `offline.db` it goes to the end of the queue. On `kanz.db` it waits for its turn (R47) |
| `syncing` | `saved` | `syncing` | Nothing. The log brings the change |
| `syncing` | `refused` | `syncing` | It is set aside with what depends on it, and the next one is sent |
| `syncing` | `stale` | `syncing` | It is compared again once the log has brought what changed |
| `syncing` | `fault` | `syncing` | It is sent again. The third time it is as `refused` |
| `syncing` | `full` | `needs_attention` | The rest stays queued |
| `syncing` | `empty` | `syncing` | The server swaps to `kanz.db`, and the queue is looked at again (R48). What came in meanwhile is sent |
| `syncing` | `done` | `connected` | `offline.db` is deleted. The changes that wait for their turn go on |
| `syncing` | `mine` | `syncing` | The rows go to the end of the queue. If there is an `offline.db`, it is made again |
| `syncing` | `theirs` | `syncing` | The rows are dropped, or brought back. If there is an `offline.db`, it is made again |
| `syncing` | `connect` | `syncing` | It starts again with the new main server |
| `syncing` | `disconnect` | none | As from `connected` |
| `offline` | `try` | `offline` | hello is sent |
| `offline` | `fits` | `syncing` | The log is opened. When it has reached the version of hello, the queue is sent |
| `offline` | `unfit` | `needs_attention` | The queue stays |
| `offline` | `unauthorized` | `needs_attention` | The same |
| `offline` | `silent` | `offline` | The next try is set |
| `offline` | `record` | `offline` | Cannot happen: the log is closed. It is left, and comes again with the next log |
| `offline` | `gap` | `offline` | Only a `kanz.db` that cannot be read. It is downloaded after the next `fits` |
| `offline` | `broken` | `offline` | Cannot happen: nothing is downloaded. It is left |
| `offline` | `write` | `offline` | When there is no `offline.db`, it is made and swapped to first (R46). Then the change is checked on it, queued, and made on it |
| `offline` | `saved` | `offline` | Cannot happen: the connection is closed. It is left, and the log brings the change |
| `offline` | `refused` | `offline` | Cannot happen. It is left: the change is sent again and refused again |
| `offline` | `stale` | `offline` | Cannot happen. It is left in the same way |
| `offline` | `fault` | `offline` | Cannot happen. It is left in the same way |
| `offline` | `full` | `needs_attention` | The change that found it full is refused |
| `offline` | `empty` | `offline` | Cannot happen without hello. It is left |
| `offline` | `done` | `offline` | Cannot happen without hello. It is left |
| `offline` | `mine` | `offline` | The rows go to the end of the queue. `offline.db` is made again |
| `offline` | `theirs` | `offline` | The rows are dropped, or brought back. `offline.db` is made again |
| `offline` | `connect` | `syncing` | It starts with the new main server |
| `offline` | `disconnect` | none | As from `connected` |
| `needs_attention` | `try` | `needs_attention` | hello is sent |
| `needs_attention` | `fits` | `syncing` | What was wrong is over. As from `offline` |
| `needs_attention` | `unfit` | `needs_attention` | With the reason of now |
| `needs_attention` | `unauthorized` | `needs_attention` | With `revoked` |
| `needs_attention` | `silent` | `needs_attention` | The reason stays: it is not over because nobody answers |
| `needs_attention` | `record` | `needs_attention` | Cannot happen: the log is closed. It is left |
| `needs_attention` | `gap` | `needs_attention` | As from `offline` |
| `needs_attention` | `broken` | `needs_attention` | Cannot happen: nothing is downloaded. It is left |
| `needs_attention` | `write` | `needs_attention` | As from `offline`. When the disk here is full it is refused |
| `needs_attention` | `saved` | `needs_attention` | Cannot happen: the connection is closed. It is left |
| `needs_attention` | `refused` | `needs_attention` | Cannot happen. It is left |
| `needs_attention` | `stale` | `needs_attention` | Cannot happen. It is left |
| `needs_attention` | `fault` | `needs_attention` | Cannot happen. It is left |
| `needs_attention` | `full` | `needs_attention` | With `disk_full` |
| `needs_attention` | `empty` | `needs_attention` | Cannot happen without hello. It is left |
| `needs_attention` | `done` | `needs_attention` | Cannot happen without hello. It is left |
| `needs_attention` | `mine` | `needs_attention` | As from `offline` |
| `needs_attention` | `theirs` | `needs_attention` | As from `offline` |
| `needs_attention` | `connect` | `syncing` | It starts with the new main server |
| `needs_attention` | `disconnect` | none | As from `connected` |

## When something fails

The steps of a write that waits for the main server: **1** check and make exact, **2** queue, **3**
mark as sent and send, **4** the main server saves and answers, **5** the log brings it to
`kanz.db`, **6** the row is saved, **7** the caller is answered. Offline they are 1 and 2, then
**3** make it on `offline.db` and **4** answer.

| Failure | What is on the disks | What happens |
|---|---|---|
| Crash before 2 is done | Nothing | The caller got no answer. When it asks again with its key, the change is made |
| Cut before sending | `queued` | It is made on `offline.db`, answered with `queued`, and sent when the main server is back |
| Cut while sending | `sent`, nothing on the main server | The same. It is sent again with the same key |
| Cut before the answer | `sent`, saved on the main server | The log brings the key and the row is saved. If it is sent again first, the main server answers with the first result and writes nothing |
| Crash between 3 and 5 | `sent` | At the start it is as after a cut |
| Crash after the answer, between 5 and 6 | `sent`, and `kanz.db` has it | At the start its key is found in `kanz.db` and the row is saved |
| Crash between 6 and 7 | `saved` | The caller asks again with its key and gets the answer |
| Crash offline, between 2 and 4 | `queued` | `offline.db` is made again with it |
| Power cut on the copy | `queue.db` has every row. `kanz.db` may be behind it | A row that says `saved` while `kanz.db` lacks its key is `sent` again, until the log brings it |
| Refused, the caller waits | The row is removed | The caller gets the refusal |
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
  hello again. The key makes the second one harmless, and if the copy set the change aside in the
  meantime, the log takes it out of the list (R14).
- **An update between sending and the answer.** The row is brought to the new format and sent with
  the same key. A main server that has it answers `key_reused`, and the log brings it (R17).
- **A change made while the queue is sent.** It is made on `offline.db`, with the `based_on` that
  budget was made from, and goes to the end. `empty` comes only after it is sent too.
- **A change made while the server swaps back.** It had `offline.db` before the swap: it is in the
  queue, and its caller was told `queued`. The look after the swap finds it and it is sent, and
  until then the state is `syncing` (R48). It came during the swap: it waits, gets `kanz.db`, and is
  sent in its turn.
- **A form that was open during a swap.** It is compared from the last version that both files have
  (R49). When this machine changed the same record in between, it can be refused although the person
  had seen that. It is never let through over something they had not seen.
- **A write that waits behind a swap.** It names category 5. When both files have the same history,
  5 is the same category and it is made. When the history was replaced, it is refused, because 5 may
  be another one (R49, R52, R53).
- **A retry on the other side of a swap.** The first try was made on `offline.db` and the retry
  comes to `kanz.db`. Its key is in `queue.db`, or in `kanz.db` once it was sent, so it gets the
  first answer and nothing is made twice (R13).
- **An app that is revoked while offline.** It is revoked in `queue.db`, the only place where the
  copy looks. The swap back to `kanz.db` changes nothing about it (R3).
- **The connection goes while the queue is sent.** `silent`. The rest is queued, in its order. What
  was saved is found by its key, and the numbers it got are in the inputs that wait.
- **Undo of a change that is still queued.** Both are sent, first the change and then its undo with
  the real number (R21). Both are in History, as they would be on one machine. When the change is
  set aside, its undo waits with it, and `theirs` drops the two.
- **Undo with no number.** It takes the change that was the latest on the machine where it was
  asked, whatever came to the main server since (R18). When someone else changed what it would give
  back, or what it would take with it, that is a conflict (R25).
- **`based_on` for what adds and what replaces.** Adding 50 to a category on both machines adds
  both. Setting it to 300 on one and 450 on the other is a conflict. Setting it on one and adding on
  the other is a conflict when the one that sets is sent last, and otherwise both stand.
- **A change of its own in between.** Two edits of one transaction, both queued, do not conflict
  with each other: the second is compared with the changes of others only (R25). When the first is
  set aside, the second waits with it (R29).
- **Interest.** The month begins while the copy is offline: it sees its own interest. The main
  server adds its own, the log brings that, and the first goes with `offline.db`. It may differ by
  the payments that were still queued. Interest conflicts with nothing (R25, R32, R33).
- **Two copies make the same change.** The same new title for a transaction: the second has nothing
  left to do. The same transaction deleted on both: the same. The same new category: one category,
  and what each put in it (R28). The same new transaction: two transactions, since nobody can tell
  one purchase entered twice from two. The same account: the second is refused for its name, with
  what depends on it. `next` says to rename the first one, and then to keep mine.
- **A backup is restored on the main server.** The count goes up. A copy that is no further than the
  backup goes on. One that is further needs attention with `replaced`, also when the file was put
  back by hand and the count is the same, since its last stamp is not there. Connecting again puts
  the changes that only it has in the list of conflicts. What was queued stays queued.
- **An old main server comes back.** The new one keeps its address and tells it, so it stops (R41).
  Its copies hear of it from its hello, where `current` is false. When it joins, what only it has
  becomes conflicts, and what a copy had sent to it without an answer is known by its key.
- **One lost change in two lists.** A copy of the old main server has its changes too, so both
  machines offer them. The key is the same on both (R7). When one keeps it, the log takes it out of
  the list of the other, and a main server takes it out of its own (R14). When both keep it, it is
  saved once.
- **A number that comes back.** After a restored backup the main server gives number 512 to another
  transaction. A change that waited for the old 512 has a temporary number by then, and never
  touches the new one (R44).
- **Two copies are promoted.** Both have the same count, and their stamps differ. No copy goes from
  one to the other unnoticed. A person connects one of them to the other.
- **The disk is full.** On the copy, a change is refused before anyone is told that it is safe. On
  the main server, the change stays in the queue.

## Joining a main server

`connect_main`, on any machine.

1. hello, with the address and the token that were given, and the headers of the budget here.
   Another format, a machine that is not `current` or has no budget, and a wrong token are refused,
   and nothing changes. When the count here is the higher one, the other machine stops (R41), and it
   is refused too: `next` says to run `kanz promote` on the machine that shall go on, and to connect
   again.
2. What is on this machine:
   - **No budget, or one that was not started:** nothing to ask.
   - **Another budget:** refused with `needs_choice`. The message says how many accounts and changes
     it has, when it was last changed, and where it would be kept. With `replace` it goes on, and
     nothing of its queue is taken along.
   - **The same budget:** nothing to ask either, since nothing is lost.
3. The file is downloaded beside `kanz.db`, and checked. When hello said `known`, this is not
   needed.
4. One transaction in `queue.db`:
   - The last version with the same stamp in both files is found. The numbers given after it become
     temporary (R44).
   - Each application after it that has a key, and whose key the downloaded history does not have,
     becomes a conflict with `only_here`, with its own key and before the rows that are there. If it
     has a row here already, that row is used. One from before `0004` has no `input`: it is
     `unreadable`, with `old/<stamp>` as its key.
   - What depends on one of these waits with it (R29), those that were queued too.
   - The connected apps of a machine that was a main server come along.
   - The new `sync.json` is written to `joining`. **With this transaction the machine is a copy.**
5. `sync.json` is written, the downloaded file takes the place of `kanz.db` (R4), and `joining` is
   emptied.

After a crash before the end of 4 the machine is what it was. After it, the server does 5 at its
start, before anything else. A file that was already moved is not moved twice: `kanz.db` then has
the last stamp of the download.

## Making a copy the main server

`kanz promote`, on the copy, on its files and under the lock.

1. It asks. It says when the copy last synced, how many changes are queued, and that later changes
   on the main server are not here. When the main server answers, it is refused without
   `--even-if-it-answers`.
2. `kanz.db` is copied to `backups/`.
3. `replaced.json` is written: the address and token of `sync.json`, and the count this machine will
   have (R40).
4. `sync.json` is removed. **With this the machine is the main server.**
5. In one transaction, `kanz.db` gets that count, the name of this machine and its connected apps.
6. It makes the queued changes (R43). Conflicts stay in the list.
7. It says hello to the address in `replaced.json` every five minutes, with the new count, until the
   answer is not `current` any more. Then the file goes.

After a crash before 4 it is still a copy: `kanz.db` has not changed, so it tells no one of a higher
count, and `kanz promote` again starts over. After 4 the server goes on with 5 at its start, before
it answers anyone. On a main server that was stopped (R41) `kanz promote` does 2 and 5. The other
copies need a token of the new main server each: tokens never go from one machine to another. They
connect and keep their queues.

## Tests

- The states are a machine without input or output: a state, an event and the time give the next
  state and what to do. A test reads the table above, holds the machine against it, and fails for a
  pair that is missing.
- `kanz-sync` runs a main server and two copies in one process, with random cuts, lost and late
  answers, kills, restored backups and promotions. At the end all have the same budget and the same
  stamps, `check` finds nothing, and every change someone made is in History once, had nothing left
  to do, or is in the list of conflicts or was dropped from it by a person. No change replaced what
  its maker had not seen unless a person chose it, and every change touched the record its maker
  meant, whatever its number is now.
- It counts how often each move of the table was taken.
