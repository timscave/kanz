#!/usr/bin/env bash
# Tries syncing on two real computers: a main server on one, a copy on the other, the real network
# between them, and a relay in front of the main server that cuts, waits and loses answers.
#
#   scripts/two-machines.sh <main> <copy> [case ...]
#   scripts/two-machines.sh <main> <copy> stop
#
# <main> and <copy> are names for ssh, which has to get in without a password. `here` is this computer. When
# both are `here` each has a folder of its own: that is for trying a case, and no test of a network.
# A case is the beginning of a name in scripts/two-machines/cases, such as `t03`. Without one all of
# them run, each twice in a row. `stop` ends what an earlier run left, when that was killed.
#
# Both need the same system, bash, jq, curl and sqlite3. The binaries are built here before:
#
#   cargo build --release -p kanz -p kanz-relay
#
#   FOLDER    the folder on both, below the home folder: .cache/kanz-tmp/two-machines
#   BINARIES  where kanz and kanz-relay are: target/release
#   TIMES     how often each case runs: 2
#   ADDRESS   the address of the main server on the private network: what `tailscale ip -4` says there
#   PORT      a port for the main server there, and the one after it for the relay: 24650. One below
#             32768, since the system gives those above to connections that go out
#   MINUTES   how long the case with random trouble takes: 2
#   SEED      what that trouble begins with, to have the same again: another one each time
#   OLDER     where the kanz of an older version is, for the cases with two versions
#   SLOW_DISK how many milliseconds more each wait for the disk takes on the copy, for t12: 0
#   KILLS     how many times a case that kills at many moments does so: 24
#
# What it leaves alone: the usual data folder, a Kanz that is installed or runs, its service, the
# network, the firewall, the clock, and every process it did not start itself. It works in FOLDER with
# the sample budget. What a run that failed left on the disks stays there, in FOLDER/runs. What happens is
# written to FOLDER/progress on this computer too.
#
# How a case is written is in docs/architecture/sync.md, under "On two computers".
# shellcheck disable=SC2016,SC2154,SC2317,SC2329
set -euo pipefail

cd "$(dirname "$0")/.."
here="$PWD/scripts/two-machines"

usage() {
  sed -n '2,/^set -/{/^set -/d;s/^# \{0,1\}//;p}' "$0"
  exit 2
}
[ $# -ge 2 ] || usage
main_is="$1" copy_is="$2"
shift 2

folder="${FOLDER:-.cache/kanz-tmp/two-machines}"
binaries="${BINARIES:-target/release}"
times="${TIMES:-2}"
port="${PORT:-24650}"
kills="${KILLS:-24}"
minutes="${MINUTES:-2}"
seed="${SEED:-$RANDOM}"
# The runs of this call. Two calls at once, with another PORT each, leave each other alone.
began_at="$(date +%Y%m%d-%H%M%S)-$$"
ends="$began_at"
new="new-$began_at"
run=none

case "/$folder/" in
  *//?* | */../* | */./* | *[!A-Za-z0-9._/-]*) echo "FOLDER is a path below the home folder, like .cache/kanz-tmp/two-machines." >&2; exit 2 ;;
esac

# The folder of a machine. When both are the same computer each has one of its own, to try a case.
folder_of() { if [ "$main_is" = "$copy_is" ]; then echo "$folder/as-$1"; else echo "$folder"; fi; }

work="$(mktemp -d)"
trap 'rm -r "$work"' EXIT

# --- the two machines ----------------------------------------------------------------------------

name_of() { case "$1" in main) echo "$main_is" ;; copy) echo "$copy_is" ;; esac; }

# One connection for all commands on a machine. It ends when nothing is heard for a while.
open_the_way() {
  ssh -o BatchMode=yes -o ConnectTimeout=10 -o ServerAliveInterval=5 -o ServerAliveCountMax=4 \
    -o ControlPath="$work/$1.ssh" -M -N -f "$(name_of "$1")" 2>/dev/null
}

# How many seconds went by while a machine could not be reached. No patience of a case counts them.
waited() { cat "$work/waited" 2>/dev/null || echo 0; }

# Runs a command line of a shell on a machine. When the network goes, it waits for up to 20 minutes and does it
# again: to Kanz that is one more cut, and it is none of the script's business. What is started with it says
# nothing against a second time. A file that it reads is given as the third argument: a pipe would be empty then.
shell_on() {
  local name out code begun
  name="$(name_of "$1")"
  if [ "$name" = here ]; then
    (cd && bash -c "$2") <"${3:-/dev/null}"
    return
  fi
  out="$(mktemp -p "$work")"
  while :; do
    code=0
    ssh -o BatchMode=yes -o ConnectTimeout=10 -o ControlPath="$work/$1.ssh" "$name" "$2" <"${3:-/dev/null}" >"$out" ||
      code=$?
    if [ "$code" != 255 ]; then
      cat "$out"
      rm -f "$out"
      return "$code"
    fi
    begun="$(date +%s)"
    progress "$run: the $1 cannot be reached"
    until open_the_way "$1"; do
      [ $(($(date +%s) - begun)) -lt 1200 ] || { rm -f "$out"; return 255; }
      sleep 5
    done
    echo $(($(waited) + $(date +%s) - begun)) >"$work/waited"
    progress "$run: the $1 is there again, after $(($(date +%s) - begun)) seconds"
  done
}

# Runs a function of there.sh on a machine: `on copy change api assign key 5`.
on() {
  local who="$1"
  shift
  shell_on "$who" "bash $(folder_of "$who")/there.sh $(printf '%q ' "$run" "$@")"
}

both() {
  on main "$@"
  on copy "$@"
}

# Refuses the usual data folder, one that has it or is in it, and one that somebody else uses.
prepare='set -eu
folder="$1"
mkdir -p "$folder"
at="$(cd "$folder" && pwd -P)"
home="$(cd && pwd -P)"
for usual in "$HOME/.local/share/kanz" "${XDG_DATA_HOME:-$HOME/.local/share}/kanz" "${KANZ_DATA_DIR:-$HOME/.local/share/kanz}"; do
  usual="$(realpath -m "$usual")"
  case "$at/" in "$usual/"*) echo "$folder is the usual data folder, or in it." >&2; exit 1 ;; esac
  case "$usual/" in "$at/"*) echo "The usual data folder is in $folder." >&2; exit 1 ;; esac
done
case "$at/" in "$home"/?*) ;; *) echo "$folder is not below the home folder." >&2; exit 1 ;; esac
if [ -e "$at/kanz.db" ] || [ -e "$at/kanz.toml" ]; then echo "$folder is a data folder." >&2; exit 1; fi
for one in bash jq curl sqlite3 setsid mkfifo; do
  command -v "$one" >/dev/null || { echo "$one is missing." >&2; exit 1; }
done
mkdir -p "$at/bin" "$at/runs"
'

send() {
  local who="$1" name
  shift
  name="$(name_of "$who")"
  if [ "$name" = here ]; then
    cp "$@" "$HOME/$(folder_of "$who")/$new/"
  else
    scp -q -o BatchMode=yes -o ControlPath="$work/$who.ssh" "$@" "$name:$(folder_of "$who")/$new/"
  fi
}

set_up() {
  local who name folder_there
  for who in main copy; do
    name="$(name_of "$who")" folder_there="$(folder_of "$who")"
    if [ "$name" != here ]; then
      open_the_way "$who" || { echo "ssh does not get in to the machine of the $who." >&2; exit 1; }
    fi
    shell_on "$who" "bash -c $(printf %q "$prepare") prepare $folder_there && mkdir -p $folder_there/$new"
    send "$who" "$here/there.sh"
    shell_on "$who" "mv $folder_there/$new/there.sh $folder_there/there.sh"
  done
}

# Brings a file to `bin` on both, under this name.
bring() {
  local source="$1" name="$2" who sum there
  sum="$(sha256sum <"$source")"
  for who in main copy; do
    there="$(folder_of "$who")"
    if [ "$(shell_on "$who" "cat $there/bin/$name 2>/dev/null | sha256sum")" != "$sum" ]; then
      send "$who" "$source"
      # In its place at once: another one may run.
      shell_on "$who" "mv $there/$new/$(basename "$source") $there/bin/$name"
    fi
  done
}

bring_kanz() {
  bring "$binaries/kanz" kanz
  bring "$binaries/kanz-relay" kanz-relay
  [ "$(shell_on main "$(folder_of main)/bin/kanz --version")" = "$(shell_on copy "$(folder_of copy)/bin/kanz --version")" ]
}

finish() {
  local code=$? who left
  trap - EXIT INT TERM
  for who in main copy; do
    # A folder that was refused has nothing of ours.
    if shell_on "$who" "test -d $(folder_of "$who")/$new" 2>/dev/null; then
      left="$(on "$who" end_all "$ends" 2>&1 || true)"
      [ -z "$left" ] || { echo "On the machine of the $who: $left" >&2; code=1; }
      shell_on "$who" "rmdir $(folder_of "$who")/$new" || true
    fi
    [ "$(name_of "$who")" = here ] || ssh -O exit -o ControlPath="$work/$who.ssh" "$(name_of "$who")" 2>/dev/null || true
  done
  rm -r "$work"
  exit "$code"
}

# --- for the cases -------------------------------------------------------------------------------

# Also into a file that is on the disk at once, so that a computer which goes off leaves something to read.
progress() {
  mkdir -p "$HOME/$folder"
  printf '%s %s\n' "$(date '+%F %T')" "$*" >>"$HOME/$folder/progress"
  command sync "$HOME/$folder/progress"
}

note() {
  printf '    %s\n' "$*"
  progress "$run: $*"
}

# Leaves the case out, with what it needs.
skip() {
  note "left out: $*"
  exit 77
}

fail() {
  printf '    FAILED: %s\n' "$*" >&2
  progress "$run FAILED: $*"
  exit 1
}

is() {
  [ "$2" = "$3" ] || fail "$1: \"$2\", and not \"$3\""
}

is_one_of() {
  local what="$1" found="$2" one
  shift 2
  for one in "$@"; do [ "$found" != "$one" ] || return 0; done
  fail "$what: \"$found\", and not one of: $*"
}

# Waits up to that many seconds until what a command says is this text.
until_it_says() {
  local seconds="$1" text="$2" said='' until
  shift 2
  until=$(($(date +%s) + seconds - $(waited)))
  while :; do
    said="$("$@" 2>/dev/null)" || true
    [ "$said" != "$text" ] || return 0
    [ $(($(date +%s) - $(waited))) -le "$until" ] || fail "waited $seconds seconds for \"$text\" of \"$*\", and it says \"$said\""
    sleep 0.05
  done
}

# The machine that follows the other one. A case in which the two change places sets it.
follows=copy

# What `get_sync` says on the one that follows: `sync .state`.
sync() { on "$follows" api GET /v1/sync | jq -r ".body | $1"; }

# A line of the relay: `tell cut-after 0 /v1/assign`. Several are several arguments: `tell "rules" "open"`.
tell() { on main tell "$@"; }

serve_main() {
  on main serve_again --host "$address" --port "$port" --allow-remote
  on main until_true 10 network_is_open
}

# A file that lets the copy in, by way of the relay. It is there on the copy as `laptop.kanz`.
let_in() {
  local file there
  file="$(folder_of main)/runs/$run/$1" there="$(folder_of copy)/runs/$run"
  on main kanz devices add "$1" --to "$file" --json >"$work/device.json" || fail "no device: $(cat "$work/device.json")"
  shell_on main "jq --arg to http://$address:$((port + 1)) '.address = \$to' $file" >"$work/laptop.kanz"
  shell_on copy "umask 077; cat >$there/laptop.kanz" "$work/laptop.kanz"
  jq -r .device "$work/device.json"
}

connect() { on copy kanz connect "$(folder_of copy)/runs/$run/laptop.kanz" --json "$@"; }

# The sample budget on the main server, and a copy that follows it. Every case begins with this.
two() {
  on main seed
  serve_main
  on main relay "$address:$((port + 1))" "$address:$port"
  shell_on copy "mkdir -p $(folder_of copy)/runs/$run"
  device="$(let_in laptop)"
  connect >/dev/null
  on copy serve
  on copy watch
  until_it_says 20 connected sync .state
}

is_level() {
  local sync
  sync="$(on "$follows" api POST /v1/sync/now '{}')"
  [ "$(jq -r '.body | .state + " " + (.queued | tostring)' <<<"$sync")" = "connected 0" ] || { echo "$sync"; return; }
  [ "$(on main last_version)" = "$(on copy last_version)" ] && echo yes
}

# Waits until the copy has sent everything. A long queue on a slow disk takes its time: 60 seconds count from
# the last moment at which it got shorter.
until_level() {
  local said queued least='' last
  last=$(($(date +%s) - $(waited)))
  while said="$(is_level)" || true; [ "$said" != yes ]; do
    queued="$(jq -r '.body.queued // empty' <<<"$said" 2>/dev/null)" || true
    if [ -n "$queued" ] && { [ -z "$least" ] || [ "$queued" -lt "$least" ]; }; then
      least="$queued" last=$(($(date +%s) - $(waited)))
    fi
    [ $(($(date +%s) - $(waited) - last)) -le 60 ] || fail "the queue did not get shorter for 60 seconds: \"$said\""
    sleep 0.05
  done
}

# The two budgets, both Histories and `kanz check` on both. Every case ends with this.
the_same() {
  local who
  until_level
  for who in main copy; do
    on "$who" rows >"$work/$who.rows"
    # A moment is told as it is on the clock of each machine, and the list of months begins at its own. On
    # two days they are left out here. The moments are among the rows, as seconds.
    on "$who" kanz log --limit 1000 --json |
      jq -S --arg clocks "${clocks:-one}" 'if $clocks == "two"
        then .changes | del(.. | objects | .date, .day, .time, .made, .text) else . end' >"$work/$who.log"
    on "$who" kanz check --json >"$work/$who.check" || true
    is "kanz check on the $who" "$(jq -r .fine "$work/$who.check")" true
  done
  cmp -s "$work/main.rows" "$work/copy.rows" ||
    fail "the budgets differ: $(diff "$work/main.rows" "$work/copy.rows" | head -c 2000)"
  cmp -s "$work/main.log" "$work/copy.log" ||
    fail "the Histories differ: $(diff "$work/main.log" "$work/copy.log" | head -c 2000)"
  [ "$(jq '(.changes? // .) | length' "$work/main.log")" -gt 0 ] || fail "there is no History"
  note "the same on both: $(wc -l <"$work/main.rows") rows, $(jq '(.changes? // .) | length' "$work/main.log") changes in History, and both checks are fine"
}

# How often a change is in both Histories.
times() { echo "$(on main times "$1") $(on copy times "$1")"; }
is_once() { is "how often $1 is on the main server and on the copy" "$(times "$1")" "1 1"; }

# That a change is there as its caller was told: once when it was saved or queued, never when it was
# refused, and once at most when no answer came.
is_as_told() {
  local key told how
  key="$(jq -r .key <<<"$1")" told="$(jq -r .told <<<"$1")" how="$(times "$(jq -r .key <<<"$1")")"
  case "$told: $how" in
    "saved: 1 1" | "queued: 1 1" | "refused: 0 0" | "nothing: 0 0" | "nothing: 1 1") ;;
    *) fail "$key is there $how times, and its caller was told: $1" ;;
  esac
}

# The same for all that was told on both machines, in the file `told` of each. A key that was asked for
# twice was saved or queued when one of the two was told so. One that was queued and did not fit any more is
# set aside, and one that had nothing left to do is over without a version: neither is in the budget.
all_is_as_told() {
  on main all_times >"$work/there"
  on copy all_times >"$work/here"
  on copy all_rows >"$work/queue"
  cmp -s "$work/there" "$work/here" || fail "the keys differ"
  : >"$work/told"
  local who
  for who in main copy; do shell_on "$who" "cat $(folder_of "$who")/runs/$run/told 2>/dev/null || true" >>"$work/told"; done
  jq -rs --slurpfile there "$work/there" --slurpfile queue "$work/queue" '
    group_by(.key)[] | .[0].key as $key | [.[].told] as $told
    | ($there[0][$key] // [0, null]) as [$times, $change] | $queue[0][$key] as $row
    | ($row != null and ($row[0] == "conflict" or ($row[0] == "saved" and $row[1] == null))) as $is_aside
    | (if any($told[]; . == "saved") then $times == 1
       elif any($told[]; . == "queued") then $times == 1 or ($times == 0 and $is_aside)
       elif any($told[]; . == "nothing") then $times <= 1 else $times == 0 end) as $is_so
    | select(($is_so | not) or any(.[]; .told == "saved" and .change != $change))
    | "\($key) is there \($times) times as change \($change), its row is \($row), and its caller was told: \(tojson)"
    ' "$work/told" >"$work/wrong"
  [ ! -s "$work/wrong" ] || fail "$(head -c 4000 "$work/wrong")"
}

# How many were told what, of a file with one on each line.
tally() { jq -rs "group_by(.$2) | map(\"\(length) \(.[0].$2)\") | join(\", \")" "$1"; }

doors=(api mcp cli)
names=(assign add_transaction move_money)
turn=0
# A change on the copy, at the next door. What its caller was told is in $said.
change() {
  local door="${doors[$((turn % 3))]}" name="${names[$((turn / 3 % 3))]}"
  turn=$((turn + 1))
  said="$(on copy change "${2:-$door}" "${3:-$name}" "$1" 1)"
}
told() { jq -r .told <<<"$said"; }

# Opens the page of the server on a machine in the Chromium of this computer, and keeps it open. The other
# machine is reached through ssh. The pictures stay in FOLDER/pictures.
open_page() {
  local who="$1" url
  [ -d ui/node_modules/playwright-core ] || skip "ui/node_modules is not there: npm ci --prefix ui"
  pictures="$HOME/$folder/pictures/$run"
  mkdir -p "$pictures"
  on "$who" where_it_is >"$work/server.json"
  url="$(jq -r .url "$work/server.json")"
  if [ "$(name_of "$who")" != here ]; then
    ssh -O forward -o ControlPath="$work/$who.ssh" -L "${url##*:}:127.0.0.1:${url##*:}" "$(name_of "$who")"
  fi
  curl -sf -m 5 "$url/" 2>/dev/null | grep '/assets/' >/dev/null ||
    skip "this kanz has no page in it: npm run build --prefix ui, and then build it"
  rm -f "$work/page.in"
  mkfifo "$work/page.in"
  node scripts/two-machines/page.mjs "$work/server.json" "$pictures" <>"$work/page.in" >"$work/page.out" 2>&1 &
  page=$!
  steps=0
}

# One step in the page. It is over when the page says so.
step() {
  steps=$((steps + 1))
  # Nobody reads that any more when the browser did not start, and a write would wait for ever.
  kill -0 "$page" 2>/dev/null || fail "the page is not there: $(head -c 2000 "$work/page.out")"
  echo "$*" >"$work/page.in"
  until_it_says 60 "$steps" grep -c '^\(done\|WRONG\)' "$work/page.out"
  ! grep '^WRONG' "$work/page.out" >/dev/null || fail "$(cat "$work/page.out")"
}

close_page() {
  echo end >"$work/page.in"
  wait "$page"
}

# Has both change the same transactions while they are apart: `make_conflicts name 4` leaves 4 conflicts on
# the copy. Number 1 has a later change that needs it. In `records` are the transactions, in their order.
make_conflicts() {
  local name="$1" many="$2" number
  records=()
  for number in $(seq "$many"); do
    change "$name-base-$number" api add_transaction
    is "what was told" "$(told)" saved
    records+=("$(jq -r .record <<<"$said")")
  done
  tell close
  until_it_says 15 offline sync .state
  for number in $(seq "$many"); do
    said="$(on main change api edit_transaction "$name-there-$number" $((20 + number)) "${records[$((number - 1))]}")"
    is "what was told there" "$(told)" saved
    said="$(on copy change "${doors[$((number % 3))]}" edit_transaction "$name-here-$number" $((40 + number)) "${records[$((number - 1))]}")"
    is "what was told here" "$(told)" queued
  done
  said="$(on copy change api edit_transaction "$name-later-1" 60 "${records[0]}")"
  is "what was told here" "$(told)" queued
  tell open
  until_it_says 60 yes is_level
  is "how many are set aside" "$(on copy conflicts api | jq '.conflicts | length')" "$many"
}

# The number of the conflict that a change with this key is.
number_of() { on copy read_file queue.db "SELECT id FROM queue WHERE key LIKE '%/$1'"; }

# That every door of a machine has one and the same list, in the same words. It is in $work/list then.
the_same_list() {
  local who="$1" door text one
  on "$who" conflicts api >"$work/list"
  for door in mcp cli; do
    on "$who" conflicts "$door" >"$work/list.$door"
    cmp -s "$work/list" "$work/list.$door" || fail "the list at $door is another one: $(diff "$work/list" "$work/list.$door" | head -c 2000)"
  done
  # What a person reads in a terminal has each sentence of it. Lines are broken nowhere.
  on "$who" kanz conflicts list >"$work/list.text"
  while IFS= read -r one; do
    grep -qF -- "$one" "$work/list.text" || fail "kanz conflicts list does not say \"$one\""
  done < <(jq -r '.conflicts[] | .short, .message, .next, .mine.did, .mine.leaves, .theirs_leaves, .theirs[].did, .cannot_keep,
    (.with[] | .did, .then) | select(. != null)' "$work/list")
}

log_is_open() { [ "$(on main passed /v1/copy/log)" -ge 1 ] && echo yes; }

# Makes a change on the copy that the main server saves, while nothing of it comes back: the log is late
# when the change is made, and then the network goes. `tell rules open` brings it back.
lose_the_answer_and_the_log() {
  local door="$1" key="$2" asking
  on main from_now
  tell "wait 2500 /v1/copy/log" cut
  until_it_says 10 yes log_is_open
  until_it_says 10 connected sync .state
  on copy change "$door" assign "$key" 1 >"$work/said" &
  asking=$!
  until_it_says 10 1 on main times "$key"
  tell close
  wait "$asking"
  said="$(cat "$work/said")"
  is "what was told when all was lost" "$(told)" queued
}

# --- the cases -----------------------------------------------------------------------------------

[ "$*" != stop ] || { ends=''; trap finish EXIT; set_up; echo "Ended what was left."; exit 0; }

all=("$here"/cases/*.sh)
chosen=()
if [ $# = 0 ]; then chosen=("${all[@]}"); fi
for want in "$@"; do
  found=("$here/cases/$want"*.sh)
  [ -f "${found[0]}" ] || { echo "There is no case $want. There are: $(basename -s .sh "${all[@]}" | paste -sd' ')" >&2; exit 2; }
  chosen+=("${found[@]}")
done
for one in kanz kanz-relay; do
  [ -x "$binaries/$one" ] || { echo "$binaries/$one is not there. Build it first." >&2; exit 2; }
done

trap finish EXIT
trap 'exit 130' INT TERM
set_up
bring_kanz || { echo "The two do not run the same Kanz." >&2; exit 1; }
address="${ADDRESS:-$(shell_on main 'tailscale ip -4' | head -1)}"

load() { shell_on "$1" 'cut -d" " -f1 /proc/loadavg'; }

results="$work/results"
: >"$results"
: >"$work/states"
is_bad=0
for file in "${chosen[@]}"; do
  case="$(basename -s .sh "$file")"
  about="$(sed -n '1s/^# *//p' "$file")"
  row="| $case | $about |"
  for number in $(seq "$times"); do
    run="$began_at-$case-$number"
    printf '\n== %s, %s of %s: %s\n' "$case" "$number" "$times" "$about"
    progress "$run begins, with $("$binaries/kanz" --version) $(sha256sum "$binaries/kanz" | cut -c1-12)"
    before="$SECONDS"
    # In a shell of its own: what a case sets is gone after it. No `if` around it, which would turn `set -e` off.
    set +e
    (
      set -e
      turn=$((number - 1))
      # shellcheck source=/dev/null
      . "$file"
      the_case
    )
    code=$?
    set -e
    if [ "$code" != 0 ] && [ -s "$work/did" ]; then printf '    what went wrong before that:\n%s\n' "$(tail -25 "$work/did" | sed 's/^/      /')"; fi
    rm -f "$work/did"
    # What the copy was in, also when the case failed.
    on copy states >>"$work/states" 2>/dev/null || true
    left="$(both end_all "$run" 2>&1 || true)"
    [ -z "$left" ] || { note "still runs: $left"; code=1; }
    # Load is what others do on the two computers. A time says little when it is high.
    printf '    %s in %s seconds, with a load of %s on the main server and %s on the copy\n' \
      "$(case "$code" in 0) echo passed ;; 77) echo "left out" ;; *) false ;; esac || echo "FAILED, and what it left is in $folder/runs/$run")" \
      "$((SECONDS - before))" "$(load main)" "$(load copy)"
    if [ "$code" = 77 ]; then
      row+=" left out |"
      for who in main copy; do shell_on "$who" "rm -rf $(folder_of "$who")/runs/$run"; done
    elif [ "$code" = 0 ]; then
      row+=" passed |"
      for who in main copy; do shell_on "$who" "rm -r $(folder_of "$who")/runs/$run"; done
    else
      row+=" **failed** |"
      is_bad=1
    fi
  done
  echo "$row" >>"$results"
done

# Two states with an arrow between them are a move. A state that is over sooner than it is told is not
# in the event stream, so a move here may have had one in between. The moves there are, are those of the
# table in docs/architecture/sync.md.
moves() { awk -F' > ' '{for (i = 2; i <= NF; i++) print $(i - 1) " > " $i}' "$work/states" | sort | uniq -c | sort -rn; }

{
  printf '\n| Case | What |'
  for number in $(seq "$times"); do printf ' Time %s |' "$number"; done
  printf '\n|---|---|'
  for number in $(seq "$times"); do printf '%s' '---|'; done
  printf '\n'
  cat "$results"
  printf '\nThe states the copy was in: %s\n' "$(sed 's/ > /\n/g' "$work/states" | sort -u | paste -sd, | sed 's/,/, /g')"
  printf '\nIts moves, and how often:\n\n'
  moves
  printf '\nNever seen: '
  for one in 'connected > offline' 'connected > syncing' 'connected > needs_attention' \
    'syncing > connected' 'syncing > offline' 'syncing > needs_attention' \
    'offline > syncing' 'offline > needs_attention' 'needs_attention > syncing'; do
    grep -q " $one\$" <<<"$(moves | sed 's/ ([a-z_]*)//g')" || printf '%s. ' "$one"
  done
  printf '\n'
}
exit "$is_bad"
