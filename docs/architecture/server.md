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
`~/.local/share/kanz`. It holds `kanz.db`, `kanz.toml`, `backups/` and the lock file `kanz.lock`. A
second server on the same directory exits with code 3 and names the first.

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
| `/v1/admin/…` | Connections, tokens, export and backups. Only the owner's own token is let in; a connected app gets 403. |
| anything else | The page, from the files built into the binary. |

Every `/v1` route asks for `Authorization: Bearer <token>` and answers 401 without it. In the desktop
app the main process adds the header, so the page never sees the token (D4).

Fields in the path and the query are merged with the JSON body into the operation's input. A path and
a query hold only text, so the schema of the operation says which are numbers. `current` stands for
the month it is, in the place of `{month}`. A read answers with
its result. A write answers with the result all writes share.

The owner's token has no limits. A client that holds it says which door it is with the header
`Kanz-Door: cli` or `mcp`, for the change log; without it, it is the app. A connected app has a token
of its own, of which the file keeps the hash. It gets the limits, and 401 once it is revoked.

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
loads the snapshot again. `event: day` says that the date changed: `{"today": "2026-12-16"}`. The
interest of that day came before it, as changes.

When the server stops, it ends the streams and finishes the requests it has.

## What only the owner can do

`ADMIN` in `kanz-commands` lists these. They are not in the registry, so there is no tool for them,
and the routes under `/v1/admin` refuse a connected app.

| Route | What |
|---|---|
| `GET /v1/admin/status` | The file, the connected apps, the limits, the last check, the copies |
| `POST /v1/admin/connections` | A token for a script. It is shown once |
| `DELETE /v1/admin/connections/{connection}` | Cuts an app off at once. What it changed stays |
| `POST /v1/admin/assistant` | A token for `kanz mcp`, in `assistant.json`. The one before it stops working |
| `POST /v1/admin/check` | Works every month out again and compares |
| `POST /v1/admin/backups`, `…/open` | Makes today's copy again; opens the folder |
| `GET /v1/admin/export?format=json` or `csv` | Every record, as one JSON or as a zip of CSV files |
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
```

They hold for connected apps and the assistant. The owner's own app and command line have none. Over
one, the answer is `over_limit` and says to make the change in the app.

## The copies

Once a day, while it runs, the server copies the budget to `backups/kanz-<date>.db`. The copy is
opened and checked before it takes its name, which is also the daily check of the books. The last 30
are kept. `kanz backups restore <date>` puts one back when no server runs. The budget it replaces goes
to `backups/replaced-…`, and an app that was revoked since the copy was made stays out.

## Tests

- `crates/kanz-api/tests/api.rs`: every route and its token, the document, two clients that follow
  each other, a stale write, limits, export, copies.
- `crates/kanz-api/tests/timing.rs`: the time budgets over HTTP on the large sample. On the machine
  this was written on, reads take 0.1 to 3.7 ms, writes 1 to 2.3 ms, a six-month report 0.9 ms, the
  snapshot 4.8 ms and opening the file 150 ms.
- `crates/kanz/tests/commands.rs`: the lock, stopping, a server that was killed.
- `crates/kanz/tests/versions.rs`: a server of another version, and the writes it had when it was asked
  to stop.
