# The command line and MCP

`crates/kanz` is the binary. Both of these are clients of the routes, like the page: neither knows a
rule, and neither opens the budget past the server.

## Reaching the budget

1. A server that has the data directory is used: `server.json` says where, and `GET /health` that it
   is alive. An older one is replaced by a server in the background, and a newer one is left alone and
   the command refused: see [the server](server.md#a-server-of-another-version).
2. Without one, a command takes the lock and runs the same server inside itself, on a free port, for
   as long as the command. So there is one way in, and a second process cannot have the file.
3. When something has the lock and does not answer, it is starting or stopping: it is waited for, up
   to 10 seconds.

`kanz mcp` starts `kanz serve --quit-when-unused` in the background instead of 2, because an assistant
asks many times. That server stops after ten minutes without a request or a window that follows it.
What happens when Kanz was updated or removed since the assistant started is in
[the server](server.md#an-update-under-an-assistant).

Both ask for [the service](server.md#the-service) where it is installed: `kanz mcp` starts it in the
place of a server of its own, and an older one is started again by systemd. A single command that finds
no server still does 2.

`init`, `migrate`, `seed`, `backups restore` and `promote` work on the files themselves, under the lock.

`connect`, `disconnect`, `sync` and `conflicts` are clients like the others. `connect` may be the first
thing Kanz does on a computer, so it makes the data directory. A server that is only there for one command
(2) looks at the main server when it is asked about it or for a change, and not for any other command. A
copy follows while a server stays: a window, `kanz serve` or the service.

A change that is queued on a copy says so in its first line, and the command ends with 0: it is kept, and
the next server that runs there sends it. It is in what every other command shows from then on.

**Where no server runs,** a command that changes something waits for the main server, 3 seconds at most, and
sends what waited before it. A command that only reads the budget asks nobody. So on a computer where nothing is
changed any more, what waits stays there until `kanz sync status` or `kanz sync now`, which ask the main server.

## Commands

Every operation of the registry is a command, with its name in dashes: `kanz get-month 2026-12`,
`kanz assign --category Groceries --add 50 --dry-run`. The fields are options, and what the route names
is given in its place. A list is written with commas and anything deeper as JSON. `kanz help <command>`
says what one takes.

| Command | What |
|---|---|
| `init` | An empty budget and `kanz.toml` |
| `serve [--port N] [--quit-when-unused]` | The server |
| `serve --host ADDRESS --allow-remote [--port N]` | The same, and [your own devices](server.md#your-own-devices) reach it at an address of a private network. The port is the one there, 4765 without it |
| `mcp` | The budget for an assistant |
| `status`, `limits`, `check`, `migrate` | The file and what holds for it. `limits` has those of scripts and of the assistant |
| `tokens create\|list\|revoke` | Tokens for scripts |
| `connections list\|revoke\|assistant` | The apps that may connect; `assistant` lets `kanz mcp` in again |
| `devices add NAME --to FILE`, `list`, `revoke` | Your other machines. `add` writes the file that lets one in, and prints nothing secret |
| `connect FILE [--replace]`, `disconnect` | Makes this computer [a copy](sync.md) of the main server that wrote the file, and ends that |
| `promote [--yes] [--even-if-it-answers]` | Makes this copy [the main server](sync.md#making-a-copy-the-main-server), in the place of one that is lost. Without `--yes` it changes nothing and says what would be missing. The second option is for a main server that still answers |
| `sync status\|now` | How the copy is, and a try at once |
| `conflicts list`, `conflicts settle NUMBER --keep mine\|theirs [--based-on VERSION]` | [What was set aside](sync.md#conflicts) since both computers changed the same thing, and the choice about each |
| `service install\|status\|remove` | [The service](server.md#the-service): the server with no window and nobody signed in |
| `update [--check]` | [The newest version](updates.md#the-command) in the place of this program. `--check` only says whether there is one |
| `export [--format json\|csv] [--to FILE]` | Everything, never over a file that is there |
| `log [--limit N] [--admin]` | The changes, or what was done to the file and the connections |
| `backups list\|make\|open\|restore` | The daily backups |
| `seed [--large]` | The sample budget, in an empty data directory |

`--data-dir` says where the budget is and `--json` answers with what the route answered. Without it
the answer is laid out from its shape, so a new operation needs no code here. A refusal goes to the
standard error.

| Exit code | Meaning |
|---|---|
| 0 | done |
| 1 | refused, or failed |
| 2 | the command line or a value in it was not understood |
| 3 | a server has the data directory |
| 4 | the books do not add up |

## MCP

`kanz mcp` speaks MCP over its standard input and output. To connect an assistant, give it that
command.

- **It stays with one budget.** It keeps the `Kanz-Opened` of the last answer and sends it with each
  write. After a backup was restored, a write with an old number is refused with `stale`, until the
  assistant has read something. The first answer of the other budget says `budget_replaced`. The
  command line sends no `Kanz-Opened`: each command is for the budget it finds.
- **Tools** are the operations at the door `mcp`: the same names, inputs and answers as the routes.
  Only `patch` is left out, which is for a client that holds the budget. Each says whether it reads,
  writes or takes something away.
- **What Settings does** is there too: `get_status`, `check_books`, `make_backup`, `open_backups`,
  `export_budget`, `add_connection`, `revoke_connection` and `get_admin_log`. They are not in History
  and cannot be undone. `export_budget` writes a file in `exports/` beside the budget and answers with
  where it is, so the budget does not go through the conversation.
- **What it does not have**: `connect_assistant`, because one that was cut off must not let itself in
  again, what only the command line has, like `backups restore`, `promote` and `service`, and the devices: an assistant is not
  told that there are any.
- **Syncing** is there too: `get_sync`, `sync_now`, `connect_main`, `disconnect_main`, `list_conflicts` and
  `settle_conflict`. `connect_main` takes the path of the file and never a token. Which side of a conflict is
  kept is the person's choice, and the instructions of the server say so.
- **Resources**: `budget://overview`, `budget://setup` and `budget://month/2026-12`.
- **Prompts**: `monthly-review`, `weekly-check-in`, `clear-to-dos` and `can-i-afford`.
- **Text from outside.** An answer with titles, notes or sentences that quote them has a field
  `text_from_outside` that names those fields: titles and notes, the latest change, what was done on both
  sides of a conflict, and the names of the connected apps. A refusal has it too, because its message may
  quote a name.
  The instructions of the server say that they are data.
- **The token.** The first call makes a connection of its own and keeps its token in
  `assistant.json`, readable by the owner only. So Settings can cut it off, and `[assistant]` in
  `kanz.toml` can give it limits. It has none by itself. No answer has a token in it, except the one of
  `add_connection`, for the script it is made for. Once it was cut off it does not let itself in
  again: `kanz connections assistant` or Settings does.

Nothing in the app says that an assistant made a change: it is a change in History like any other. The
change log in the file keeps the door it came by.

## Tests

`crates/kanz/tests` runs the binary. With `crates/kanz-api/tests/api.rs` it holds the routes, the
tools and the commands against the registry, so an operation that lacks one of them fails the build.
`docs/parity.json` has the operations, and those of syncing. `service`, `init`, `serve` and the like are no operations but
tasks of the command line, so they are not in it.

`tests/sync.rs` has two servers that are programs of their own: a copy that follows with no window, the
same answer of `get_sync` over HTTP, MCP and the command line, a copy that is killed at every step of
joining, of leaving and of a change, a main server that is killed when it has saved one, and a copy that
lost its budget.

`tests/alone.rs` has a copy whose main server is away: killed at every step, a disk that is full, `kanz mcp`
and the command line side by side, and conflicts that an assistant and a command settle.

`tests/journal.rs` leaves the budget as a power cut does in the middle of a write to the file, and goes
through every command with it.

`tests/service.rs` has a stand-in for systemd, `tests/files/systemctl`. `KANZ_REAL_SYSTEMD=1` runs the
same tests with the systemd of the user: each has a unit with a name of its own, a temporary data
directory, and takes its unit away at the end. `scripts/service-smoke.sh` starts a whole computer
again, in a container.
