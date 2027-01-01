# The desktop shell

`desktop/`: an Electron window onto the server (D1, D2, D4). It starts `kanz serve`, shows the page
and knows nothing about budgets.

## Starting

The main process looks for the server and opens the window at the same time. The page's files come
from the shell, so the page draws before the server is ready, and its first requests wait for it.

1. `server.json` in the data directory names a server. If its process is there and `GET /health`
   answers `app: kanz` with the same `pid`, that server is used. In a copy of the directory the file
   counts for nothing: see [the server](server.md#finding-it). An older one is stopped first, and at
   a newer one the app says to update: see [the server](server.md#a-server-of-another-version).
2. Otherwise, with `service.json` in the data directory, the shell runs `kanz service bring` and waits up
   to 10 seconds for [the service](server.md#the-service). It is never the app's own. An older one is
   started again in the same way.
3. Otherwise the shell runs `kanz serve --data-dir <directory>` and looks for its `server.json` every
   15 ms.
4. Exit code 3 means that another server holds the directory: back to 1.

After 30 seconds it gives up and says so.

A server the shell started is stopped when the app quits: SIGTERM, then SIGKILL after 5 seconds. One
that was already running is left alone. When it was older and had to give way, the new one is the
app's own: whoever needs a server after that starts one. When the app itself was killed, its server stays. The hash of
that server's token is in `server-record`, so the next launch knows it as its own and stops it on
quitting.

## Losing the server

The shell notices at once when a server it started ends, and within 2 seconds when it did not start
it. It tries again after 250 ms and after 1 s. If the server is lost once more, a page over the window
says what happened, with the server's last words and a Try again button. The app's page stays under
it with what was typed. A server that ran for a minute gets both attempts again.

Requests made in the meantime wait. One that was under way fails with the code `server_unreachable`.

## `kanz://app`

| Address | Answer |
|---|---|
| `/v1/…` | The server's answer. The token is added in the main process. |
| `POST /shell/choose-file` | `{"file": "/media/usb/laptop.kanz"}`, or `null` when nothing was chosen. The window opens the dialog for a file. It reads nothing, and the server never hears of it |
| `/shell/updates`, and what is under it | [The updates of the app](updates.md#the-addresses) |
| a file of the page | The file, with the content policy |
| any other path without an extension | `index.html`: it is one of the page's routes |

- **The token.** The page's own `Authorization` header is dropped. Should an answer hold the token, in
  a header or in the body, it is overwritten with stars.
- **Streams** pass through as they arrive. When the page goes away, its event stream is closed on the
  server.
- **The content policy** is the app's own origin and `wasm-unsafe-eval`. There are no inline scripts or
  styles and no `data:` addresses.
- **Everything else is refused**: requests to other addresses, new windows, leaving `kanz://app`, and
  every permission but writing to the clipboard. A link to the page of a release opens in the browser.

The page has no Node, no preload and no Electron. To save an export it makes a link with `download`
to an address under `/v1` or to a blob, and Electron asks where to keep the file. It asks two things of
the window: the updates of the app, and the path of a file. `connect_main` needs that one, and a browser never tells a page a
path. It can be typed too, so nothing depends on the window.

## The window

One instance: a second launch brings the first window forward. Size, place and whether it was
maximised are in `window.json`. A place that no screen shows any more is forgotten. The menu is not
drawn and has no Edit menu, so Ctrl Z and Ctrl Shift Z reach the page.

It opens with 640x480 at least. It has no minimum that the window manager knows of. A manager that tiles
goes below it, and on Wayland Chromium then lays the page out at the minimum and leaves the rest outside of
the window. So the page always has the width that the window has.

`window.json`, `server-record`, `serve.log` and the files of [the updater](updates.md#files) are in Electron's
profile, `~/.config/Kanz`.

## The packages

`npm run package` makes an AppImage and a .deb for x64. Both hold the binary in `resources/bin/kanz`
and the page in `resources/ui`. The .deb also puts `kanz` on the PATH. The AppImage does not:
[the guide](../guides/main-server.md#before-you-begin) says how to take it out.

The binary needs the glibc of the machine that built it, so `package.yml` builds on the oldest
Ubuntu that GitHub has.

## In development

| Variable | What |
|---|---|
| `KANZ_BINARY` | The server. Without it: `target/release/kanz`, then `target/debug/kanz`. |
| `KANZ_UI` | The built page. Without it: `ui/dist`. |
| `KANZ_DATA_DIR` | The data directory, as for the server |

A package reads only the last one, and those of [the updates](updates.md#in-development).

## Tests

- `desktop/test`: the life of the connection as a state machine, finding and stopping real processes,
  the protocol, the token across any split of a stream, the window's place.
- `npm run smoke`: the app from the source tree, or a package. With `--fake` it also covers the
  restart, a server of another version, the Try again page, the second launch, streams, downloads and the dialog for a file, against `desktop/fake`.
- `npm run e2e`: the app with the real server, used as a person does. Its parts can be asked for by
  name, as in `node desktop/scripts/e2e.mjs month`.
  - `conflicts.mjs` has a copy and its main server change the same things while they are apart. A person
    settles one conflict each way with the keys, an assistant the last one, and the budget is each time as
    `leaves` said.
  - `keyboard.mjs` goes over every screen with the keys alone: Tab and the arrows reach all that can
    be used, what has the focus shows it and has a name, and no text is under the contrast of WCAG AA.
    Amounts that are zero and what cannot be used are left out. A new screen is added to its table.
    A modal and a popover are walked alone, and a drawer with the page it is in. A popover closes when Tab
    leaves it, which ends its walk.
    A line of a long list is known by its place, since the list may draw it again as another element.
    The walk is tried itself on Spending and History: with the scrolls heard late, as when frames are
    slow, and with an arrow that skips a line, which it has to find.
  - `widths.mjs` has the same screens, and the forms that the keys do not open there, in a window of 1280,
    1100, 960, 800 and 640 px and back up. `fit.mjs` says what does not fit: something that scrolls
    sideways, an amount that is cut off or covered, a day of History that is out of its column, and a
    button that cannot be brought into view. What a drawer or a popover lies over is not taken for covered. Then
    the walk with the keys at 640 px, where the accounts are in the sidebar that opens.
    `conflicts.mjs` does the first for its own screens. History is looked at once more on a day in
    January, when the days of its changes have their year.
  - `address.mjs` holds an arrow in the lists that have a drawer that follows, 300 lines of History among them.
    The address is then the one of the last line, and right after Back, Esc and loading the page again.
    Playwright turns off the limit that Chromium has on changes of the address, and `limits.cjs` turns it on
    again. A busy computer is too slow to get to that limit, so the walk also counts the changes.
  - `month.mjs` is a month of budgeting from an empty budget, over three days, with nothing but what
    is on the screen. `assistant.mjs` asks for the same through `kanz mcp`, and both end with the same
    figures.
  - `times.mjs` holds the budgets of `docs/plan.md` that a person feels: the start, a write and a key,
    on five years of transactions.
- `package-smoke.sh` does the month on the .deb and on the AppImage, in a container with no network,
  and measures the .deb.
- `update-smoke.sh` has both update themselves: see [updates](updates.md#tests).
