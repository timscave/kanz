# Updates

The app updates itself: it asks GitHub for a newer release, a click downloads it, and a second click
restarts into it. A switch in Settings turns that off. On a computer where nobody opens the app
[a command](#the-command) does it. These two are the only parts of Kanz that go on the internet at run time. The design is MoreCode's, with one channel.

0.3.0 and older have no updater. Whoever has one of them installs the next version by hand once.

## What a person sees

- A round button beside Settings, when there is a newer version. Its arrow downloads, a ring fills
  while it does, then the same button restarts into the new version. What opens over it says what the
  update is doing, its version, date and size, and what is new.
- "Updates" in Settings: the version, how it is, the next step, and the switch.

The app looks 10 seconds after its window shows, every 4 hours, and when the computer wakes up. It
says nothing when that fails: a line goes to `updates.log`, and only a person who pressed "Look for
updates" is told why. Nothing is downloaded before they ask.

The page has these only at `kanz://`. In a browser there is no update to show.

## The pieces

| Piece | Where |
|---|---|
| The states, and what changes one | `desktop/src/updates/state.ts`, pure |
| Which release, and which kind of install | `desktop/src/updates/releases.ts`, pure |
| The updater: the timers, the check, the download | `desktop/src/updates/updater.ts` |
| Installing an AppImage, and the command beside it | `appimage.ts` and `command.ts` there |
| Installing the .deb | `deb.ts` |
| Starting the new version | `relaunch.ts` |
| The switch, in `updates.json` | `settings.ts` |
| What it needs of Electron | `app.ts`, which `main.ts` loads once the window shows |
| The addresses that the page asks at | `routes.ts` |
| The button, and what opens over it | `ui/src/updates/` |
| The section of Settings | `ui/src/screens/settings/Updates.tsx` |
| `latest-linux.yml` of a release | `desktop/scripts/manifest.mjs` |

Only `app.ts` imports Electron, so the tests drive the rest in Node, with the real electron-updater.

## The states

| State | What it is | Goes to |
|---|---|---|
| `unsupported` | This install cannot update itself. It says why | nothing |
| `disabled` | The switch is off, or `KANZ_UPDATES=off` | `idle` |
| `idle` | Nothing newer, or not looked yet | `checking` |
| `checking` | GitHub is asked | `idle`, `available`, and `ready` for a file that is here already |
| `available` | There is a newer version | `downloading` |
| `downloading` | | `ready`, `error` |
| `ready` | The file is here and is what the release says | `installing` |
| `installing` | | the new version, `ready` when the password was not given, `error` |
| `error` | The download or the install failed | `checking` or `ready`, with the button |

The switch goes to `disabled` from each of them but the first. It cancels a download, and deletes it.

## Choosing a release

The list of the releases of `timscave/kanz`, without drafts and pre-releases, and without those that
have no `latest-linux.yml`. The highest version is offered when it is above the one that runs, so it
never goes back to an older one.

electron-updater reads the manifest of that release and downloads its AppImage or .deb. The file counts only
when its sha512 is the manifest's. Both come from GitHub over HTTPS: whoever can change a release can
change both, as with a download by hand.

## Which kind of install

| The app | Kind |
|---|---|
| from the source tree | `unsupported` |
| an AppImage in a folder that the person can write to | replaces itself |
| an AppImage in another folder | `unsupported` |
| in `/opt/Kanz`, and dpkg has the version that runs | installs the .deb |
| the same without `pkexec` | `unsupported` |

- **AppImage.** The new file takes the place of `$APPIMAGE` in one step. A name with the version in it
  becomes the new one. No password is asked for. An AppImage that was started unpacked, on a computer without FUSE,
  comes back unpacked.
- **The command `kanz`.** An AppImage puts none on the PATH, so
  [the guide](../guides/main-server.md#before-you-begin) has people take it out to
  `~/.local/bin/kanz`. When the app starts and finds an older `kanz` of the person's there, it puts its own in its
  place. [The service](server.md#the-service) that runs from that file sees it, and takes it up by itself. A
  link, another program and a newer one stay as they are.
- **.deb.** `pkexec apt-get install`, so the system asks for the password. Before that the file is
  matched with its sha512 again. When it is not given nothing changes, and the button is still there.

## Starting the new version

"Restart to update" quits the app, and with it the server that it started. Then `relaunch.ts` starts the new
file with the same arguments. It does not use `app.relaunch`: what Electron starts that way can gain no
privileges, so an AppImage could not mount itself and the next .deb could not ask for a password.

The new version opens the budget, and brings its file to the new form if there is one. A copy of the file as
it was stays: see [the store](store.md).

## The command

`kanz update` is for a main server without a screen. It asks when somebody runs it and never by itself.
`crates/kanz/src/update.rs` is all of it.

1. It takes the same list and chooses as [above](#choosing-a-release), among the releases that have
   `kanz-X.Y.Z-x86_64` and `SHA256SUMS`. That file is the program of the packages, and a fifth of the
   AppImage.
2. It downloads that file into memory, so a download that ends early leaves nothing on the disk. The file
   counts only when its SHA-256 is the one in `SHA256SUMS`.
3. It writes it beside the program and runs it with `--version`. Only one that says the version of the
   release goes on. So a computer whose system is too old for it keeps the program that works.
4. It takes the place of the program in one step.
5. The new program has [the service](server.md#the-service) start again with it, and says whether it answers.
   Without a service, whatever is open goes on with the old one until it is started again.

| The program | What it does |
|---|---|
| a file of this person, such as `~/.local/bin/kanz` | the steps above |
| of the .deb | downloads the package to `~/.cache/kanz`, checks it, and says the command that installs it, since only root may |
| in an AppImage | nothing. The button of the app is the way |
| where others can write | nothing: they could have put another program there |

Every address on the way has to be HTTPS, also the one that GitHub sends it to. A proxy of the computer
(`HTTPS_PROXY`) is used.

## The addresses

| Address | Answer |
|---|---|
| `GET /shell/updates` | `version`, `state`, `settings` |
| `GET /shell/updates/events` | An event stream of the states, the present one first |
| `POST /shell/updates/check` | `{"ok": true, "state": …}`, or `{"ok": false, "message": …}` |
| `POST /shell/updates/download`, `/retry` | The state |
| `POST /shell/updates/restart` | `{"ok": true}`, or `ok: false` with why |
| `POST /shell/updates/settings` | Takes `{"enabled": false}`, answers `settings` |

The page still reaches no other address. The updater has a session of its own, which goes to HTTPS
addresses only. The one link that opens in the browser is the page of a release.

## Files

In Electron's profile, `~/.config/Kanz`: `updates.json` with the switch, and `updates.log`, which
starts again past 256 KB. A download waits in `~/.cache/kanz-desktop-updater/pending`.

## In development

| Variable | What |
|---|---|
| `KANZ_UPDATES=off` | No updater, whatever the switch says. The tests of the app set it |
| `KANZ_UPDATE_FEED` | A stand-in for GitHub, at `http://127.0.0.1:<port>` or `http://[::1]:<port>` only. The command takes the first |
| `KANZ_PACKAGE_VERSION` | The version of the packages that `npm run package` makes, in a folder of `out/` |

## Tests

- `desktop/test/updates-*.test.ts`: the states for any order of events, the choice for any list, and the
  updater with the real electron-updater against `fake-feed.ts`, a stand-in for GitHub on this
  computer.
- `crates/kanz/tests/newest.rs`: the command against `common/feed.rs`, a stand-in of its own. What is
  damaged, cut or does not run here changes nothing. `service.rs` has the one of a service.
- `ui/src/updates` and `ui/src/screens/settings/Updates.test.tsx`: the button and the section.
- `desktop/scripts/update-smoke.sh`: the packages update themselves in a container with no network, with a
  person's two clicks. The AppImage, the AppImage without FUSE, and the .deb with and without the
  password. `package.yml` runs it, so no release goes out whose updater does not work.
