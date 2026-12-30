# Setting up a main server

Kanz can run on a computer that is always on, with no window open and nobody signed in. That computer
is then your **main server**: it has the budget, and your other computers follow it.

You need two Linux computers:

- **The main server**: the one that is always on. It may have no screen.
- **The first computer**: the one that has your budget now.

In the end you change the budget on any of them, also while the main server is off. This guide also has what to do
[when a backup is restored](#afterwards) and [when the main server is lost](#when-the-main-server-is-lost).

Type what is in the grey boxes in a terminal, without the `$`. Under each one is what you should see.
The dates, numbers and paths are different for you.

## Before you begin

1. Both computers need **the same version of Kanz, 0.3.0 or later**. Type this on each:

   ```
   $ kanz --version
   kanz 0.3.0
   ```

   **It says `command not found`:** you have the AppImage, or Kanz is not installed. The AppImage does
   not install the command `kanz`. Either install the `.deb`, or take the command out of the AppImage,
   in the folder where that is:

   ```
   $ ./Kanz-0.3.0-x86_64.AppImage --appimage-extract resources/bin/kanz
   $ mkdir -p ~/.local/bin
   $ mv squashfs-root/resources/bin/kanz ~/.local/bin/kanz
   ```

   Sign out and in again, and try `kanz --version` once more. If it is still not found, type
   `~/.local/bin/kanz` wherever this guide says `kanz`.

2. Both computers need to be on **a private network that encrypts**, such as
   [Tailscale](https://tailscale.com). Kanz does not encrypt what passes. The Wi-Fi at home is not
   enough.

3. The main server should be a computer whose users you trust.

## 1. Bring the budget to the main server

Do steps 1 to 4 one after the other. What you change on the first computer after the backup is not on
the main server by itself: Kanz asks you about each of those changes in step 4.

**On the first computer:** close the Kanz window. Then make a backup:

```
$ kanz backups make
Files   kanz-2026-12-15.db, kanz-2026-12-14.db
Folder  /home/you/.local/share/kanz/backups
Kept    30
```

The first one under `Files` is the new one. Bring it to the main server, with a USB stick or like this.
`main` is the name of the main server on your network:

```
$ scp ~/.local/share/kanz/backups/kanz-2026-12-15.db main:
```

**Bring this one file and nothing else. Never copy the whole folder `kanz`.** It also has what belongs
to the first computer, and two computers would then take themselves for the same one.

**On the main server,** as the user who is going to have the budget. Sign in to it as that user, on its
screen or with `ssh`:

```
$ kanz backups restore kanz-2026-12-15.db
Put back kanz-2026-12-15.db
```

**It says that a server has the budget:** Kanz is open there. Close it, wait ten minutes if an
assistant used it, and try again. When the service is installed already, the message says how to stop
it. If there is a budget on the main server that you want to keep, stop here: restoring puts yours in
its place. The one that was there is kept in `~/.local/share/kanz/backups`, in a file whose name begins
with `replaced`.

## 2. Have it run by itself

**On the main server:**

```
$ kanz service install
Installed the service, and started it
Address  http://127.0.0.1:41873
Budget   /home/you/.local/share/kanz
File     /home/you/.config/systemd/user/kanz.service
Next     To have it run also when nobody is signed in: loginctl enable-linger
Program  /opt/Kanz/resources/bin/kanz
Running  yes
Service  kanz.service
Starts   when you sign in, and stops when you sign out
State    running
Version  0.3.0
```

Now let it run when nobody is signed in:

```
$ loginctl enable-linger
```

It says nothing when it worked. If it asks for a password or is refused, type
`sudo loginctl enable-linger $USER`. Then look:

```
$ kanz service status
```

`Running` is `yes`, and `Starts` is `with the computer, also when nobody signs in`.

| It says | What to do |
|---|---|
| `There is no budget in … yet.` | Do step 1 first, as the same user |
| `This computer has no systemd` | Have what starts programs on that computer run `kanz serve`, as your user. The rest of this guide is the same |
| `systemd does not answer for this user` | Sign in as that user with `ssh` or on the screen. `sudo` and `su` are not enough |
| `There is a service kanz.service already, and it is not for the budget in …` | A computer has one service. `Next` says for which folder it is, and how to take it away |
| `The service is installed, and it does not answer.` | `journalctl --user -u kanz.service` says why, in its last lines |
| `Running  no` | `Next` says what to type |

## 3. Give it an address on your network

**On the main server,** ask for its address. With Tailscale:

```
$ tailscale ip -4
100.64.0.10
```

Open the file `~/.local/share/kanz/kanz.toml` in an editor, such as `nano`. At its end is `[network]`.
Take the `#` and the space after it away from the three lines, and write your address:

```toml
[network]
host = "100.64.0.10"
port = 4765
allow_remote = true
```

Start the service again, and look:

```
$ systemctl --user restart kanz
$ kanz service status
…
Network
  Open  yes
  Url   http://100.64.0.10:4765
```

**`Open` is `no`:** `Why` has the reason. `Cannot assign requested address` means that the computer does
not have this address now: is Tailscale on, and is the address right? Kanz tries again every 2 seconds,
so you only have to look again. `Address already in use` means that another program has the port. Write
another `port`, such as 4766, and start the service again. Do not go on while it says `no`.

**`Running` is `no`:** when `State` begins with `starting`, look again in a moment. Otherwise there is a
mistake in the file. `journalctl --user -u kanz.service` names it. Once
it is right, the service starts by itself within 5 seconds.

## 4. Let the first computer in

**On the main server:**

```
$ kanz devices add laptop --to laptop.kanz
Added the device laptop
Address       http://100.64.0.10:4765
Address open  yes
Device        1000001
File          /home/you/laptop.kanz
Next          The file opens the whole budget. Bring it to that machine, and delete it once the machine is connected.
```

`laptop` is a name you choose. **Whoever has this file has your whole budget.** Do not send it by email.

**On the first computer,** bring the file over:

```
$ scp main:laptop.kanz .
```

### Connecting it

**On the first computer:**

```
$ kanz connect laptop.kanz
Connected to the main server at http://100.64.0.10:4765. This computer has a copy of its budget.
Up to date
Main server  http://100.64.0.10:4765
Last synced  today at 09:12
```

In the app of a computer that has no budget yet it is "My budget is on another computer", on the first screen.
Otherwise it is Settings, "Where the budget lives", Connect to a main server.

Kanz is now the same budget on both computers. What you change on the main server is on the first
computer within a second. Delete the file on both computers:

```
$ rm laptop.kanz
```

`kanz sync status` says how it is at any time. It says `Offline` while the main server is not there. The
copy comes back by itself, so there is nothing to do.

**The copy follows while Kanz runs on that computer.** That is while its window is open, or all day with
`kanz service install`.

**It says that changes that only this computer had are under Conflicts:** they were made on the first computer after
the backup. The main server does not have them, and they are in no budget now. Nothing is lost:

```
$ kanz connect laptop.kanz
Connected to the main server at http://100.64.0.10:4765. This computer has a copy of its budget. 2 changes that only this computer had are under Conflicts.
Kept  /home/you/.local/share/kanz/backups/replaced-2026-12-15-1797325920.db
Up to date
Main server  http://100.64.0.10:4765
Last synced  today at 09:12
Conflicts    2
```

Choose about each in [the list](#when-both-changed-the-same-thing): `mine` makes the change in the budget that both
have, and `theirs` leaves it out. `Kept` is the budget as it was on this computer. A change that needs another one of
them, such as an amount for a category that is new, is listed under that one and is not counted by itself.

**It says that this computer has another budget:** that one is not the budget of the main server. The message says what
is in it. To have the one of the main server in its place, type the same with `--replace`. The other one is kept in
`backups/`.

**To stop following,** type `kanz disconnect`. That computer then has a budget of its own again.

### Changing the budget on the first computer

Change it as before, in the app, with an assistant or with a command. Each change goes to the main server
and is saved there, and you see it once both computers have it.

### Changing it while the main server is away

Go on as usual. What you change is in the budget on this computer at once, and it is kept there until the main
server is back. Then it is sent by itself, in the order you made it. You can close Kanz meanwhile, and turn the
computer off.

```
$ kanz assign --category Groceries --add 25
Queued until the main server answers: Assigned 25.00 to Groceries
  Ready to assign  1 250.00 → 1 225.00
  Groceries          340.00 →   365.00
To take it back: kanz undo --change 5000000000001
$ kanz sync status
Offline, 1 change queued
Main server        http://100.64.0.10:4765
Last synced        today at 09:12
Changes that wait  1
```

- **Do not make a queued change again.** It is safe, and the main server gets it once.
- The long numbers are only for as long as a change waits. The main server gives it another one, and the long
  one goes on meaning the same change on this computer.
- Interest of a loan is shown and not final until the main server has added it, so it cannot be changed before.
- **Only `kanz` on that computer, with no window and no service:** a command that changes something also sends
  what waited before it. So do `kanz sync status` and `kanz sync now`. A command that only looks at the budget,
  such as `kanz log`, sends nothing.
- When the disk of this computer is full, what you changed meanwhile may be missing in the figures until there is
  room again. Nothing is lost: it still waits, and the main server gets it.

**When the budget file on this computer is damaged meanwhile,** Kanz tells you, in the app, with `kanz status` and
with `kanz sync status`:

```
$ kanz sync status
Offline, 2 changes queued, and the budget file here is damaged
The budget file on this computer is damaged. The 2 changes that wait are safe, and a new file comes by itself once this computer syncs again. A whole one is kept in /home/you/.local/share/kanz/offline-2026-12-15-1797325920.db.
```

You need not do anything. While Kanz runs it goes on with the whole budget that it shows, called `offline.db` then.
After a start there is no budget on this computer until the main server is back, and no change can be made here. Then
the new file comes, and what waited is sent.

The file that is kept is for the day on which the main server never comes back. It is no backup, and Kanz cannot open it
by itself yet: that comes with [#214](https://github.com/timscave/kanz/issues/214). Do not put it in the place of
`kanz.db`. Nothing deletes it. Once `kanz sync status` says "Up to date" you can.

### When both changed the same thing

New transactions, and money that you add to a category, never get in each other's way: both computers have all
of it in the end. When the same transaction, goal or name was changed on both, Kanz asks you. The change of this
computer is set aside, with the later ones that need it. The budget is what the main server has, and all other
changes are sent.

In the app, Home has them as the first things to do, and the sidebar says how many there are and opens the
whole list. Each shows what you did, what was done on the other computer, and what the budget has after each
choice. **Keep mine** and **Keep theirs** are under the two sides. The notice after it has **Undo**, or **Keep
mine after all** when you kept theirs, and Ctrl Z does the same.

In a terminal, `kanz sync status` counts them under Conflicts, and this shows both sides:

```
$ kanz conflicts list
12  Changed twice
The same thing was changed twice.
Keep mine to make your change on top of the budget as it is, or keep theirs to go on without it.
  Mine    today at 09:11  Changed −48.00 for Pharmacie du centre in Pharmacy, it was −95.00
          Leaves 102.00 in Pharmacy.
  Theirs  today at 09:10  Changed −45.00 for Pharmacie du centre in Pharmacy, it was −95.00
          Leaves 105.00 in Pharmacy.
To keep mine: kanz conflicts settle 12 --keep mine --based-on 670
To keep theirs: kanz conflicts settle 12 --keep theirs
```

- **Mine** is the change that was set aside. It is in no budget until you keep it. **Theirs** is what the
  budget has now.
- You can choose while the main server is away. What you keep is sent like any other change.
- **You can change your mind.** What you left out is kept with the same number: `kanz conflicts settle 12 --keep
  mine`. What you kept is a change in History, with Undo.
- The number after `--based-on` stands for the budget that you looked at. When somebody changed the same thing
  again since, nothing is done, and you look once more.
- Sometimes mine cannot be kept, and the app and the list say why. When a transaction was deleted on the main
  server, for example, restore it first. Then the choice is there again.
- An assistant that is connected to Kanz can list and settle them too. Tell it which one to keep.
- **`The budget does not have this change.`** Only this computer has it: it was made here before this computer
  followed the main server, or a backup took it away there. It says the same when the main server was lost before
  it had the change. Mine makes it again, and theirs goes on without it.
- **`It cannot be kept.`** What the change was about cannot be found any more. The list says what it was, so make it
  again yourself if you still want it. Then keep theirs to take it off the list.

## Afterwards

**Updates.** On a computer with a window, click the round button beside Settings. On the main server, type:

```
$ kanz update
Downloading Kanz 0.5.0
Updated Kanz from 0.4.2 to 0.5.0
Program  /home/you/.local/bin/kanz
Service  runs 0.5.0
```

The budget stays as it is. From another computer it is one line, with the name of the main server:
`ssh main .local/bin/kanz update`. `kanz update --check` only says whether there is a newer version.

With the .deb, `kanz update` downloads the new package and says what to type to install it. The service takes
that up by itself within a few minutes, once nobody uses Kanz there. To have it at once, type `kanz status`.

It does not matter which computer you update first. If the two versions cannot talk to each other, each goes
on alone and sends its changes after the other one was updated too.

0.4.1 and older have no `kanz update`. Install the next version over them by hand once.

**On a computer with a window,** the app uses the service. Closing the window leaves it running.

**Restoring a backup on the main server.** Close the app, stop the service, restore, and start it:

```
$ systemctl --user stop kanz
$ kanz backups restore 2026-12-14
Put back /home/you/.local/share/kanz/backups/kanz-2026-12-14.db
Replaced  /home/you/.local/share/kanz/backups/replaced-2026-12-15-1797325920.db
$ systemctl --user start kanz
```

What was changed after that backup is not in the budget any more. `Replaced` is where the budget with those
changes is kept.

Then type this **on each of your other computers**:

```
$ kanz sync status
```

**It says `Up to date`:** that computer had nothing newer than the backup. It goes on by itself, and what waited
there is sent.

**It says `The main server has changed`:** that computer has changes that the backup does not have, and it follows
no more. What you change there meanwhile waits. Have it follow again like this:

1. **On the main server,** make a new file, and bring it over as in step 4:

   ```
   $ kanz devices add laptop --to laptop.kanz
   ```

2. **On the other computer,** connect with it. In the app it is Settings, "Where the budget lives", Connect again.

   ```
   $ kanz connect laptop.kanz
   Connected to the main server at http://100.64.0.10:4765. This computer has a copy of its budget. 3 changes that only this computer had are under Conflicts.
   Kept  /home/you/.local/share/kanz/backups/replaced-2026-12-15-1797325980.db
   Up to date
   Main server  http://100.64.0.10:4765
   Last synced  today at 09:13
   Conflicts    3
   ```

3. Delete the file on both computers, and look at [the list](#when-both-changed-the-same-thing).

**What the backup took away comes back only when you say so.** Each change after the backup is in that list, also one
that was made on the main server or on a third computer. Keep mine for those that you want to have again. If you
restored the backup because of one of them, keep theirs for that one. When two of your computers have the same change
in their lists, choose on one of them: once it is kept, it leaves the list of the other.

**What still waited is sent by itself,** as long as it has nothing to do with what the backup took away. The rest is
in the list with the change that it needs, and goes with that one.

A copy of `kanz.db` alone that you make by hand while Kanz runs is no backup: `kanz backups make` makes one.

**Do not copy a file over `kanz.db` while Kanz runs.** It is not safe: the file can be damaged, and changes can be
missing. Use `kanz backups restore`, or stop Kanz first. Kanz notices it in most cases. Then it keeps what it had in
`backups/`, and says what happened and what to do.

## When the main server is lost

It is broken, stolen or gone for good. One of your other computers takes its place, with the budget as it has
it. When the main server is only off for some days, do nothing: go on as usual, and everything is sent once it
is back.

**On the computer that is going to be the main server,** close the app. If the service runs there, stop it:

```
$ systemctl --user stop kanz
```

Then ask what would happen. This changes nothing yet:

```
$ kanz promote
This copy was last synced today at 09:12. The main server at http://100.64.0.10:4765 does not answer. What was changed there since is not here. 1 change is queued, and is made here.
To make this computer the main server, run `kanz promote --yes`. The old one stops once this one reaches it.
```

If you have more than one copy, look at each, and take the one that was synced last. When it says that changes
are not in the budget here `as after a power cut`, another copy may have them. When you agree:

```
$ kanz promote --yes
This computer is the main server now. 1 change that was queued is in the budget.
The budget from right before is in /home/you/.local/share/kanz/backups/kanz-2026-12-15.db
1. Give this computer an address on your private network, …
2. For each other computer, make a file here with `kanz devices add <name> --to <file>`, …
3. The old main server at http://100.64.0.10:4765 does not know it yet. …
```

- **The address:** do [step 2](#2-have-it-run-by-itself) and [step 3](#3-give-it-an-address-on-your-network)
  of this guide on this computer.
- **Your other computers:** do [step 4](#4-let-the-first-computer-in) for each. Their old files do not work any
  more. What waits on them is sent to the new main server. What one had more of the budget than the new main
  server comes into its [list of conflicts](#when-both-changed-the-same-thing).

**Promote only one of them.** Two computers that are both the main server go apart: what you change on one is not
on the other. Kanz does not always notice that there are two.

| It says | What to do |
|---|---|
| `The main server at … answers` | It is not lost. `kanz sync now` gets what is missing. To have this computer in its place all the same, add `--even-if-it-answers` beside `--yes`. The other one stops then |
| `… answers, and does not take this computer any more` | It cannot be told, so it does not stop by itself. Turn it off, or connect it to this one afterwards |
| `A server has, process …, the budget` | Close the app or stop the service, as above |
| `The budget is not on this computer, so it cannot be the main server.` | Take another copy. If there is none, restore a backup as in [step 1](#1-bring-the-budget-to-the-main-server) |

**The old main server comes back.** Perhaps it was repaired. The new one tells it as soon as it reaches it, and looks
for it every five minutes. The old one then shows its budget and changes nothing any more:

```
$ kanz sync status
This computer is not the main server any more
You can look at the budget here, and change nothing. Make a file with `kanz devices add` on the new main server, and connect with it. This computer becomes a copy then, and what only it has comes up under Conflicts.
```

Connect it to the new main server like the others, with [step 4](#4-let-the-first-computer-in):

1. **On the new main server:** `kanz devices add old-server --to old-server.kanz`, and bring the file over.
2. **On the old one:** `kanz connect old-server.kanz`. It is a copy from then on. Its budget from before is kept in
   `backups/`.
3. What was changed on it and never reached another computer is in its list. Look with `kanz conflicts list`, and keep
   mine or theirs for each. What another computer had sent to it before it was lost is in the budget once, and nobody
   asks about that.

To have it as the main server once more, connect it first, let it get everything, and then run `kanz promote` on it.

**It says that another computer is a main server of this budget too.** Look at both, and choose the one that
stays. To keep the one that says so, close Kanz there and run `kanz promote --yes` once more: the other one stops
then. To keep the other one, make a file there with `kanz devices add`, and connect this one with it. The one
that you connect becomes a copy. What only that one had comes into its list of conflicts, and its budget from before
is kept in its `backups/`.

**It says that the old main server cannot be told.** That computer answers, and does not take this one any more,
such as after `kanz devices revoke` there. It may go on as a main server. Make a file on the new main server and
connect it like the others, or turn it off.

**To take the service away:**

```
$ kanz service remove
Removed the service
Next  The budget and kanz.toml are still in /home/you/.local/share/kanz.
```

The budget stays, and Kanz then runs while its window is open, as before. Do this before you uninstall
Kanz.
