# The server

`kanz serve` owns the budget (D1, D4, D5). Every client reaches it over HTTP on this machine: the
desktop app, `kanz mcp` and the command line.

## Finding it

`kanz serve` listens on `127.0.0.1` on a free port, or on the one `--port` names. When it is ready it
writes `server.json` in the data directory, readable by the owner only, and removes it when it stops:

```json
{ "pid": 4242, "port": 41873, "url": "http://127.0.0.1:41873", "token": "…", "version": "0.1.0", "folder": "66306:1835021" }
```

The data directory is `--data-dir`, or `KANZ_DATA_DIR`, or `$XDG_DATA_HOME/kanz`, or
`~/.local/share/kanz`. It holds `kanz.db`, `queue.db`, `kanz.toml`, `backups/`, `exports/` once an
assistant has exported, `service.json` with [the service](#the-service), and the lock file `kanz.lock`. A second server on the same directory exits
with code 3 and names the first. A small file that Kanz writes there is brought to the disk beside the old
one before it takes its place, so a power cut leaves the one or the other. One that is empty all the same
stops nothing.

With an address on a private network it has `network` too: see
[your own devices](#your-own-devices). `open` says whether the server answers there. While it does
not, `why` says what is in the way.

```json
"network": { "url": "http://100.64.0.10:4765", "open": false, "why": "Cannot assign requested address (os error 99)" }
```

`server.json` may be left from a server that was killed. So it counts only when `GET /health` at its
address answers `app: kanz` with the same `pid`.

It also comes along when somebody copies the data directory of a server that runs. So `folder` says
which directory the server has, by its device and its number there, and the file counts only in that
one. A copy has no server until it starts its own, and nothing that is done on it reaches the first
budget. The numbers are the same in a container that shares the directory. A server from before
`folder` is used only when its process has `kanz.lock` of this directory open. One that is also older
is handled as below, which asks it nothing.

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
`desktop/src/server.ts`. Both ask for [the service](#the-service) first, which is not stopped but
started again.

## The service

`kanz service install` has the server run as a service of the person's own systemd, with no window and
nobody signed in. The guide for a person is [`guides/main-server.md`](../guides/main-server.md).

The unit is `~/.config/systemd/user/kanz.service`, or in `$XDG_CONFIG_HOME`. It runs `kanz serve
--as-service --data-dir <the folder>` by the whole path of the binary, and is enabled by the path of
its file, since systemd may have another folder of configuration than the terminal. `service.json` in
the data directory says where that file is. **While it is installed, the service is the server of this
budget:** whoever needs one and finds none asks for the service and starts nothing else.

**The unit says whose service it is.** People copy a data folder, and `service.json` comes along. So a
service counts as the one of this budget only when its unit starts a server for this very folder, by
whatever path. In a copy there is none: `status`, `remove` and `bring` leave the first one alone, and
`install` says for which folder the name is taken. A broken or lost `service.json` changes nothing.
When the file of the unit was deleted and systemd still runs it, the process says for which folder.

`bring` in `crates/kanz/src/service.rs` is the one place that starts it or starts it again, one caller
at a time under `service.lock`. The app runs it as `kanz service bring`, so only the binary knows
systemd.

| What `bring` finds | What it does |
|---|---|
| no unit for this folder, or one that systemd does not know | Nothing. The caller starts a server of its own, as without a service |
| another server has the budget | Nothing. An older one is stopped as above |
| the service answers, in this version or a newer one | Nothing. The caller uses it, or says to update |
| the service answers and is older | `systemctl --user restart`, once |
| nothing answers | `systemctl --user start` |
| systemd has not read the unit as it is now | `systemctl --user daemon-reload` before the start. Whoever wrote the unit may have ended before that |
| the unit or the program cannot be put in place, or systemd refuses | Nothing. When an older service runs, the caller says why. Otherwise it starts a server of its own |

- **The program.** Before a start the program of the unit is asked for its version. A package puts the
  new one at the same path, and that is all. When it is older than the caller, or gone, the unit gets
  the caller's own path: this is an app beside an older service. The files of an AppImage go when it is
  closed, so its binary is copied to `bin/kanz-of-the-service` in the data directory. The version only goes up. An older
  program could not open a budget that a newer one brought to its version.
- **An update that nobody notices.** The service looks every minute whether a newer binary is at its
  path. Once nobody asked it anything on this computer or the network for a minute, and no window
  follows it, it looks again, since that can take days. A copy that only follows the log does not count. When the newer one is still there, it ends with
  code 1 and systemd starts it. A binary that others can change is not taken.
- **Never two.** Every server takes `kanz.lock`. The service waits for it where another `kanz serve`
  ends with code 3, so it comes when an app or a command lets go. `kanz service install` asks a server
  that runs to stop first.
- **The screen.** The service may be older than the sign-in, and then it knows no screen. So before it
  opens the folder of the backups it asks `systemctl --user show-environment`, which a desktop tells
  its screen as it starts. `xdg-open` runs in a scope of its own there, so that the file manager stays
  when the service ends. It is waited for up to a second. Without a screen, or when it fails, the
  answer is a refusal that names the folder. Any other server uses the screen it was started on, and
  asks systemd when it has none.
- **Whose it is.** The app knows a server as its own by the token it started it with. The service has
  another one at each start, so closing the app leaves it.
- **When it does not come** within 10 seconds, the caller starts a server of its own: the budget can be
  used all the same. When systemd cannot be asked and the old server is in the unit's control group, it
  is left alone and the caller says why.
- **It does not give up.** `Restart=on-failure` after 5 seconds, with no limit, since nobody may be at
  that computer. A stop that a person asks for is no failure.
- **It makes no budget.** Without one it ends and is tried again, as when the disk with the budget is not
  there yet.
- **The network** need not be up: the address is [tried again](#your-own-devices). The address and its
  port are in `kanz.toml`, so they are the same after each start.

`kanz service status` asks systemd and the server. It says `running` only when the server that answers
is the process of the unit. A service that systemd runs and that does not answer yet has 5 seconds to,
since people and agents look right after a restart. It promises an update only when the service takes it
by itself, and says what to do otherwise. "With the computer" needs `loginctl enable-linger`, which Kanz
never runs. `remove` stops it and deletes the unit, `service.json` and the copy of the program, and
nothing else.

`KANZ_SERVICE_NAME` gives the unit another name, for tests.

## Routes

| Route | What |
|---|---|
| `GET /health` | `{"app": "kanz", "version": "0.1.0", "pid": 4242}`. The only route without a token. |
| `/v1/…` | Every operation of the registry, at the path of its definition. |
| `GET /v1/snapshot` | Everything the page needs to start: see below. |
| `GET /v1/events` | The event stream: see below. |
| `GET /v1/openapi.json` | The document made from the registry. |
| `/v1/admin/…` | Connections, tokens, devices, export and backups. For the owner, and for the assistant on the owner's computer. A script gets 403. |
| `/v1/copy/…` | For another machine that keeps a copy, and 403 for everyone on this computer: see [below](#what-a-copy-asks). |
| anything else | The page, from the files built into the binary. |

Every `/v1` route asks for `Authorization: Bearer <token>` and answers 401 without it. In the desktop
app the main process adds the header, so the page never sees the token (D4).

Fields in the path and the query are merged with the JSON body into the operation's input. A path and
a query hold only text, so the schema of the operation says which are numbers. `current` stands for
the month it is, in the place of `{month}`. A read answers with
its result. A write answers with the result all writes share.

A body of more than 2 MB is refused with 413 and a problem like any other, at both addresses. The rest of
it is read and thrown away, up to 64 MB: a client that still sends when its connection is closed would
not get to the answer, and would send the same again.

The owner's token has no limits. A client that holds it says which door it is with the header
`Kanz-Door: cli` or `mcp`, for the change log; without it, it is the app. A copy says every door, of the
one who made the change there. A connected app has a token
of its own, of which the file keeps the hash, and 401 once it is revoked.

What a token may do goes by the kind of its connection in the file, never by the header:

| Whose token | `/v1/…` | `/v1/admin/…` | Limits |
|---|---|---|---|
| the owner's, of this launch | all | all | none |
| `mcp`, the assistant on this computer | all | the operations at the door `mcp`, and not the export as an answer | those of `[assistant]`, none by itself |
| `token`, a script, and any kind this version does not know | all | nothing | those of `[limits]` |

An assistant sees and revokes the connections of the kinds `mcp` and `token`. Of any other kind it is
told what it is told of a number that nothing has. A `device` is no connected app for anyone, the
owner's page included: it has [routes of its own](#your-own-devices). Here its token is answered 401.

`docs/openapi.json` is the document of this version, for the page's generated types. After changing an
operation, write it again with `KANZ_WRITE=1 cargo test -p kanz-api --test api`. Beside what OpenAPI
asks for, each operation has `x-kind` and `x-input`, its whole input as one type.

## Your own devices

`kanz serve --host 100.64.0.10 --allow-remote` opens a second listener, for the owner's other
machines on a private network. The first one stays as it is. `[network]` in `kanz.toml` says the
same, for a server that is started without flags:

```toml
[network]
host = "100.64.0.10"
port = 4765            # this one without it
allow_remote = true
```

**The network has to encrypt.** Kanz speaks plain HTTP there, so somebody who can listen on the way
reads the budget and the token. Tailscale and WireGuard encrypt. The Wi-Fi of a home does not do it
between its machines.

Only an address of a private network is opened: `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`,
`100.64.0.0/10`, `fc00::/7`, and `127.0.0.0/8` and `::1` for two servers on one machine. `0.0.0.0`
and every other one is refused, with exit code 2. A connection that comes from outside these ranges
is closed without an answer, as when a router passes a port on, and the admin log says so: the port
may be open to the internet then.

An address that cannot be opened is tried again every 2 seconds, because a service may start before
the network does. The local listener does not wait for it. A command that runs a server for itself
never opens it.

`server.json` says under `network` whether the address is open, and why not. `kanz status` and `kanz
devices add` show it. **While it is not open, something else may answer there.** Any user of this
computer can take the port while Kanz is off, and a device that comes then sends its token to them:
plain HTTP does not say who answers. So the main server belongs on a computer whose users the owner
trusts.

### What a device may ask

| | On this computer | On the network |
|---|---|---|
| Whose token counts | the owner's, `mcp`, `token` | `device`, and no other |
| `/v1/…` | all | what is in the list `FOR_DEVICES` |
| `/v1/admin/…`, the page | as [above](#routes) | never |
| `GET /health` | `app`, `version` and `pid` | `{"app": "kanz"}` |
| Without a good token | 401 | 401 for every path, also for one that does not exist |

`crates/kanz-api/src/routes.rs` makes every route of both listeners. **One that is added is closed on
the network until it is written in `FOR_DEVICES`,** and the test fails until it is in its table with
whom it is for. A device has the whole budget without limits, and gets 403 for the rest.

Two routes that a script has are not for a device: `POST /v1/start`, because a budget is started by
somebody who is at the main server, and `GET /v1/openapi.json`, which describes the listener on this
computer.

### What a copy asks

`src/copy.rs`. `GET /v1/copy/hello` says who this main server is, `GET /v1/copy/file` sends the whole
budget, and `GET /v1/copy/log` the change log and then each change when it is saved. They are in no
registry, so no assistant has them. What is in them, and the headers a copy sends with every request,
is in [syncing](sync.md#between-the-two-servers).

- The headers are looked at in `auth::check`, after the token and before the body, and only for a
  device on the network. They are looked at again when a write waited for a swap. The
  refusal says with `Kanz-Opened` which file they were compared with.
- The log wakes up for each version that is saved and reads what is new in the file. So nothing is kept
  for a copy that is slow, and nothing is missed. While it waits it does not have the file. All logs
  together have 4 places to read in, apart from the 16 for requests: each change wakes all of them, and
  no request may be refused for that. A place is had only while a part is read, and the next one goes to
  whoever has waited longest. So no device can keep all 4, however many logs it follows.
- A copy that follows the log, or gets the file, keeps a server up that stops when nobody needs it
  (`Api::unused_by_anyone_for`). It does not hold up one that wants to start again, such as after an
  update (`Api::unused_except_by_copies_for`).
- A change that cannot be read ends the log with `event: damaged` and has a line in the admin log.
- A download lets go of the budget before its first byte, and keeps its place for work until its last.
  It is one of the 8 of its device.
- The system closes a connection of the network when nothing that was sent is taken for 30 seconds.

### Letting one in

`kanz devices add laptop --to laptop.kanz` writes a file with the address and the token. It is
readable by its owner only. A disk that does not keep that, like many USB sticks, is refused before
anything is in the file. The command makes the token itself and tells the server only the hash, so the
token is in that file and nowhere else.

| Route | What |
|---|---|
| `GET /v1/admin/devices` | The devices, revoked ones included |
| `POST /v1/admin/devices` | Lets one in, by the hash of its token |
| `DELETE /v1/admin/devices/{device}` | Cuts one off, and closes all it has open |

They are for the command line: the app and MCP do not have them. The lines of the admin log about
devices and the network start with `Network: `, and an assistant does not get them. They are left out
before the lines are counted, and the devices have numbers of their own, from 1 000 001 on. So an
assistant finds no gap.

When `devices add` loses the answer of the server, the device may be in the list without a file. The
command says to look at the list and to revoke that one first.

### Cutting one off

Who asks is looked up when a request comes in, and a write may wait for the budget after that. **So
`queue.db` is asked again once the write has the budget** (`store_for` in `kanz-commands`), for a
device, a script and an assistant alike. The owner's writes do not ask it, so another program that
locks that file does not hold them up. A revocation does not wait to begin: the next request gets
401, however busy the budget is, and the writes that wait are refused. Then it waits for the write
that runs, and is answered. From there on nothing more of that one is written, in the budget, in the
admin log or as an export.

Everything a device has open is closed as soon as it is revoked. The event stream of a script or an
assistant ends then too, whichever file is served. It gets nothing more, also when it was revoked in
the moment in which the stream began.

### Those who have no token

Everyone on the network can open a connection. These hold it to little:

| What | How much |
|---|---|
| A connection without a good token | 5 seconds, and one refusal closes it. What was asked by then gets its answer, so a device waits for a server that is busy |
| Such connections | 64 from one address and 256 in all. One more takes the place of another: of the address with the most, one that was refused, then the oldest |
| Connections of one device | 64. The oldest gives way |
| A refusal | At once for the first 3 of an address, then after 250 ms, twice as long each time, 2 seconds at most. Forgotten after 10 minutes |
| Addresses that are remembered | 1 024. With that many, the others wait the 2 seconds |
| What is read of a refused request | 64 KiB, for 1 second |
| The admin log | A line for the first, then one a day with how many there were. Those from outside a private network have a line of their own |
| Work for the devices | 16 requests at once, and 8 of one device. More are refused with 503 and the code `busy`, and the connection is closed |

**A good token never waits,** also not from an address that sent wrong ones. So nobody can lock a
device out by being wrong in its place, and a connection of a device never gives way to a stranger.
Somebody who fills the network itself can still slow it down for everyone.

**The limit is on the work and not on the connections.** What a request asked for goes on when its
connection is closed, on one of 512 threads that both listeners share. So a request from the network
gets one of 16 places, which is given back when its work has ended. A device has 8 of them at most, so
one that asks without end leaves room for another. Two that do can fill them all.

The look at the token takes a place, and the work takes one once the whole request is here. A request
that finds none is refused at once, and its connection is closed, whichever of the two it was: nothing
was done, and it can be sent again on another connection. One that waits for a swap keeps its place,
and is never `busy` because of the swap. The listener on this computer never waits for a place. An event
stream has none while it lasts. The hashes of the tokens of the devices are kept in memory too,
so a token that is not known is refused without a place and without a look into the file.

`src/network.rs` has the connections, `src/connections.rs` who gives way, `src/places.rs` the places,
and `src/tries.rs` the waiting. A connection belongs to a device from its first good token on. When the device is revoked,
all of its connections are closed, with whatever they were being sent.

## A write

Beside its own fields every write takes:

| Field | What |
|---|---|
| `dry_run` | Work out the effect and change nothing. |
| `idempotency_key` | A text the caller chooses. The same key again answers with the first result and writes nothing. |
| `reason` | Why, in the caller's words. Kept with the change. |
| `based_on` | The version the caller had seen. Refused with `stale` when what it touches changed since, by anyone. For an undo or a redo that is every record it would touch, those of later changes that go too as well. What was done with the change itself does not count. A dry run does not compare. |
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

A refusal has a status of 4xx, 503 for `busy` or 507 for `disk_full`, and one shape:
`{"code", "message", "next", "candidates", "changes"}`.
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
client holds. Every answer under `/v1` has a header `Kanz-Opened` with the file it is of, a refusal
too, at both addresses. Only one that came before the file was looked for has none, and a 401 never
has one: it would tell a stranger that a budget is there, and when another one was opened. It is
`<history>-<random>`: the second part is another text each time a file is served, and the first stays
for as long as a number stands for the same record. A client gives it back as
`GET /v1/events?after=812&opened=…`, and gets `restart` when another file is served by now, or the
server was started again. Without `opened` only the version is looked at.

`event: day` says that the date changed: `{"today": "2026-12-16"}`. The interest of that day came
before it, as changes.

When the server stops, it ends the streams and finishes the requests it has. Then it looks at the
file once more, which puts the last changes into `kanz.db`. `kanz serve` waits for all that is still being
written, closes the budget, and only then lets go of `kanz.lock`. So whoever opens the budget next needs
the lock first. In a test, which has no lock, `Server::start_again` ends the first server before the next
one opens the file.

## Changing to another file

A server can go on with another budget file while clients ask (`Api::swap`, `src/file.rs`). No route
and no command does it: a copy does it [by itself](#offlinedb) when its main server is away, and when it is
back.

- **One request, one file.** A request takes the file once its body is here, and has that one to its
  answer. Its token is looked up when it comes in, and again when a swap came between.
- **Writes wait, reads do not.** What is no `GET` takes a turn. A swap waits for the turns that were
  taken, and later ones wait for the swap and go to the new file, where one of another history is
  refused. The checking of the books and a
  backup that were asked for have a turn too, so a swap waits for them, and the writes behind it.
  The daily backup has none. A read goes on with the file it began with.
- **Each file has its own event stream.** Its clients get `restart` as the last thing, so nothing of
  the old file comes after it and nothing of the new one before it.
- **The old file is closed** when its last reader has ended, and only then does the swap return.
- **A swap that fails** changed nothing. All that can fail is done before: the new file is another
  one, is there, can be read, has its interest of the day, and knows the devices.

The connected apps, the devices and the admin log are in `queue.db` and belong to the machine,
whichever file is served. A swap lets nobody in and shuts nobody out. The owner's token is of the
launch, and stays. A connection of a device goes on as that of the same device, and closes when it is
revoked, whichever file was served when it began.

Each open budget has the hashes of the devices in memory. The next file was opened a while ago, so it
reads them again once the swap has its turn: from there on nobody can be let in or revoked before the
change. Who is let in is asked of `queue.db` each time, so an old hash in memory lets nobody in.

**A write stays with the history it was made for** (R49 to R53 in [Syncing](sync.md)). A client sends
the `Kanz-Opened` that its numbers are of with each write:

| The header | The write |
|---|---|
| The history of the file that is served | is made, and `based_on` is compared with the changes of that file |
| Another history, or a text that names none, or two of them | is refused with `stale`, also without `based_on` and also a dry run |
| None, or an empty one | is for the file that was served when the request came in |

The key of a write is looked for before that, in `kanz.db` first when another file beside it is
served. An answer that is found there has `<history>-before` as its `Kanz-Opened`: its version is not
one of the file that is served. Reads and the routes under `/v1/admin` do not look at the header.

The header of an answer is that of the file it was made on, and that of a refusal the one that is served by
then. Whoever was revoked while the write waited gets 401 before any of this, and never `stale`. At both
addresses the history is taken when the request comes in (`MadeFor` in `src/auth.rs`), before it
waits for its body, a place or a swap.

### Replacing the file

A swap needs both files open. When another file takes the very name of the one that is served, such as
a download, there is one pause in which nothing is (`Api::replace`, R4 in [Syncing](sync.md#the-files)).

1. It waits for its turn, as a swap does.
2. **From here on reads wait too.** The event streams end with `restart`, and the requests that have the
   file finish. A write that comes now is for the file that was served last (R53): it is refused with
   `stale` when the next one has another history. So work that takes long, such as a download, is done before the pause and without the
   file.
3. The budget is given to the caller whole. `Commands::close` closes it: its `-wal` is in it then, and
   `queue.db` stays open.
4. The caller decides it in `queue.db`, puts the new file in its place and opens it
   (`Machine::replace`, `Closed::open`). When it is refused before that, it opens the old one again.
5. Whoever waited goes on. The clients that followed come back for the snapshot.

It goes on when the one who asked for it is gone. When no file can be opened after it, the server tries
again every 20 seconds, and every 2 after a machine joined or left. Until then nobody can be looked up, so **only the token of the owner is told
why**. Everybody else gets the same 503, `busy`, and on the network an address waits for it as for the
refusal of a wrong token, with no line in the admin log. `kanz-sync` uses a replacement for a download
and for joining, and whatever replaces a file later uses it too.

**Never wait for a replacement while you have the file:** it waits for you.

### offline.db

`Served` in `src/file.rs` decides which of the two files of a copy is served, by one rule: `offline.db` as
soon as something waits for the main server, and `kanz.db` otherwise (R2, R46 and R48 in
[Syncing](sync.md#two-files-one-server)).

| Function | When | What it does |
|---|---|---|
| `to_show` | A budget is about to be served: at a start, after a replacement, and when it could be opened again | Gives an `offline.db` when something waits. When it cannot be made it gives the budget itself, and the one from before goes or is kept (R2) |
| `go_offline` | The follower has a change for which there is no main server | A swap. The file is made while the writes are stopped, so all that they queued before is in it. One that lacks a change is made again, in a pause, since the next one has its name. When it is the last whole budget it stays, and this is refused |
| `show_what_waits` | The connection went, or a try came to nothing | The same, only when something waits that is not shown |
| `come_back` | The queue is empty | A swap to `kanz.db`, unless something is queued by the time the writes are stopped. `offline.db` is removed once `kanz.db` could be read |

A request that finds something wrong while an `offline.db` is served tells the follower, with the name of the
file that it had. When that one is damaged, another one is made before the state says anything. Several requests
can find it at once. What the others say is of a file that is gone by then, and a person who was told to look at
the disk for that would find nothing.

One of these runs at a time, and each goes on when whoever asked for it is gone. `Commands` of an
`offline.db` have those of `kanz.db` in them (`Commands::confirmed`). The log is written there and the queue is
sent from there, whichever is served, so a page that shows `offline.db` hears nothing of what the main server
brings until the way back. Joining, leaving and a download are about `kanz.db` too: `Api::replace` leaves an
`offline.db` first.

### A copy

A machine that follows a main server serves its `kanz.db` like any other, or the `offline.db` made of it. No interest is added there and
no daily backup made: the main server does both (R1, R5). Once it leaves its main server it does both
itself, from that day on. What the log brings is written by `Commands::accept`, and goes to the page as a
patch like every change.

**A write on a copy** goes the same way through `write` in `src/operations.rs`, whichever door it came by:

1. On an `offline.db` it is made at once, by the ordinary `Commands`, which queue it before they make it. The
   answer has `queued`. The follower is only told that something waits. When the file has to be made again
   first, `Commands::write_here` has no answer and did nothing, and the write goes on with the next step.
2. Otherwise `Commands::find` looks for its key. A change that is over is answered at once.
3. The request lets go of the budget and hands the write to `Following::write` of
   [`kanz-sync`](sync.md). That one queues it, sends it, and waits for the log. When there is no main server it
   has `offline.db` made, and says that the write begins again.
4. The request takes the budget that is served by then, and reads the answer from it. When nobody knows
   what became of the change, the answer has `queued`. It has the numbers of `offline.db` when that is served,
   and none when it could not be made.

It begins again, five times at most, when the machine is no copy any more or another file is served by the
time the write has its turn. After that it is refused with `busy`. A dry run is answered from the budget here.

A copy whose `kanz.db` is lost or damaged has nothing to serve until it comes again. What asks for the
budget gets a 503 with the code `no_budget`, what became of the file, and where a whole one is kept. While an
`offline.db` is served that one goes on (R4). What belongs to the machine is answered:
`get_sync`, `connect_main`, letting an app in, cutting one off, `get_status` with the apps, and the
admin log. So is whoever asks again, with its key, for a change that is in the queue. `get_status` has the
reason in `no_budget`.

**A main server answers the same** once somebody put another file in the place of its `kanz.db`, or removed
it, while Kanz was running ([why](sync.md#the-files)). There `get_sync` and `connect_main` are refused too.
The server looks at the file every 2 seconds, also when nobody asks, and puts the last changes into it: that
is how it knows an older copy of the file ([why](store.md)). The event streams end with `restart`,
and the page then shows the reason in place of the budget until it can load one.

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

`kanz.toml` in the data directory has them, and the server reads it when it starts. The server makes
the file when there is none. A device has no limits.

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
So it is always one of `kanz.db`. One of an `offline.db` would take the place of the backup of the budget, and
could be restored as if it was the budget. `backups::make` goes to `Commands::confirmed` for that, also when
somebody asks for a backup while an `offline.db` is served. A copy makes none by itself.

`kanz backups restore <date>` restores one when no server runs. The budget it replaces goes to
`backups/replaced-…`, whatever state it is in. The connected apps and the devices are not in a backup,
so they stay as they are: one that was let in is let in, and one that was revoked stays out. In an
empty data directory it brings the budget and none of them. A file that does not add up or is no budget is refused,
and so is the backup of another budget where one was started. [The store](store.md#queuedb) says how
the file is replaced.

## Tests

- `crates/kanz-api/tests/api.rs`: every route against every kind of token, the document, two
  clients that follow each other, a stale write, limits, export, backups.
- `crates/kanz-api/tests/network.rs`: the table of who each route is for, held against every kind of
  token on both listeners, also a device that is in `queue.db` from before. A device that is revoked,
  also while its writes wait, one that is let in or revoked around a swap, 600 writes at once
  beside a read on this computer, a flood of wrong tokens beside a device, those who say nothing or
  come from outside, a server that stops. All of it at `127.0.0.1`.
- `crates/kanz-api/tests/copy.rs`: the file and the log while others write, the budget that is built from
  the log alone, every header that is wrong and what is kept of it, a swap, a restored backup and a stop
  in the middle, a device that is revoked in the middle, a download that nobody reads, what a crash
  leaves, and the bytes of both searched for everything that belongs to the machine.
- `crates/kanz-commands/tests/revoked.rs`: 60 writes that wait while the one who sent them is revoked,
  for each kind of token, and a budget that was opened before that.
- `crates/kanz-api/tests/swap.rs`: 1 000 swaps under reads and writes, who waits for a swap, what
  the clients get, the files that stay open, a swap that fails.
- `crates/kanz-api/tests/opened.rs`: a write that crosses a swap, a replacement, a restart or a restored
  backup, its retry, a header that names no file, an undo from an old list. The same at the network address, and
  that nobody without a token learns which file is served.
- `crates/kanz-api/src/file.rs`: who waits for a replacement, one that is refused, one that ends in the
  middle, and a file that cannot be opened after it. A change that is queued while a swap to `offline.db`
  waits, and one that is while the swap back does.
- `crates/kanz-api/tests/follow/writing.rs`: writes on a copy, with a bad network between the two.
  `alone.rs` beside it: the same copy while its main server is away.
- `crates/kanz-api/tests/timing.rs`: the time budgets over HTTP on the large sample, and a write on a copy
  over a network that is 3 ms slower. That one is the disk most of all: it is written to seven times, on
  both machines together, and each time it is waited for. On the machine
  this was written on, reads take 0.1 to 3.7 ms, writes 1 to 2.3 ms, a six-month report 0.9 ms, the
  snapshot 4.8 ms, opening the file 150 ms and changing to another file 2.8 ms.
- `crates/kanz/tests/commands.rs`: the lock, stopping, a server that was killed.
- `crates/kanz/tests/update.rs`: the first command after an update from 0.2.0, cut at every step, and
  who gets in after it, after going back and after a restored backup.
- `crates/kanz-commands/tests/restore.rs`: what a restored backup changes, who is let in after it, and
  which are refused.
- `crates/kanz/tests/devices.rs`: the addresses that are refused, the file of a device, where its token
  is not, an address that something else has first, an answer that is lost, and a disk without room.
- `crates/kanz/tests/versions.rs`: a server of another version, and the writes it had when it was asked
  to stop.
- `crates/kanz/tests/assistant.rs`: a file that is replaced or removed under `kanz mcp`.
