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

## Routes

| Route | What |
|---|---|
| `GET /health` | `{"app": "kanz", "version": "0.1.0"}`. The only route without a token. |
| `/v1/…` | Every operation of the registry, at the path of its definition. |
| `GET /v1/snapshot` | Everything the page needs to start: see below. |
| `GET /v1/events` | The event stream: see below. |
| `GET /v1/openapi.json` | The document made from the registry. |
| `/v1/admin/…` | Connections, tokens, export and backups. Only the owner's own token is let in; a connected app gets 403. |
| anything else | The page, from the files built into the binary. |

Every `/v1` route asks for `Authorization: Bearer <token>` and answers 401 without it. In the desktop
app the main process adds the header, so the page never sees the token (D4).

Fields in the path and the query are merged with the JSON body into the operation's input. A read
answers with its result. A write answers with the result all writes share.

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
`message` says what is wrong in a sentence for a person and `next` what to do about it.

## The snapshot and the event stream

The page holds the whole budget in memory, without its transactions, and works everything out of it
with the same Rust as the server (D8). `GET /v1/snapshot` gives it what to start from:

```json
{ "version": 812, "today": "2026-12-15", "snapshot": { …the records and kept totals… } }
```

`GET /v1/events` is a stream of server-sent events. Each has the version as its `id`:

```
event: change
id: 813
data: {"version": 813, "change": 813, "kind": "do", "did": "…", "patch": [ {…a record before and after…} ]}
```

A client applies patches in the order of their version. After a lost connection it sends
`Last-Event-ID` and gets what it missed; when that is too long ago it gets `event: restart` and loads
the snapshot again. `event: day` says that the date changed: `{"today": "2026-12-16"}`.
