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

kanz() { "$base/bin/kanz" "$@" </dev/null; }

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

# When a process began, in ticks since the computer started. With the number it names one process for
# good: a number is used again.
began() { sed 's/^.*) //' "/proc/$1/stat" 2>/dev/null | cut -d' ' -f20; }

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

serve() {
  local pid
  mkdir -p "$run"
  begin kanz "$run/serve.log" "$base/bin/kanz" serve "$@"
  pid="$(process kanz)" || { tail -3 "$run/serve.log" >&2; return 1; }
  if ! until_true 20 is_served_by "$pid"; then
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
  if [ -n "$pid" ] && [ "$(readlink "/proc/$pid/exe" 2>/dev/null)" = "$base/bin/kanz" ] \
    && ! grep -q "^$(basename "$run")/[a-z]* $pid $(began "$pid")\$" "$base/processes"; then
    note "$(basename "$run")/other" "$pid"
    signal other TERM
  fi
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
  "$base/bin/kanz" mcp <"$talk" 2>>"$run/mcp.log" | {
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
    move_money) jq -cn --arg key "$2" --argjson n "$3" '{from: "Ready to assign", to: "Eating out", amount: $n}' ;;
    add_transaction)
      jq -cn --arg key "$2" --argjson n "$3" \
        '{account: "Cash", category: "Groceries", title: ("Bread " + $key), amount: $n}'
      ;;
  esac | jq -c --arg key "$2" '. + {idempotency_key: $key, reason: $key}'
}

path_of() {
  case "$1" in
    assign) echo /v1/assign ;;
    move_money) echo /v1/move-money ;;
    add_transaction) echo /v1/transactions ;;
  esac
}

# Makes a change at a door, and says what its caller was told:
#
#   saved     the main server has it, with its number
#   queued    it is kept until the main server answers
#   refused   nothing was changed, with the reason
#   nothing   no answer came, so nobody knows
change() {
  local door="$1" name="$2" key="$3" input begun answer said is_done=yes
  input="$(input_of "$name" "$key" "$4")"
  begun="$(now_ms)"
  case "$door" in
    api)
      answer="$(api POST "$(path_of "$name")" "$input")"
      said="$(jq -c 'if .status == 200 then {ok: .body} elif .status == 0 or .status >= 500 and (.body | type) != "object"
        then {nothing: .body} else {no: .body} end' <<<"$answer")"
      ;;
    mcp)
      answer="$(mcp "$name" "$input")"
      said="$(jq -c 'if .result == null then {nothing: .} elif .result.isError == true
        then {no: (.result.content[0].text | fromjson? // {message: .})}
        else {ok: .result.structuredContent} end' <<<"${answer:-null}")"
      ;;
    cli)
      local -a words
      mapfile -t words < <(jq -r 'to_entries[] | "--" + (.key | gsub("_"; "-")), (.value | tostring)' <<<"$input")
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
       change: .ok.change, did: .ok.did, why: (.no // .nothing)}' <<<"$said"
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

# How many changes in History have this key as their reason, as `kanz log` has it.
times() { kanz log --limit 1000 --json | jq --arg key "$1" '[.changes[] | select(.reason == $key)] | length'; }

# The same for every key there is, as one object.
all_times() {
  read_file kanz.db 'SELECT json_group_object(reason, many) FROM
    (SELECT reason, count(*) AS many FROM changes WHERE reason IS NOT NULL GROUP BY reason)'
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
