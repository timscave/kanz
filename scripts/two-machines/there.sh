#!/usr/bin/env bash
# What scripts/two-machines.sh does on one of the two machines. It is copied there, and called as
#
#   there.sh <run> <what> [arguments]
#
# A run has a folder of its own under `runs`, with its own data folder. Nothing outside the folder of
# this file is written, and no process is touched that is not in the list `processes`.
set -euo pipefail

base="$(cd "$(dirname "$0")" && pwd -P)"
run="$base/runs/$1"
data="$run/data"
what="$2"
shift 2

export KANZ_DATA_DIR="$data"
# No service has this name, so the one of the owner is never asked for.
export KANZ_SERVICE_NAME=kanz-two-machines.service
unset KANZ_TODAY XDG_DATA_HOME
# What a case sets for this machine, such as a time zone.
if [ -f "$run/settings" ]; then
  set -a
  # shellcheck source=/dev/null
  . "$run/settings"
  set +a
fi

say() { printf '%s\n' "$*" >&2; }
now_ms() { date +%s%3N; }

# The program of this machine: another one when `settings` names an older version.
program="$base/bin/${KANZ_PROGRAM:-kanz}"
kanz() { "$program" "$@" </dev/null; }

# Waits up to that many seconds.
until_true() {
  local until=$(($(now_ms) + $1 * 1000))
  shift
  while ! "$@" >/dev/null 2>&1; do
    if [ "$(now_ms)" -gt "$until" ]; then
      say "never came: $*"
      return 1
    fi
    sleep 0.02
  done
}

# --- processes -----------------------------------------------------------------------------------

# When a process began: which start of the computer, and in ticks since then. With the number it names one
# process for good: a number is used again.
began() {
  local ticks
  ticks="$(sed 's/^.*) //' "/proc/$1/stat" 2>/dev/null | cut -d' ' -f20)"
  [ -z "$ticks" ] || printf '%s.%s\n' "$(cut -c1-8 /proc/sys/kernel/random/boot_id)" "$ticks"
}

# Writes a process down as one of ours: a name, its number and when it began.
note() { printf '%s %s %s\n' "$1" "$2" "$(began "$2")" >>"$base/processes"; }

# The process that has this name in this run, when it is still that one.
process() {
  local pid at
  read -r _ pid at < <(grep "^$(basename "$run")/$1 " "$base/processes" 2>/dev/null | tail -1) || return 1
  [ -n "$at" ] && [ "$(began "$pid")" = "$at" ] && ! is_dead "$pid" && printf '%s\n' "$pid"
}

is_dead() { [ ! -d "/proc/$1" ] || grep -q '^State:\s*[ZX]' "/proc/$1/status" 2>/dev/null; }

signal() {
  local pid
  pid="$(process "$1")" || { say "$1 does not run"; return 1; }
  kill -s "$2" "$pid"
  case "$2" in KILL | TERM) until_true 20 is_dead "$pid" ;; esac
}

# In the background, with nothing that keeps the ssh connection open.
begin() {
  local name="$1" out="$2"
  shift 2
  setsid "$@" </dev/null >>"$out" 2>&1 &
  note "$(basename "$run")/$name" "$!"
}

# The processes that still run, of the runs whose name begins so. Without one: of all.
left() {
  local name pid at
  [ -f "$base/processes" ] || return 0
  while read -r name pid at; do
    [[ "$name" = "${1:-}"* ]] || continue
    if [ "$(began "$pid")" = "$at" ] && ! is_dead "$pid"; then printf '%s %s\n' "$name" "$pid"; fi
  done <"$base/processes"
}

end_all() {
  local pid
  left "$@" | while read -r _ pid; do
    # One that is paused does not hear anything else.
    kill -s CONT "$pid" 2>/dev/null || true
    kill -s TERM "$pid" 2>/dev/null || true
    until_true 5 is_dead "$pid" 2>/dev/null || kill -s KILL "$pid" 2>/dev/null || true
  done
  left "$@"
  # What nobody wrote down, such as a server that `kanz mcp` started. It is told and not touched.
  local one
  for one in /proc/[0-9]*; do
    if [[ "$(readlink "$one/exe" 2>/dev/null)" = "$base/bin/"* ]] &&
      grep -qzs "^KANZ_DATA_DIR=$base/runs/${1:-}" "$one/environ"; then
      say "nobody wrote down ${one#/proc/}"
    fi
  done
}

# --- the server ----------------------------------------------------------------------------------

is_served_by() { [ "$(jq -r .pid "$data/server.json")" = "$1" ]; }

is_there() {
  local url
  url="$(jq -re .url "$data/server.json")" && curl -sf -m 2 "$url/health"
}

is_served_or_dead() { is_served_by "$1" || is_dead "$1"; }

serve() {
  local pid
  mkdir -p "$run"
  local -a with=()
  # A library that says the disk is full for as long as `is-full` is there, and nowhere but in this folder.
  if [ -n "${KANZ_FAULTS:-}" ]; then
    mkdir -p "$data"
    with=(env "LD_PRELOAD=$base/bin/$KANZ_FAULTS" "KANZ_FAULT_DIR=$data" "KANZ_FAULT_FULL_WHILE=$run/is-full")
  fi
  if [ -n "${KANZ_SLOW_DISK:-}" ]; then with=(env "LD_PRELOAD=$base/bin/slow-disk.so"); fi
  begin kanz "$run/serve.log" "${with[@]}" "$program" serve "$@"
  pid="$(process kanz)" || { tail -3 "$run/serve.log" >&2; return 1; }
  if ! until_true 20 is_served_or_dead "$pid" || is_dead "$pid"; then
    tail -5 "$run/serve.log" >&2
    return 1
  fi
}

# A server that `kanz mcp` started when there was none is ours too, and is stopped before another one
# is started here.
adopt() {
  local pid
  sleep 0.2
  pid="$(jq -r .pid "$data/server.json" 2>/dev/null)" || return 0
  if [ -n "$pid" ] && [[ "$(readlink "/proc/$pid/exe" 2>/dev/null)" = "$base/bin/kanz"* ]] \
    && ! grep -q "^$(basename "$run")/[a-z]* $pid $(began "$pid")\$" "$base/processes"; then
    note "$(basename "$run")/other" "$pid"
    signal other TERM
  fi
}

# The same while something else uses the budget: a command without a server is one for a moment. On a disk that
# others keep busy a start can take 20 seconds, since it waits for the disk about ten times.
serve_again() {
  local until=$(($(now_ms) + 180000)) pid
  # It was started already, and whoever asked did not hear of it.
  if pid="$(process kanz)" && is_served_by "$pid"; then return; fi
  while :; do
    adopt
    if serve "$@" 2>/dev/null; then return; fi
    [ "$(now_ms)" -lt "$until" ] || { serve "$@"; return; }
  done
}

network_is_open() { [ "$(jq -r .network.open "$data/server.json")" = true ]; }

seed() {
  mkdir -p "$run"
  kanz seed >/dev/null
}

# --- the relay -----------------------------------------------------------------------------------

relay() {
  mkfifo "$run/relay.in"
  # Opened for both, so that it never ends.
  setsid "$base/bin/kanz-relay" "$1" "$2" <>"$run/relay.in" >"$run/relay.out" 2>&1 &
  note "$(basename "$run")/relay" "$!"
  until_true 5 grep -q "^$1\$" "$run/relay.out" || { cat "$run/relay.out" >&2; return 1; }
  : >"$run/relay.since"
  echo 1 >"$run/relay.since"
}

dots() { grep -c '^\.$' "$run/relay.out" || true; }
has_dots() { [ "$(dots)" -ge "$1" ]; }

# Tells the relay some lines, and waits until it did them.
tell() {
  local next
  next=$(($(dots) + 1))
  printf '%s\n' "$@" passed >"$run/relay.in"
  until_true 5 has_dots "$next"
}

# Forgets what passed until now.
from_now() {
  tell
  wc -l <"$run/relay.out" >"$run/relay.since"
}

# How many requests with this text came through since then.
passed() {
  tell
  tail -n "+$(($(cat "$run/relay.since") + 1))" "$run/relay.out" | grep -cF -- "$1" || true
}

# --- a change ------------------------------------------------------------------------------------

# Asks a route as the app does. Answers with the status and the body.
api() {
  local method="$1" path="$2" body="${3:-}" url token answer
  url="$(jq -r .url "$data/server.json")"
  token="$(jq -r .token "$data/server.json")"
  answer="$(
    printf 'header = "authorization: Bearer %s"\n' "$token" |
      curl -sS -m 60 -K - -X "$method" -H 'content-type: application/json' ${body:+--data-binary "$body"} \
        -w '\n%{http_code}' "$url$path" 2>&1
  )" || true
  local status="${answer##*$'\n'}"
  answer="${answer%$'\n'*}"
  jq -cn --arg status "$status" --arg body "$answer" \
    '{status: ($status | tonumber? // 0), body: ($body | fromjson? // $body)}'
}

# One call of a tool, by an assistant that is started for it.
mcp() {
  local talk="$run/mcp.$BASHPID" answer
  mkfifo "$talk"
  "$program" mcp <"$talk" 2>>"$run/mcp.log" | {
    exec 9>"$talk"
    printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}' >&9
    read -r -t 30 _ || true
    printf '%s\n' '{"jsonrpc":"2.0","method":"notifications/initialized"}' >&9
    jq -cn --arg name "$1" --argjson input "$2" \
      '{jsonrpc: "2.0", id: 2, method: "tools/call", params: {name: $name, arguments: $input}}' >&9
    while read -r -t 60 answer; do
      if [ "$(jq -r .id <<<"$answer")" = 2 ]; then
        printf '%s\n' "$answer"
        break
      fi
    done
  } || true
  rm -f "$talk"
}

# The input of the operation of this name. An amount is never below zero.
input_of() {
  case "$1" in
    assign) jq -cn --arg key "$2" --argjson n "$3" '{category: "Groceries", add: $n}' ;;
    # The amount in the place of what is there. Two of these on two machines do not fit.
    set_amount) jq -cn --argjson n "$3" '{category: "Fuel", amount: $n}' ;;
    move_money) jq -cn --arg key "$2" --argjson n "$3" '{from: "Ready to assign", to: "Eating out", amount: $n}' ;;
    add_transaction)
      jq -cn --arg key "$2" --argjson n "$3" \
        '{account: "Cash", category: "Groceries", title: ("Bread " + $key), amount: $n}'
      ;;
    edit_transaction) jq -cn --argjson n "$3" --argjson one "$4" '{transaction: $one, amount: $n}' ;;
    delete_transaction | restore_transaction) jq -cn --argjson one "$4" '{transaction: $one}' ;;
    undo | redo) echo '{}' ;;
    # The number is in the name, so two machines can give the same one.
    add_account) jq -cn --argjson n "$3" '{action: "add", what: "account", kind: "cash", name: "Travel card \($n)", balance: 0}' ;;
    rename_account)
      jq -cn --argjson n "$3" '{action: "rename", what: "account", target: "Travel card \($n)", name: "Old travel card \($n)"}'
      ;;
  esac | jq -c --arg key "$2" '. + {idempotency_key: $key, reason: $key}'
}

# What the operation of a change is called.
operation_of() {
  case "$1" in
    set_amount) echo assign ;;
    *_account) echo manage_setup ;;
    *) echo "$1" ;;
  esac
}

route_of() {
  case "$1" in
    assign | set_amount) echo POST /v1/assign ;;
    move_money) echo POST /v1/move-money ;;
    add_transaction) echo POST /v1/transactions ;;
    edit_transaction) echo PATCH "/v1/transactions/$2" ;;
    delete_transaction) echo DELETE "/v1/transactions/$2" ;;
    restore_transaction) echo POST "/v1/transactions/$2/restore" ;;
    undo | redo) echo POST "/v1/$1" ;;
    *_account) echo POST /v1/setup ;;
  esac
}

# Makes a change at a door, and says what its caller was told:
#
#   saved     the main server has it, with its number
#   queued    it is kept until the main server answers
#   refused   nothing was changed, with the reason
#   nothing   no answer came, so nobody knows
change() {
  local door="$1" name="$2" key="$3" record="${5:-}" input begun answer said is_done=yes method path
  input="$(input_of "$name" "$key" "$4" "$record")"
  begun="$(now_ms)"
  case "$door" in
    api)
      read -r method path < <(route_of "$name" "$record")
      # What the route names is not said twice.
      answer="$(api "$method" "$path" "$(jq -c 'del(.transaction)' <<<"$input")")"
      said="$(jq -c 'if .status == 200 then {ok: .body} elif .status == 0 or .status >= 500 and (.body | type) != "object"
        then {nothing: .body} else {no: .body} end' <<<"$answer")"
      ;;
    mcp)
      answer="$(mcp "$(operation_of "$name")" "$input")"
      said="$(jq -c 'if .result == null then {nothing: .} elif .result.isError == true
        then {no: (.result.content[0].text | fromjson? // {message: .})}
        else {ok: .result.structuredContent} end' <<<"${answer:-null}")"
      ;;
    cli)
      local -a words
      mapfile -t words < <(jq -r 'if .transaction then .transaction else empty end, del(.transaction) | if type == "number"
        then tostring else to_entries[] | "--" + (.key | gsub("_"; "-")), (.value | tostring) end' <<<"$input")
      name="$(operation_of "$name")"
      answer="$(kanz "${name//_/-}" "${words[@]}" --json 2>"$run/cli.$key")" || is_done=no
      if [ "$is_done" = yes ]; then
        said="$(jq -c '{ok: .}' <<<"$answer")"
      else
        said="$(jq -cn --rawfile message "$run/cli.$key" '{no: ($message | fromjson? // {message: $message})}')"
      fi
      rm -f "$run/cli.$key"
      ;;
  esac
  # A server that was not reached, or failed, may have made the change all the same.
  jq -c --arg door "$door" --arg name "$name" --arg key "$key" --argjson ms "$(($(now_ms) - begun))" '
    (.no.message? // .no // "" | tostring) as $why
    | {door: $door, name: $name, key: $key, ms: $ms,
       told: (if has("ok") then (if .ok.queued == true then "queued" else "saved" end)
              elif has("nothing") or .no.code? == "internal" or ($why | test("cannot be reached|server answered 5"))
              then "nothing" else "refused" end),
       change: .ok.change, record: .ok.record, did: .ok.did, why: (.no // .nothing)}' <<<"$said"
}

# One change after the other until the file `enough` is there. What each caller was told goes to `told`.
write_until() {
  local prefix="$1" number=0
  shift
  local -a doors=("$@") names=(assign add_transaction move_money)
  while [ ! -e "$run/enough" ]; do
    number=$((number + 1))
    change "${doors[$((number % ${#doors[@]}))]}" "${names[$((number % 3))]}" "$prefix-$number" 1 >>"$run/told"
    sleep 0.05
  done
}

# Changes of every kind at every door, until the file `enough` is there. `shared` has the numbers of
# transactions that both machines change. The same seed asks for the same changes, as far as the numbers of
# the records are the same. A caller that heard nothing asks again half of the time, with its key.
write_random() {
  local prefix="$1" number=0 name key door record n said one
  local -a doors=(api mcp cli) records
  RANDOM="$2"
  shift 2
  records=("$@")
  while [ ! -e "$run/enough" ]; do
    number=$((number + 1))
    key="$prefix-$number" door="${doors[$((RANDOM % 3))]}" n=$((RANDOM % 20 + 1))
    record="${records[$((RANDOM % ${#records[@]}))]}"
    case $((RANDOM % 20)) in
      [0-5]) name=assign ;;
      [6-9]) name=add_transaction ;;
      1[0-1]) name=move_money ;;
      1[2-4]) name=edit_transaction ;;
      15) name=delete_transaction ;;
      1[6-7]) name=restore_transaction ;;
      18) name=undo ;;
      19) name=redo ;;
    esac
    said="$(change "$door" "$name" "$key" "$n" "$record")"
    printf '%s\n' "$said" >>"$run/told"
    if [ "$(jq -r .told <<<"$said")" = nothing ] && [ $((RANDOM % 2)) = 0 ]; then
      sleep "$((RANDOM % 4))"
      change "$door" "$name" "$key" "$n" "$record" >>"$run/told"
    fi
    # Also one that is only queued. Its number is a temporary one then, and stands for it for good.
    if [ "$name" = add_transaction ] && one="$(jq -re .record <<<"$said")"; then records+=("$one"); fi
    sleep "0.$(printf %03d $((RANDOM % 1000)))"
  done
}

# Adds that many transactions one after the other on one connection, as a script that brings a bank
# statement does. The rate is as curl takes it, such as `5/s`, and `none` is as fast as the server saves.
import_lines() {
  local name="$1" rate="$2" many="$3" number url token
  url="$(jq -r .url "$data/server.json")" token="$(jq -r .token "$data/server.json")"
  now_ms >"$run/imported.$name"
  {
    [ "$rate" = none ] || printf 'rate = "%s"\n' "$rate"
    for number in $(seq "$many"); do
      [ "$number" = 1 ] || echo next
      printf 'url = "%s/v1/transactions"\nheader = "authorization: Bearer %s"\nheader = "content-type: application/json"\n' "$url" "$token"
      printf 'data = "{\\"account\\":\\"Cash\\",\\"category\\":\\"Fuel\\",\\"title\\":\\"Line %s\\",\\"amount\\":1,\\"idempotency_key\\":\\"line-%s\\"}"\n' \
        "$name-$number" "$name-$number"
      printf 'output = "/dev/null"\nwrite-out = "%%{http_code}\\n"\n'
    done
  } | curl -sS -K - >"$run/statuses.$name"
  now_ms >>"$run/imported.$name"
}

begin_import() { begin import "$run/import.log" bash "$base/there.sh" "$(basename "$run")" import_lines "$@"; }
import_is_over() { process import >/dev/null || echo yes; }

# How many were added, and in how many milliseconds.
how_much_was_imported() {
  echo "$(grep -c '^200$' "$run/statuses.$1") $(($(tail -1 "$run/imported.$1") - $(head -1 "$run/imported.$1")))"
}

# One small change after the other at each door in turn, until the file `enough` is there.
write_small() {
  local number=0
  local -a doors=(api mcp cli)
  while [ ! -e "$run/enough" ]; do
    number=$((number + 1))
    change "${doors[$((number % 3))]}" assign "$1-$number" 1 >>"$run/told"
    sleep 0.3
  done
}

# In the background, so that it goes on whatever becomes of the connection to this machine.
begin_writing() {
  if process writer >/dev/null; then return; fi
  rm -f "$run/enough"
  begin writer "$run/writer.log" bash "$base/there.sh" "$(basename "$run")" "$@"
}

end_writing() {
  local pid
  touch "$run/enough"
  if pid="$(process writer)"; then until_true 100 is_dead "$pid"; fi
  adopt
}

# How long the disk takes to have one small write, in milliseconds: the middle of 50.
time_of_the_disk() {
  local number begun
  for number in $(seq 50); do
    begun="$(date +%s%N)"
    dd if=/dev/zero of="$run/disk" bs=4096 count=1 seek="$number" conv=notrunc,fsync status=none
    echo $((($(date +%s%N) - begun) / 100000))
  done | sort -n | sed -n '25{s/.$/.&/;s/^\./0./;p}'
}

# --- what is on the disk -------------------------------------------------------------------------

# Rows of a file as SQLite gives them. A server may have it.
read_file() { sqlite3 -readonly -cmd '.timeout 5000' "$data/$1" "$2"; }

# Everything in the budget file: a line for each row. The connected app that asked is only on the
# machine where it was asked, and how often the main server was replaced is in the queue.db of a copy.
rows() {
  local table columns
  for table in $(read_file kanz.db "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name"); do
    columns="$(read_file kanz.db "SELECT group_concat('quote(\"' || name || '\")', ' || ''|'' || ') FROM pragma_table_info('$table') WHERE name NOT IN ('connection_id', 'replaced')")"
    read_file kanz.db "SELECT '$table|' || $columns FROM \"$table\" ORDER BY 1"
  done
  read_file queue.db "SELECT 'replaced|' || replaced FROM machine"
}

# How many transactions have this title, on what this machine shows.
titled() { api GET "/v1/transactions?limit=200" | jq --arg title "$1" '[.body.transactions[] | select(.title == $title)] | length'; }

where_it_is() { jq -c '{url, token}' "$data/server.json"; }

# How many changes in History have this key as their reason, as `kanz log` has it.
times() { kanz log --limit 1000 --json | jq --arg key "$1" '[.changes[] | select(.reason == $key)] | length'; }

# The same for every key there is, as one object: how often it is there, and the number of its change.
all_times() {
  read_file kanz.db "SELECT json_group_object(key, json_array(many, change_id)) FROM
    (SELECT substr(idempotency_key, instr(idempotency_key, '/') + 1) AS key, count(*) AS many, change_id
     FROM applications WHERE idempotency_key IS NOT NULL GROUP BY key)"
}

# What became of each change of the copy, as one object: its state, its version and why it was set aside.
all_rows() {
  read_file queue.db "SELECT json_group_object(substr(key, instr(key, '/') + 1), json_array(state, version, why)) FROM queue"
}

# The day a change was made on, the month it changed, and the day of the transaction it made.
made() {
  read_file kanz.db "SELECT concat_ws(' ', made_on, effect ->> 'month',
    (SELECT date FROM transactions WHERE title = 'Bread $1')) FROM applications WHERE idempotency_key LIKE '%/$1'"
}

last_version() { read_file kanz.db "SELECT version || ' ' || stamp FROM applications ORDER BY version DESC LIMIT 1"; }

# The rows of the queue: the key without the name of the machine, and the state.
queue() { read_file queue.db "SELECT substr(key, instr(key, '/') + 1) || ' ' || state FROM queue ORDER BY position"; }

# Takes the budget and its log away, or the queue. Into the folder of the run: nothing is deleted.
lose() {
  local to
  to="$run/lost-$(now_ms)"
  mkdir "$to"
  mv "$data/$1"* "$to/"
}

# The computer is lost, with all that is on it, and comes back as it was.
move_away() { [ -e "$run/gone" ] || mv "$data" "$run/gone"; }
bring_back() { [ -e "$data" ] || mv "$run/gone" "$data"; }

# One line that is another one when anything is: in the budget, in the queue, or among the backups.
all_that_is_here() {
  {
    rows
    all_rows
    read_file queue.db "SELECT * FROM machine"
    if [ -d "$data/backups" ]; then ls "$data/backups"; fi
  } | sha256sum | cut -d' ' -f1
}

# How often a change is in a file that was kept.
times_in() { sqlite3 -readonly "$1" "SELECT count(*) FROM applications WHERE idempotency_key LIKE '%/$2'"; }

# Whether the main server whose place this one took still has to be told.
has_somebody_to_tell() { read_file queue.db "SELECT CASE WHEN old_address IS NULL THEN 'no' ELSE 'yes' END FROM machine"; }

# A backup of now, where no later one takes its place.
keep_backup() {
  local made
  made="$(kanz backups make --json | jq -r '.folder + "/" + .files[0].name')"
  cp "$made" "$run/kept.db"
  echo "$run/kept.db"
}

# Has this machine another time zone or another day, from its next start on.
setting() { mkdir -p "$run" && printf '%s\n' "$@" >"$run/settings"; }

today() { echo "${KANZ_TODAY:-$(date +%F)}"; }

# Writes over a whole file and keeps its length and its name, as a disk that fails does.
spoil() {
  head -c "$(stat -c %s "$data/$1")" /dev/zero | tr '\0' U | dd of="$data/$1" conv=notrunc status=none
}

# Has the disk full for the server, or with room again. Needs KANZ_FAULTS in `settings`.
disk() { if [ "$1" = full ]; then touch "$run/is-full"; else rm -f "$run/is-full"; fi; }

is_there_file() { if [ -e "$data/$1" ]; then echo yes; else echo no; fi; }

# What History says of a change with this reason: whether it is still queued.
is_marked_queued() { kanz log --limit 1000 --json | jq -r --arg key "$1" '[.changes[] | select(.reason == $key)][0].queued // false'; }

# What is assigned to a category this month, as this machine shows it.
assigned() { api GET "/v1/categories/$(jq -rn --arg name "$1" '$name | @uri')" | jq -r '.body.category.assigned.milli / 1000'; }

# How many files in `backups` are such a one. SQLite may have written a page or two into it as it was closed.
spoilt_ones() {
  local one many=0
  for one in "$data"/backups/*.db; do
    if [ "$(tr -cd U <"$one" | wc -c)" -gt 10000 ]; then many=$((many + 1)); fi
  done
  echo "$many"
}

# The keys that begin so, in the order in which their changes were saved here.
order_of() {
  read_file kanz.db "SELECT substr(idempotency_key, instr(idempotency_key, '/') + 1) AS key FROM applications
    WHERE key LIKE '$1%' ORDER BY version"
}

# What a transaction costs, in the budget of the main server and in no other one.
cost_of() { read_file kanz.db "SELECT -amount / 1000 FROM transactions WHERE id = $1"; }

# --- conflicts ---

# The list as this door has it. An assistant is told which texts are from outside, and nobody else is.
conflicts() {
  case "$1" in
    api) api GET /v1/sync/conflicts | jq '.body' ;;
    mcp) mcp list_conflicts '{}' | jq '.result.structuredContent' ;;
    cli) kanz conflicts list --json ;;
  esac | jq -cS 'del(.text_from_outside)'
}

# Settles one at a door, and says what its caller was told.
settle() {
  local door="$1" conflict="$2" keep="$3" based_on="${4:-null}" answer
  case "$door" in
    api)
      answer="$(api POST "/v1/sync/conflicts/$conflict" "{\"keep\": \"$keep\", \"based_on\": $based_on}")"
      jq -c 'if .status == 200 then .body else {no: .body} end' <<<"$answer"
      ;;
    mcp)
      answer="$(mcp settle_conflict "{\"conflict\": $conflict, \"keep\": \"$keep\", \"based_on\": $based_on}")"
      jq -c 'if .result.isError == true then {no: (.result.content[0].text | fromjson)} else .result.structuredContent end' <<<"$answer"
      ;;
    cli)
      local -a on=()
      [ "$based_on" = null ] || on=(--based-on "$based_on")
      if answer="$(kanz conflicts settle "$conflict" --keep "$keep" "${on[@]}" --json 2>"$run/settle")"; then
        jq -c . <<<"$answer"
      else
        jq -c '{no: .}' "$run/settle"
      fi
      ;;
  esac | jq -c 'del(.text_from_outside, .no.text_from_outside?)'
}

# --- what a copy says ----------------------------------------------------------------------------

# Follows the event stream and keeps what `event: sync` says, with the moment it came.
watch_loop() {
  local line kind='' url token
  while :; do
    if url="$(jq -re .url "$data/server.json" 2>/dev/null)" && token="$(jq -re .token "$data/server.json")"; then
      echo '{"start": true}' >>"$run/states"
      printf 'header = "authorization: Bearer %s"\n' "$token" | curl -sSN -K - "$url/v1/events" 2>/dev/null |
        while read -r line; do
          line="${line%$'\r'}"
          case "$line" in
            'event: '*) kind="${line#event: }" ;;
            'data: '*)
              if [ "$kind" = sync ]; then
                jq -c --argjson ms "$(now_ms)" '{ms: $ms, role, state, reason, queued, text}' <<<"${line#data: }" >>"$run/states"
              fi
              ;;
          esac
        done || true
    fi
    sleep 0.1
  done
}

watch() { begin watch "$run/watch.log" bash "$base/there.sh" "$(basename "$run")" watch_loop; }

# Each state it was in, one after the other. A new line for each start.
states() {
  jq -rs 'reduce .[] as $one ([[]];
      if $one.start then . + [[]]
      else (if $one.role == "main" then "main" elif $one.state == "needs_attention"
            then "needs_attention (" + $one.reason + ")" else $one.state end) as $name
        | if .[-1][-1] == $name then . else .[-1] += [$name] end end)
    | .[] | select(length > 0) | join(" > ")' "$run/states" 2>/dev/null || true
}

# When the copy first said this state after a moment.
when_it_was() {
  jq -rs --arg state "$1" --argjson after "$2" \
    '[.[] | select(.ms != null and .ms >= $after and .state == $state)][0].ms // empty' "$run/states"
}

# --- a kill in the middle ------------------------------------------------------------------------

# Makes a change and kills the server that many milliseconds after it began. Then says what the caller
# was told, and in what state the change was on the disk. The server does not run after it.
kill_in() {
  local wait="$1" door="$2" name="$3" key="$4" before after state asked
  before="$(queue | wc -l)"
  change "$door" "$name" "$key" 1 >"$run/told.$key" &
  asked=$!
  sleep "$(printf '%d.%03d' $((wait / 1000)) $((wait % 1000)))"
  signal kanz KILL
  wait "$asked" || true
  adopt
  # A copy of the file, since a look at it would already take its log in.
  mkdir "$run/then.$key"
  cp "$data"/queue.db* "$run/then.$key/"
  state="$(sqlite3 "$run/then.$key/queue.db" "SELECT state FROM queue WHERE key LIKE '%/$key'")"
  after="$(sqlite3 "$run/then.$key/queue.db" 'SELECT count(*) FROM queue')"
  jq -c --arg row "${state:-none}" --argjson before "$before" --argjson after "$after" --argjson wait "$wait" \
    '. + {row: $row, before: $before, after: $after, wait: $wait}' "$run/told.$key"
}

"$what" "$@"
