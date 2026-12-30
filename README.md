# Kanz

A personal budgeting app for the desktop, in the style of envelope budgeting: every amount gets a
job, categories roll over, and goals and loans are part of the budget.

![Home, with what there is to do and one overspent category open](docs/pictures/home.png)

- **Home** lists what needs doing, and each thing is settled there: a transaction without a category,
  a category that is overspent, a target to fund, an account to reconcile.
- **Budget** shows a month as bars or as figures.
- **Goals** says what each one needs every month, and when a loan is paid off.
- **History** keeps every change, and each one can be undone.
- **Everything works from the keyboard.** Ctrl K finds any screen, category, account or action.

There is no account to make and nothing to sign in to. The budget is a file on your computer, and the
app works without the internet. It goes there for one thing, to ask GitHub whether there is a newer
version, and Settings turns that off.

| Budget | Goals |
|---|---|
| ![A month in Budget, as bars](docs/pictures/budget.png) | ![Goals and loans on a line of months](docs/pictures/goals.png) |

## Install

For Linux on x64. Download a package from the
[latest release](https://github.com/timscave/kanz/releases/latest).

**Ubuntu 22.04, Debian 12, or later:** the `.deb`.

```sh
sudo apt install ./Kanz-*-amd64.deb
```

**Another distribution:** the AppImage.

```sh
chmod +x Kanz-*-x86_64.AppImage
./Kanz-*-x86_64.AppImage
```

`SHA256SUMS`, on the same page, is there to check a download with.

From then on the app updates itself. When there is a newer version, a round button beside Settings downloads
it, and a second click restarts into it. The budget stays. On a computer without a screen, `kanz update` does
the same.

## Your budget

It is in `~/.local/share/kanz`. Each day the app is used, it keeps a backup in `backups/`, and the last
30 stay. Settings opens that folder, and exports everything as JSON or CSV.

## On a computer that is always on

`kanz service install` has Kanz run in the background, with no window and nobody signed in.
[Setting up a main server](docs/guides/main-server.md) goes through it step by step.

## With an assistant

The `.deb` also installs the command `kanz`. An assistant that speaks MCP can use the budget when it
is given the command `kanz mcp`. It can do what the app can do, and its changes are in
History, where they can be undone. Settings also cuts it off, and `kanz.toml`, beside the budget, can
give it limits.

`kanz --help` lists what the command does by itself.

## Working on it

[`CONTRIBUTING.md`](CONTRIBUTING.md) and [`AGENTS.md`](AGENTS.md) say how, and
[`docs/architecture`](docs/architecture/README.md) how it is made.

[AGPL-3.0-only](LICENSE). Copyright (c) 2026 Mouhcine Toumi.
