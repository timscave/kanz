# Changelog

Every release, newest first. The notes are for the person who uses the app.

## 0.5.0

Kanz looks new, and things open in another place than before. Your budget, and what you can do with it, are
the same.

- **Where things open.** Nothing opens along the bottom of the window any more.
  - What you look at opens on the right, beside its list: a category in Budget, a transaction, a goal, a change
    in History, a conflict. Up and Down go through the list, and what is open follows. In a narrow window it
    lies over the page.
  - What you make or fill in opens in the middle: a new transaction, Reconcile, a new goal, the terms of a loan,
    Add account and the forms of Settings. A click beside it does nothing, so what you typed stays. Cancel or
    Esc closes it.
  - Assign, Move money and Cover open right at the row in Budget.
- **The look.** The sidebar is grey and the main button is dark. Blue is for the money that is ready to assign
  and for the field you type in. What is overspent has a red ground, and what needs more money a brown one. A row
  that opens changes its colour under the pointer.
- **Fewer words.** A sentence is there when something is wrong, is blocked or cannot be taken back. The hints that
  were always there are gone, and what they said still works: an amount takes a sum, such as 120+35.50, and a
  title you used before brings its category.
- **Undo asks more often.** When later changes still stand on what a change made, Kanz names them and asks what
  to do with them. It asks also when they cancel each other out, such as an amount that was changed and changed
  back. Before, such an undo went through without a question and could leave a wrong balance.
- **Undo and Redo say what is in the way.** When one of them is refused, it names the change to undo or redo
  first. In a few rare cases it still names nothing.
- **"Undo those too" works where it gave up before,** such as when something was deleted since. And when a
  balancing change had been made for one of the changes before, it could take back that one without need. It no
  longer does.
- **A change to a balancing transaction that is gone cannot be undone,** and Undo says so. Before, it could leave
  a wrong balance.
- **Interest of several months** that is added at once is in History month by month, on every loan. The amounts
  are the same.
- **Small things.** On Goals in a narrow window, what a loan still needs stays inside the calendar. In History, a
  day of an earlier year no longer runs into the words beside it.

The app updates with its button. On a main server without a screen it is `kanz update`.

## 0.4.2

- **A main server without a screen updates with one command.** `kanz update` gets the newest version, checks it,
  and puts it in the place of the old one. If Kanz runs in the background, it goes on with the new version, and
  the command says so. From another computer it is `ssh main .local/bin/kanz update`, with the name of your main
  server for `main`. Your budget stays as it is. `kanz update --check` only says whether there is a newer version.
  With the .deb it downloads the package and shows the command that installs it, since that asks for your password.

**On a main server without a screen, install this version by hand one last time**: 0.4.1 does not have the command
yet. The app updates with its button, as before.

## 0.4.1

- **A new computer joins your budget from the first screen.** When Kanz opens with no budget, there is now "My
  budget is on another computer". Choose the file that `kanz devices add` wrote on your main server, and the
  whole budget arrives. Until now you had to start an empty budget first, or connect in a terminal. A file that
  is not the right one is refused, and nothing changes.

## 0.4.0

- **Kanz updates itself.** When there is a newer version, a round button appears beside Settings. Click it to
  download, and once more to restart into the new version. Your budget stays as it is. Settings has
  "Updates" with the same button, and a switch that turns it off. The AppImage needs no password, and the .deb
  asks for yours.
- **What it asks on the internet.** Every four hours the app asks GitHub whether there is a newer version, and
  sends nothing about you or your budget. Everything else works without the internet, as before.
- **The command `kanz` comes along.** If you took it out of the AppImage to `~/.local/bin/kanz`, the app
  brings it to its own version. If Kanz runs in the background from there, it goes on with the new one by itself.
- **"Check now" in Settings is "Check the books".** It never looked for updates. Now it says so, and tells you
  each time what it found.

**This version has to be installed by hand, one last time**: 0.3.0 cannot update itself yet.

## 0.3.0

- **Kanz fits in a narrow window.** From 640 pixels nothing is cut off, as beside another window on a screen
  that is split. The sidebar is a strip of icons then, and one of them opens the accounts.
- **Your other computers**: Kanz can open an address on a private network such as Tailscale, where a
  machine that you let in reads and changes this budget. `kanz devices add laptop --to laptop.kanz` writes the
  file that lets one in, and `kanz devices revoke` cuts it off at once. It is closed until you open
  it: `docs/architecture/server.md` says how. Kanz does not encrypt what passes, so the network has to.
  `kanz status` says whether the address is open.
- **Kanz runs in the background.** `kanz service install` has it start by itself, with no window and
  nobody signed in, on Linux with systemd. The app uses it too, and closing the window leaves it
  running. An update is taken up by itself. `kanz service status` says how it is, and `kanz service
  remove` takes it away and leaves the budget. `docs/guides/main-server.md` goes through it step by
  step.
- **Another file in the place of `kanz.db`.** When somebody copied a backup over the budget by hand while
  Kanz was running, Kanz did not answer any more, and changes could be lost. Now it notices that in most
  cases, says what happened and what to do, and keeps the budget that was open in `backups/` when it still
  can. It is still not safe: use `kanz backups restore`, or stop Kanz first. On a computer that follows a main
  server, do not put an older file there at all, also when Kanz is stopped: a change that you made there before
  could be replaced by your next one without a question. Both stay in History.
- **A copy of your budget on another computer.** `kanz connect laptop.kanz`, with the file that `kanz
  devices add` wrote, gives a computer the whole budget with its History, and it gets each change within a
  second. You change the budget on either of them. When its budget file is damaged or removed it gets the
  budget again. `kanz sync status` says how it is, `kanz sync now` tries at once, and `kanz disconnect` ends
  it. What only that computer has of the same budget comes into the list of conflicts, for you to choose. Another
  budget is never replaced without `--replace`. The one that was there is kept in `backups/`. An assistant can do
  all of this too.
- **Go on without the main server.** While it is off, or you are on the way, change the budget on the other
  computer as always: in the app, with an assistant or with `kanz`. What you change is in the figures at once,
  and Undo works. It is sent by itself, in your order, once the main server is back, also when you closed
  Kanz or turned the computer off meanwhile. Interest that a loan gets in that time is final once the main
  server has added it. When the budget file on this computer is damaged in that time, Kanz tells you, goes on
  with what it shows, and keeps that whole budget. The app, `kanz status` and an assistant say where it is.
- **When the main server is lost,** another computer takes its place. `kanz promote` there says first when it
  was last synced and what is missing, and with `--yes` makes it the main server, with what you changed
  meanwhile. It says what to do on your other computers. If the old main server comes back, it stops by itself.
  Connect it like any other computer: what only it had comes into its list of conflicts, and nothing is lost or
  made twice. `docs/guides/main-server.md` goes through it.
- **After a backup is restored on the main server,** your other computers still have what was changed since.
  Connect them again, and each of those changes is in the list of conflicts. What you changed there while the main
  server was away is sent as ever.
- **When both computers changed the same thing, you choose.** New transactions and money for a category never
  get in each other's way. When the main server has another change to the same thing by the time yours is sent,
  yours is set aside with what needs it, and nothing is overwritten. `kanz conflicts list` shows what you did,
  what was done there and what each choice leaves, and `kanz conflicts settle` keeps one of the two. An
  assistant can do it too. What you left out can still be kept later.
- **The same in the app.** On a copy, a line above Settings says whether it is up to date, and what to do
  when something is asked. Settings has "Where the budget lives": there you connect with the file, sync
  now and disconnect. In History, "Queued" is beside each change that the main server does not have yet.
  When both computers changed the same thing, "2 conflicts" is above Settings, and Home has them as the first
  things to do. Each shows both sides, what each one leaves, and a button that keeps it.
- **Your computers need not be updated at the same time.** Two versions of Kanz that do not understand
  each other send nothing, and `kanz sync status` says on which computer to update it. What waits is
  sent by itself once both are updated.
- **Revoking an app stops what it had asked already.** A change that was still waiting when you revoked
  a script or the assistant could be made after it. Now nothing of it is written any more. And an app
  that was following your changes as they happen went on getting them. It gets no more of them now.
- **A change that is too large is refused.** One of more than 2 MB, such as a very long text that was pasted,
  was sent again and again, and nothing after it was saved. Now the app says so and goes on.
- **A power cut leaves your settings whole.** `kanz.toml` could be empty after the computer went off in the
  seconds after Kanz had made it. It is brought to the disk now before it counts.
- **The limits in `kanz.toml` are for scripts.** The assistant on your computer has none any more,
  since each of its changes can be undone. If you had set limits for it, write them under
  `[assistant]`.

**If you have a `kanz.toml` already**, Kanz does not change it, and its comment is out of date. It says
"What a connected app or an assistant may do in one go", and `[limits]` under it holds for scripts
only. You can correct the comment. To limit the assistant, add this:

```toml
[assistant]
amount = 5000
lines = 50
changes_an_hour = 120
```

## 0.2.0

Entering a transaction is simpler: one title, and nothing to mark as cleared.

- A transaction counts from the moment you enter it. The cleared marks are gone, and an account has
  one balance.
- Reconcile compares that balance with the real one, and no longer locks anything. An account that
  did not change since is not asked about again.
- A payment split over several categories opens in the list, with a line for each category.
- A transaction has one title, in your own words, in place of a payee and a memo. Titles you used
  before are suggested as you type, with their usual category. The ones you have keep both: "Market"
  with the memo "Fruit" is now "Market: Fruit".
- For an assistant or a script: a transaction has `title` where it had `payee` and `memo`, and there
  is no `cleared` any more.

**Before you update**: the first time 0.2.0 opens your budget it changes the file to its new form, and
0.1.0 cannot open it after that. A copy of the file as it was stays beside it, with a name that ends
in `.version-1`.

## 0.1.0

The first release: a budget on your own computer, for Linux on x64. There is no account to make, and
it works without the internet.

- **Budget**: give every amount a job, month by month, as bars or as figures. Money left in a category
  goes on to the next month. Targets are funded, and overspending is covered, in one step.
- **Home**: what needs doing today, settled there one after the other.
- **Spending**: every transaction, with search and filters. Income, transfers, and one payment split
  over several categories.
- **Accounts**: cash, current, savings and loans, in the budget or only followed, and reconciled with
  the bank.
- **Goals and loans**: what a goal needs each month, when a loan is paid off, and what paying more
  would change. Also money you lent.
- **Reports**: where the money went, and income against spending.
- **History**: every change, with Undo and Redo.
- **From the keyboard**: every screen, and Ctrl K for everything else.
- **With an assistant**: `kanz mcp` gives one the same budget, with limits and with Undo.
- **Your data**: a copy each day, and an export as JSON or CSV.

Not there yet: credit cards, another computer or a phone, transactions that repeat, importing a CSV
from a bank, and updates from inside the app.
