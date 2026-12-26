# The main server is lost for good while a change is on its way to it. The copy takes its place, and the old one comes back

# Whether that change arrived before the main server was lost. t24 is this case with `yes`.
arrives="${arrives:-no}"

# Whether what only the old main server had comes into its list of conflicts, and nobody is asked. That is #126.
# Once it is there this says `yes`, and what is asked until then can go.
in_the_list="${IN_THE_LIST:-no}"

waits=(on-its-way waits-1 waits-2 waits-3)

the_main_server_is_lost() {
  local asking number door doors=(api mcp cli) names=(add_transaction move_money assign)
  # The log is late, so nobody hears of what the main server saves right before it is lost.
  on main from_now
  if [ "$arrives" = yes ]; then
    tell "wait 2500 /v1/copy/log" "wait 60000 /v1/assign" cut
  else
    tell "wait 2500 /v1/copy/log" "lose /v1/assign" cut
  fi
  until_it_says 10 yes log_is_open
  until_it_says 10 connected sync .state
  on copy change api assign on-its-way 1 >"$work/said" &
  asking=$!
  is_on_its_way() { on copy queue | tail -1; }
  until_it_says 10 "on-its-way sent" is_on_its_way
  if [ "$arrives" = yes ]; then until_it_says 5 1 on main times on-its-way; fi
  said="$(on main change api add_transaction only-there-1 7)"
  on main signal kanz KILL
  tell close
  is "what was told there" "$(told)" saved
  wait "$asking"
  said="$(cat "$work/said")"
  is "what was told when the main server was lost" "$(told)" queued
  is "how often it arrived there" "$(on main all_times | jq '.["on-its-way"][0] // 0')" "$([ "$arrives" = yes ] && echo 1 || echo 0)"
  is "how often the copy has what only the main server saved" "$(on copy times only-there-1)" 0
  on main move_away

  until_it_says 15 offline sync .state
  for number in 1 2 3; do
    door="${doors[$((number - 1))]}"
    change "waits-$number" "$door" "${names[$((number - 1))]}"
    is "what was told without a main server" "$(told)" queued
  done
  is "the queue" "$(on copy queue | tail -4 | paste -sd,)" "on-its-way sent,waits-1 queued,waits-2 queued,waits-3 queued"
}

# It says what a person has to know, and changes nothing. With a yes it is the main server.
promote() {
  local before key
  on copy signal kanz TERM
  before="$(on copy all_that_is_here)"
  if on copy kanz promote --json >"$work/asked" 2>&1; then fail "nobody was asked: $(cat "$work/asked")"; fi
  is "what it says without a yes" "$(jq -c '[.code, .about.main.answers, .about.main.not_here, .about.missing, .about.queued, .about.conflicts]' "$work/asked")" \
    '["needs_choice",false,null,0,4,0]'
  for key in "This copy was last synced " " does not answer. What was changed there since is not here." " 4 changes are queued"; do
    [[ "$(jq -r .message "$work/asked")" = *"$key"* ]] || fail "it does not say \"$key\": $(cat "$work/asked")"
  done
  [[ "$(jq -r .next "$work/asked")" = *"kanz promote --yes"* ]] || fail "it does not say how: $(cat "$work/asked")"
  is "what is here after it was asked" "$(on copy all_that_is_here)" "$before"
  note "asked: $(jq -r .message "$work/asked")"

  on copy kanz promote --yes --json >"$work/promoted" || fail "not promoted: $(cat "$work/promoted")"
  is "what it says after a yes" "$(jq -c '[.old, .queued, .conflicts, (.steps | length)]' "$work/promoted")" '["not_told_yet",0,0,3]'
  is "how often the backup has what waited" "$(on copy times_in "$(jq -r .kept "$work/promoted")" waits-1)" 0
  for key in "${waits[@]}"; do is "how often $key is in History" "$(on copy times "$key")" 1; done
  is "their order" "$(on copy order_of '' | tail -4 | paste -sd' ')" "${waits[*]}"
  is "kanz check on the new main server" "$(on copy kanz check --json | jq -r .fine)" true
  note "promoted: $(jq -r .did "$work/promoted")"
}

serve_the_new_one() {
  on copy serve_again --host "$new_address" --port "$((port + 2))" --allow-remote
  on copy until_true 10 network_is_open
}

the_case() {
  local new_address door key file
  new_address="$(shell_on copy 'tailscale ip -4' | head -1)"
  two
  change before
  is "what was told" "$(told)" saved
  until_level
  the_main_server_is_lost
  promote
  serve_the_new_one
  for door in api mcp cli; do
    change "after-$door" "$door" add_transaction
    is "what the new main server told" "$(told)" saved
  done
  is "what it is" "$(sync '.role + " " + (.reason // "")')" "main "

  # The old one is there again as it was, and has not heard of anything. Somebody uses it.
  on main bring_back
  serve_main
  follows=main
  is "what the old one is" "$(sync '.role + " " + (.reason // "")')" "main "
  said="$(on main change api add_transaction only-there-2 8)"
  is "what was told there" "$(told)" saved
  tell rules open
  if [ "$arrives" = yes ]; then
    # Every five minutes.
    until_it_says 330 replaced sync .reason
    note "the new main server found the old one by itself"
  else
    # And as it starts.
    on copy signal kanz TERM
    serve_the_new_one
    until_it_says 20 replaced sync .reason
    note "the new main server found the old one as it started"
  fi
  is "what it says" "$(sync .text)" "This computer is not the main server any more"
  until_it_says 10 no on copy has_somebody_to_tell
  is "a read there" "$(on main api GET /v1/overview | jq .status)" 200
  for door in api mcp cli; do
    said="$(on main change "$door" add_transaction "too-late-$door" 1)"
    is "what was told there" "$(jq -c '[.told, .why.code, .why.message]' <<<"$said")" \
      '["refused","replaced","This computer is not the main server any more, so nothing was changed."]'
    [[ "$(jq -r .why.next <<<"$said")" = *"kanz devices add"* ]] || fail "it does not say what to do: $said"
  done
  note "the old one refuses a change at every door: $(jq -r '.why.message + " " + .why.next' <<<"$said")"

  # It becomes a copy of the new one. There is no relay between them.
  file="runs/$run/old.kanz"
  on copy kanz devices add old --to "$(folder_of copy)/$file" --json >"$work/device.json" || fail "no device: $(cat "$work/device.json")"
  shell_on copy "cat $(folder_of copy)/$file" >"$work/old.kanz"
  shell_on main "umask 077; cat >$(folder_of main)/$file" "$work/old.kanz"
  if [ "$in_the_list" = yes ]; then
    on main kanz connect "$(folder_of main)/$file" --json >"$work/connected" || fail "not connected: $(cat "$work/connected")"
    until_level
    for key in only-there-1 only-there-2; do
      is "why $key is in the list" "$(on main all_rows | jq -c --arg key "$key" '.[$key]')" '["conflict",null,"only_here"]'
    done
    is "how many are in the list" "$(sync .conflicts)" 2
    [ "$(on main settle api "$(on main read_file queue.db "SELECT id FROM queue WHERE key LIKE '%/only-there-1'")" mine | jq .no)" = null ] ||
      fail "only-there-1 cannot be made again"
    [ "$(on main settle cli "$(on main read_file queue.db "SELECT id FROM queue WHERE key LIKE '%/only-there-2'")" theirs | jq .no)" = null ] ||
      fail "only-there-2 cannot be left out"
    until_level
    is_once only-there-1
    is "how often only-there-2 is there and here" "$(times only-there-2)" "0 0"
    note "what only the old one had was in its list of conflicts: one was made again, and one was left out"
  else
    if on main kanz connect "$(folder_of main)/$file" --json >"$work/connected" 2>&1; then fail "nobody was asked: $(cat "$work/connected")"; fi
    is "why it asks" "$(jq -r .code "$work/connected")" needs_choice
    on main kanz connect "$(folder_of main)/$file" --replace --json >"$work/connected" || fail "not connected: $(cat "$work/connected")"
    until_level
    for key in only-there-1 only-there-2; do
      is "how often $key is there and here" "$(times "$key")" "0 0"
      is "how often $key is in the file that is kept" "$(on main times_in "$(jq -r .kept "$work/connected")" "$key")" 1
    done
    note "what only the old one had is in the file that it keeps, and in no list until #126"
  fi
  is "what the old one is" "$(sync .role)" copy
  for key in before "${waits[@]}" after-api after-mcp after-cli; do is_once "$key"; done
  for door in api mcp cli; do
    is "how often a refused one is there and here" "$(times "too-late-$door")" "0 0"
    said="$(on main change "$door" assign "as-a-copy-$door" 1)"
    is "what the old one was told as a copy" "$(told)" saved
    is_once "as-a-copy-$door"
  done
  the_same
}
