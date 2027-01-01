# Kanz

A personal budgeting app for one person, in the style of envelope budgeting: every amount gets a
job, categories roll over, goals and loans are part of the budget. A Rust server holds the budget; a
React page in an Electron window, an MCP server and a command line are its clients. The design is in
[`docs/plan.md`](docs/plan.md) and the workflow in [`AGENTS.md`](AGENTS.md). **Read both before your
first change.**

## The layers, and what each may not know

| Layer | Owns | Must not know |
|---|---|---|
| `crates/kanz-core` | the rules: money, dates, months, targets, loans, report maths, the formatter | files, the clock, SQL, HTTP |
| `crates/kanz-store` | the two SQLite files (the budget, and what belongs to the machine), migrations, the change log, undo and redo | HTTP, the words shown to a person |
| `crates/kanz-ops` | what each operation asks for, checks, changes, answers and says, from the budget in memory | files, the clock, SQL, HTTP |
| `crates/kanz-commands` | the registry: every operation once, dry runs, retries, limits, undo | HTTP, MCP |
| `crates/kanz-wasm` | the rules in the page: the confirmed budget, the writes that wait, the shown budget | files, the clock, HTTP |
| `crates/kanz-sync` | what has to do with a main server: which addresses are allowed, the states of a copy, the connection, the download, the log, sending what is queued | HTTP routes, what an operation means |
| `crates/kanz-api` | routes made from the registry, the event stream, the token, OpenAPI, the embedded page | what an operation means |
| `crates/kanz-mcp` | MCP tools made from the registry, calling the routes | the store |
| `crates/kanz` | the binary: `serve`, `mcp`, the admin commands | the rules |
| `ui/` | the React page and its store | the disk, Electron, whether the server is on this machine |
| `desktop/` | Electron: start the server, the `kanz://` protocol, the window | anything about budgets |

## Rules that matter most

- **Every figure comes from `kanz-core`.** No other layer works out an amount, a balance or a date.
- **The HTTP API is the only way to the budget.** Only `init`, `migrate`, `check`, `export`,
  `backups` and `seed` open the file, under the server's lock.
- **Every write is one transaction, one change set, and can be undone.** The balance identity is
  checked before it commits.
- **Parity:** one definition of an operation makes its route, its MCP tool and its command.
- **Fast is tested.** The time budgets in `docs/plan.md` are held by tests in CI.
- **Offline:** nothing at run time needs the network. Only the updater of the app goes there.

## Commands

| Command | What it does |
|---|---|
| `scripts/checks.sh` | The fast tier: the pre-push check, and what `CI passed` waits for |
| `scripts/checks.sh <part> [part...]` | Only these parts of it, one after the other, as CI runs them: `lint`, `kanz`, `commands`, `api`, `follow`, `crates`, `times`, `ui`, `desktop` |
| `scripts/install-hooks.sh` | Installs the pre-push hook that runs it |
| `scripts/secrets.sh` | gitleaks over the history (needs `gitleaks`) |
| `scripts/release.sh X.Y.Z prepare`, `branch`, `tag` | The steps of a release: see `docs/RELEASING.md` |
| `cargo test --workspace` | The Rust tests; the toolchain is pinned in `rust-toolchain.toml` |
| `KANZ_REAL_SYSTEMD=1 cargo test -p kanz --test service` | The tests of `kanz service` with your own systemd, under names of their own |
| `scripts/service-smoke.sh [binary]` | The service on a computer that starts again with nobody signed in, in a container (needs docker) |
| `scripts/between-versions.sh` | A copy and its main server with two versions of Kanz: the last release that can sync, or develop before this branch, and this one |
| `scripts/two-machines.sh <main> <copy> [case]` | Syncing on two real computers, over ssh, with the sample budget in a folder of its own. It needs `cargo build --release -p kanz -p kanz-relay` first |
| `cargo run -p kanz-relay -- 127.0.0.1:4777 100.64.0.10:4765` | A bad network between a copy and its main server, for trying: it cuts, waits and is silent. `crates/kanz-relay/src/main.rs` has its lines |
| `KANZ_REQUIRE_TIME_BUDGETS=1 cargo test --workspace --release --test timing` | The strict time budgets |
| `KANZ_LONG=1 cargo test -p kanz-api --test three -- --nocapture` | 10 000 random runs of a main server and its copies in place of 200, and of one copy in place of 100. `KANZ_SEED=17` goes through one and says all that happens in it; `crates/kanz-api/tests/three/main.rs` has the other variables |
| `cd ui && npm run dev` | The page with the budget of the `kanz serve` that runs |
| `cd ui && npm run dev:mock` | The page with the sample budget, no server; every part is at `#/gallery` |
| `cd ui && npm run lint`, `typecheck`, `test`, `build` | The page's checks, and its build in `ui/dist` |
| `cd ui && npm run types` | The page's types, made from `docs/openapi.json` |
| `KANZ_WRITE=1 cargo test -p kanz-wasm --test recorded` | Records the answers of the mock mode again |
| `cd ui && npm run compare -- budget` | Lays a screen over its mock (needs Chromium): see `docs/architecture/ui.md` |
| `npm run dev --prefix desktop` | Builds the server, the page and the shell, and opens the app with its data in `.dev-home/` |
| `npm run smoke --prefix desktop` | Opens the app without a screen and checks it; `-- --fake` uses stand-ins for the server and the page |
| `npm run package --prefix desktop` | Builds the AppImage and the .deb in `desktop/out/` |
| `desktop/scripts/package-smoke.sh` | Opens both packages on a clean Ubuntu with no network (needs docker) |
| `desktop/scripts/update-smoke.sh` | Has both packages update themselves, on a clean Ubuntu with no network (needs docker and `/dev/fuse`) |
| `node desktop/scripts/manifest.mjs X.Y.Z <folder>` | Writes `latest-linux.yml`, which the updater reads, beside the packages of a release |
| `desktop/scripts/icon.sh` | Draws the icon's PNGs from `docs/design/logo.svg` (needs `rsvg-convert`) |
| `cargo run -p kanz -- --data-dir /tmp/kanz seed` | The sample budget; then `KANZ_TODAY=2026-12-15 cargo run -p kanz -- --data-dir /tmp/kanz serve`, or any command |
| `KANZ_WRITE=1 cargo test -p kanz-commands --test parity` and `-p kanz-api --test api` | Write `docs/parity.json` and `docs/openapi.json` again after changing an operation |
| `KANZ_WRITE=1 cargo test -p kanz-commands --test data_format` | Writes `docs/data-format.json` again after raising `DATA_FORMAT` |
| `KANZ_WRITE=1 cargo test -p kanz-commands --test formats` | Writes the queue of this version for the tests of later ones, when it is not there. `scripts/release.sh` runs it |

A new crate under `crates/` is picked up with no change to the scripts. New commands are listed here
by the issues that create them.
