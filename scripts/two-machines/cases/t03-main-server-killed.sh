# The main server is killed while both are changed, and started again
the_case() {
  local round pid_copy pid_main who key many=0 rounds=5
  two
  on copy write_until copy api mcp cli &
  pid_copy=$!
  on main write_until main api &
  pid_main=$!
  for round in $(seq "$rounds"); do
    sleep "$((RANDOM % 3 + 1)).$((RANDOM % 10))"
    on main signal kanz KILL
    # Shorter and longer than the 3 seconds after which it counts as gone.
    sleep "$((round % 3 * 2)).$((RANDOM % 10))"
    serve_main
  done
  until_it_says 45 connected sync .state
  sleep 1
  for who in main copy; do shell_on "$who" "touch $folder/runs/$run/enough"; done
  wait "$pid_copy" "$pid_main"
  the_same
  # Each caller was told what became of it.
  on main all_times >"$work/there"
  for who in main copy; do
    shell_on "$who" "cat $folder/runs/$run/told" >"$work/$who.told"
    jq -rs --slurpfile there "$work/there" '
      .[] | . as $one | ($there[0][.key] // 0) as $times
      | select(if .told == "saved" or .told == "queued" then $times != 1
               elif .told == "refused" then $times != 0 else $times > 1 end)
      | "\(.key) at \(.door) was told \(.told) and is there \($times) times: \(.why)"' "$work/$who.told" >"$work/wrong"
    [ ! -s "$work/wrong" ] || fail "$(cat "$work/wrong")"
    note "killed $rounds times. The changes on the $who: $(tally "$work/$who.told" told)"
  done
}
