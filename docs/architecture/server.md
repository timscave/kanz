# The server

`kanz serve` owns the budget (D1, D4, D5). Every client reaches it over HTTP on this machine: the
desktop app, `kanz mcp` and the command line.

## Finding it

`kanz serve` listens on `127.0.0.1` on a free port, or on the one `--port` names. When it is ready it
writes `server.json` in the data directory, readable by the owner only, and removes it when it stops:

```json
{ "pid": 4242, "port": 41873, "url": "http://127.0.0.1:41873", "token": "…", "version": "0.1.0" }
```

The data directory is `--data-dir`, or `KANZ_DATA_DIR`, or `$XDG_DATA_HOME/kanz`, or
`~/.local/share/kanz`. It holds `kanz.db`, `queue.db`, `kanz.toml`, `backups/`, `exports/` once an
assistant has exported, and the lock file `kanz.lock`. A second server on the same directory exits
with code 3 and names the first.

`server.json` may be left from a server that was killed. So it counts only when `GET /health` at its
address answers `app: kanz` with the same `pid`.

## A server of another version

A new package does not stop the server that runs. So the app, `kanz` and `kanz mcp` compare `version`
in `server.json` with their own, as numbers: 0.10.0 is newer than 0.9.0.

| The server is | What happens |
|---|---|
| the same version | It is used. |
| older | It is asked to stop with SIGTERM, whoever started it. It finishes the requests it has. After 5 seconds it is ended with SIGKILL. Then a server of this version is started. |
| newer | It is left alone, and the caller says to update. |
| older, and its process is not found here | It is left alone, and the caller says to stop it where it runs. |
| of a version that cannot be read | It is used: nothing says that it is older. |

Before the signal, the process must have `kanz.lock` of the data directory open. In a container that
shares the folder and the network, a server can have a number that is another program here.

An update can replace the binary under an app that is open. The server which that app then starts is
newer than the app, so the app ends it and says to open Kanz again.

### An update under an assistant

`kanz mcp` runs for as long as the assistant, often for days, and an update replaces its file in the
meantime. Before it starts a server, and before it stops an older one, it looks at the file that is at
its path now. A file is its own when the device and the number of the file are those of the program
that runs. Another one is asked for its `--version`:

| At the path is | What happens |
|---|---|
| its own file | A server is started from it. |
| another file of the same version | A server is started from that one, and the assistant notices nothing. |
| another version, newer or older | Nothing is started. The assistant reads which version was installed, and that the person has to start the assistant again. |
| a file that somebody else could change | It is not run, not even for its version. The assistant reads to install Kanz where only the person or root can write. |
| a file that does not say its version within 3 seconds | It is tried again for 2 seconds, because an update may be writing it. Then the assistant reads to wait for the update, or to install Kanz again. |
| nothing: Kanz was removed | The same. |
| nothing, and the mount is gone, as when an AppImage is closed | The assistant reads to open the AppImage again, and to be given the path of a `kanz` that stays in place. |

When nothing can be started, an older server that runs is left alone, so the app that uses it goes on.

The file and every folder above it must belong to root or to the user, and nobody else may be able to
write to them. A folder like `/tmp`, where each can only replace their own files, may be above them.
The group may write when it is root's or has the number of the user, as many systems set it up. Access
lists are not looked at.

A server of another version is not tried, because this `kanz mcp` could not use it, and a newer one
may migrate the budget as it starts. The refusal comes with every call until the assistant is started
again, or until a server of its own version runs.

A write is one transaction, so one that SIGKILL cuts off is not made at all. When several programs
notice the old server at once, each asks it to stop and each starts a new one. The lock lets one of
those have the budget, and the others find it.

The stop is in one function on each side: `replace` in `crates/kanz/src/reach.rs` and in
`desktop/src/server.ts`. A server that a service manager runs would be restarted there.

## Routes

| Route | What |
|---|---|
| `GET /health` | `{"app": "kanz", "version": "0.1.0", "pid": 4242}`. The only route without a token. |
| `/v1/…` | Every operation of the registry, at the path of its definition. |
| `GET /v1/snapshot` | Everything the page needs to start: see below. |
| `GET /v1/events` | The event stream: see below. |
| `GET /v1/openapi.json` | The document made from the registry. |
| `/v1/admin/…` | Connections, tokens, export and backups. For the owner, and for the assistant on the owner's computer. A script gets 403. |
| anything else | The page, from the files built into the binary. |

Every `/v1` route asks for `Authorization: Bearer <token>` and answers 401 without it. In the desktop
app the main process adds the header, so the page never sees the token (D4).

Fields in the path and the query are merged with the JSON body into the operation's input. A path and
a query hold only text, so the schema of the operation says which are numbers. `current` stands for
the month it is, in the place of `{month}`. A read answers with
its result. A write answers with the result all writes share.

The owner's token has no limits. A client that holds it says which door it is with the header
`Kanz-Door: cli` or `mcp`, for the change log; without it, it is the app. A connected app has a token
of its own, of which the file keeps the hash, and 401 once it is revoked.

What a token may do goes by the kind of its connection in the file, never by the header:

| Whose token | `/v1/…` | `/v1/admin/…` | Limits |
|---|---|---|---|
| the owner's, of this launch | all | all | none |
| `mcp`, the assistant on this computer | all | the operations at the door `mcp`, and not the export as an answer | those of `[assistant]`, none by itself |
| `token`, a script, and any kind this version does not know | all | nothing | those of `[limits]` |

An assistant sees and revokes the connections of the kinds `mcp` and `token`. Of any other kind it is
told what it is told of a number that nothing has.

`docs/openapi.json` is the document of this version, for the page's generated types. After changing an
operation, write it again with `KANZ_WRITE=1 cargo test -p kanz-api --test api`. Beside what OpenAPI
asks for, each operation has `x-kind` and `x-input`, its whole input as one type.

## A write

Beside its own fields every write takes:

| Field | What |
|---|---|
| `dry_run` | Work out the effect and change nothing. |
| `idempotency_key` | A text the caller chooses. The same key again answers with the first result and writes nothing. |
| `reason` | Why, in the caller's words. Kept with the change. |
| `based_on` | The version the caller had seen. Refused with `stale` when what it touches changed since. |
| `patch` | Answer with the records too, for a client that holds the budget. |

It answers:

```json
{
  "did": "Assigned 500.00 to Groceries",
  "leaves": "Leaves 750.00 ready to assign and 840.00 in Groceries.",
  "change": 812,
  "version": 812,
  "dry_run": false,
  "record": 14,
  "effect": {
    "ready_to_assign": { "before": {"milli": 1250000, "text": "1 250.00"}, "after": {"milli": 750000, "text": "750.00"} },
    "categories": [ { "id": 14, "name": "Groceries", "before": {…}, "after": {…} } ],
    "accounts": [],
    "notes": []
  },
  "undo": { "operation": "undo", "change": 812 },
  "patch": [ … ]
}
```

A refusal has a status of 4xx and one shape: `{"code", "message", "next", "candidates", "changes"}`.
`message` says what is wrong in a sentence for a person and `next` what to do about it. The last three
are left out when there is nothing in them.

## The snapshot and the event stream

The page holds the whole budget in memory, without its transactions, and works everything out of it
with the same Rust as the server (D8). `GET /v1/snapshot` gives it what to start from:

```json
{ "version": 812, "today": "2026-12-15", "snapshot": { …the records and kept totals… },
  "undo": {"change": 812, "did": "Assigned 500.00 to Groceries"}, "redo": null }
```

`undo` and `redo` are what those two would do now when no change is named.

`GET /v1/events?after=812` is a stream of server-sent events: every change after that version, each
with its version as `id`:

```
event: change
id: 813
data: {"version": 813, "change": 813, "kind": "do", "did": "…", "patch": [ {…a record before and after…} ],
       "undo": {…}, "redo": null}
```

A client applies patches in the order of their version. After a lost connection it sends
`Last-Event-ID`, which counts before `after`, and gets what it missed. When that is more than 500
changes ago, or the version is not of this budget, it gets `event: restart`, the stream ends, and it
loads the snapshot again.

Two files can have the same version with other changes in it, so a version alone does not say what a
client holds. The snapshot has a header `Kanz-Opened`, another text each time a file is served. A
client gives it back as `GET /v1/events?after=812&opened=…`, and gets `restart` when another file is
served by now, or the server was started again. Without `opened` only the version is looked at.

`event: day` says that the date changed: `{"today": "2026-12-16"}`. The interest of that day came
before it, as changes.

When the server stops, it ends the streams and finishes the requests it has.

## Changing to another file

A server can go on with another budget file while clients ask (`Api::swap`, `src/file.rs`). No route
and no command does it yet: it is for a copy that has to work while its main server is away.

- **One request, one file.** A request takes the file once its body is here, and has that one to its
  answer. Its token is looked up when it comes in, and again when a swap came between.
- **Writes wait, reads do not.** What is no `GET` takes a turn. A swap waits for the turns that were
  taken, and later ones wait for the swap and go to the new file. The checking of the books and a
  backup that were asked for have a turn too, so a swap waits for them, and the writes behind it.
  The daily backup has none. A read goes on with the file it began with.
- **Each file has its own event stream.** Its clients get `restart` as the last thing, so nothing of
  the old file comes after it and nothing of the new one before it.
- **The old file is closed** when its last reader has ended, and only then does the swap return.
- **A swap that fails** changed nothing. All that can fail is done before: the new file is another
  one, is there, can be read, and has its interest of the day.

The connected apps and the admin log are in `queue.db` and belong to the machine, whichever file is
served. A swap lets nobody in and shuts nobody out. The owner's token is of the launch, and stays.

`based_on` is a version too, and is compared with the changes of the file that is served.

## The file and who may connect

`ADMIN` in `kanz-commands` lists these. They change nothing in the budget, so they are not in History
and cannot be undone. The routes under `/v1/admin` refuse a script.

| Route | What |
|---|---|
| `GET /v1/admin/status` | The file, the connected apps, the limits, the last check, the backups |
| `POST /v1/admin/connections` | A token for a script. It is shown once |
| `DELETE /v1/admin/connections/{connection}` | Cuts an app off at once. What it changed stays |
| `POST /v1/admin/assistant` | A token for `kanz mcp`, in `assistant.json`. The one before it stops working. Not for an assistant |
| `POST /v1/admin/check` | Works every month out again and compares |
| `POST /v1/admin/backups`, `…/open` | Makes today's backup again; opens the folder |
| `GET /v1/admin/export?format=json` or `csv` | Every record, as one JSON or as a zip of CSV files. Not for an assistant |
| `POST /v1/admin/export` | The same in a new file in `exports/`, readable by the owner only. Answers with where it is |
| `GET /v1/admin/log` | What was done here. It is apart from History and cannot be undone |

Nothing deletes the budget.

## Limits

`kanz.toml` in the data directory has them, and the server reads it when it starts. It makes the file
when there is none.

```toml
[limits]
amount = 5000          # the most money one change may move
lines = 50             # the most transactions and assignments one change may touch
changes_an_hour = 120

[assistant]
# amount = 5000
```

`[limits]` holds for scripts, and what it leaves out has the value above. Over one, the answer is
`over_limit` and says to make the change in the app. `[assistant]` holds for the assistant on the
owner's computer. What it leaves out has no limit, so a file from before this section gives it none.
Over one, the answer says which file has it. The owner's own app and command line have none.

## The backups

Once a day, while it runs, the server backs the budget up to `backups/kanz-<date>.db`. The backup
is opened and checked before it takes its name, which is also the daily check of the books. The last
30 are kept.

A backup has the name of its day and lies in `backups/` beside the file, whichever file is served.
Two files in one folder would share it, and a backup that is asked for would take the place of the
other file's. So only the main budget file, `kanz.db`, may have daily backups. The code does not hold a
second file in the folder to that yet: it comes with
[#119](https://github.com/timscave/kanz/issues/119), before anything swaps a file.

`kanz backups restore <date>` restores one when no server runs. The budget it replaces goes to
`backups/replaced-…`, whatever state it is in. The connected apps are not in a backup, so they stay
as they are: one that was let in is let in, and one that was revoked stays out. In an empty data
directory it brings the budget and no app. A file that does not add up or is no budget is refused,
and so is the backup of another budget where one was started. [The store](store.md#queuedb) says how
the file is replaced.

## Tests

- `crates/kanz-api/tests/api.rs`: every route against every kind of token, the document, two
  clients that follow each other, a stale write, limits, export, backups.
- `crates/kanz-api/tests/swap.rs`: 1 000 swaps under reads and writes, who waits for a swap, what
  the clients get, the files that stay open, a swap that fails.
- `crates/kanz-api/tests/timing.rs`: the time budgets over HTTP on the large sample. On the machine
  this was written on, reads take 0.1 to 3.7 ms, writes 1 to 2.3 ms, a six-month report 0.9 ms, the
  snapshot 4.8 ms, opening the file 150 ms and changing to another file 2.8 ms.
- `crates/kanz/tests/commands.rs`: the lock, stopping, a server that was killed.
- `crates/kanz/tests/update.rs`: the first command after an update from 0.2.0, cut at every step.
- `crates/kanz-commands/tests/restore.rs`: what a restored backup changes, and which are refused.
- `crates/kanz/tests/versions.rs`: a server of another version, and the writes it had when it was asked
  to stop.
- `crates/kanz/tests/assistant.rs`: a file that is replaced or removed under `kanz mcp`.
