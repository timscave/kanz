# Architecture

One file per area, kept true by the pull request that changes the area. Each says what the area owns,
the decisions behind it (by their number in [`../plan.md`](../plan.md)), how it works and how it is
tested.

| File | Area |
|---|---|
| [core.md](core.md) | the rules: money, dates, months, targets, loans, reports, and the budget in memory |
| [store.md](store.md) | the file: records, kept totals, the change log, undo and `check` |
| [commands.md](commands.md) | the operations: the registry, what a write takes and answers, limits, the sample budget |
| [server.md](server.md) | how clients reach the budget: routes, the token, writes, the snapshot, the event stream, limits and backups |
| [command-line.md](command-line.md) | the `kanz` command and MCP: how they reach the budget, the commands, the exit codes, the tools |
| [ui.md](ui.md) | the page: its store with the rules in it, the mock mode, the frame, the shared parts, the keys, and how to compare a screen with its mock |
| [desktop.md](desktop.md) | the window: finding or starting the server, `kanz://app`, what the page may not do, the packages |
| [updates.md](updates.md) | the app updating itself: the states, choosing a release, installing it, the button |
| [sync.md](sync.md) | two machines: the main server, a copy and its queue, the states, conflicts, and replacing the main server |

A file appears with the first issue that builds its area. `sync.md` came before the code: it is the
design that the issues of "Two machines" build.
