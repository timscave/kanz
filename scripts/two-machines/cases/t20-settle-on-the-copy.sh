# Conflicts are settled on the copy: in the page, by command, by an assistant and at the API, also alone

# Settles one at a door as a person does: with the list in front of them.
choose() {
  local door="$1" conflict="$2" keep="$3" version
  the_same_list copy
  if [ "$door" = page ]; then
    cp "$work/list" "$work/list.page"
    step conflicts "$work/list.page" "$round-$conflict"
    step settle "$conflict" "$keep"
  else
    version="$(jq .version "$work/list")"
    said="$(on copy settle "$door" "$conflict" "$keep" "$version")"
    [ "$(jq '.no' <<<"$said")" = null ] || fail "$door was refused: $said"
  fi
}

# Four doors, and each keeps mine once and theirs once.
settle_all() {
  local round="$1" is_queued="$2" number=0 door keep left=8 conflict
  for door in cli page mcp api; do
    for keep in mine theirs; do
      number=$((number + 1))
      conflict="$(number_of "$round-here-$number")"
      choose "$door" "$conflict" "$keep"
      left=$((left - 1))
      if [ "$door" != page ]; then
        is "whether $door was told that it waits" "$(jq -r '.queued // false' <<<"$said")" "$([ "$keep" = mine ] && echo "$is_queued" || echo false)"
        is "how many $door was told are left" "$(jq .conflicts <<<"$said")" "$left"
      fi
      is "how many are left" "$(sync .conflicts)" "$left"
    done
  done
}

# That the main server has each one as the person chose.
is_as_chosen() {
  local round="$1" number keys cost
  keys="$(on main all_times)"
  for number in $(seq 8); do
    cost="$(on main cost_of "${records[$((number - 1))]}")"
    if [ $((number % 2)) = 1 ]; then
      is "how often mine of $round-$number is there" "$(jq --arg key "$round-here-$number" '.[$key][0]' <<<"$keys")" 1
      is "what $round-$number costs" "$cost" "$([ "$number" = 1 ] && echo 60 || echo $((40 + number)))"
    else
      is "how often mine of $round-$number is there" "$(jq --arg key "$round-here-$number" '.[$key][0]' <<<"$keys")" null
      is "what $round-$number costs" "$cost" $((20 + number))
    fi
  done
}

# An assistant adds something and undoes it, and so does the app. Both are told the same, but for the name.
add_and_undo() {
  local where="$1" told_as="$2" door did
  for door in mcp api; do
    said="$(on copy change "$door" add_transaction "undo-$where-$door" 7)"
    is "what $door was told of a new one" "$(told)" "$told_as"
    did="$(jq -r .did <<<"$said")"
    is "how often it is here" "$(on copy titled "Bread undo-$where-$door")" 1
    said="$(on copy change "$door" undo "undone-$where-$door" 1)"
    is "what $door was told of the undo" "$(told)" "$told_as"
    did+=" $(jq -r .did <<<"$said")"
    is "how often it is here after the undo" "$(on copy titled "Bread undo-$where-$door")" 0
    echo "${did//-$door/}" >"$work/did.$door"
  done
  cmp -s "$work/did.mcp" "$work/did.api" || fail "an assistant was told: $(cat "$work/did.mcp"), and the app: $(cat "$work/did.api")"
  step undone "undo-$where-mcp"
}

the_case() {
  local conflict version door round=mind
  two
  open_page copy
  is "what the main server says of conflicts" "$(on main kanz conflicts list)" "There are no conflicts."

  add_and_undo connected saved
  tell close
  until_it_says 15 offline sync .state
  add_and_undo alone queued
  tell open
  until_it_says 60 yes is_level
  for conflict in connected-mcp connected-api alone-mcp alone-api; do
    is "how often undo-$conflict is made and undone on the main server" \
      "$(on main all_times | jq -c --arg key "$conflict" '[.["undo-" + $key][0], .["undone-" + $key][0]]')" "[1,1]"
    is "how often it is in the budget there" "$(on main titled "Bread undo-$conflict")" 0
  done
  the_same
  note "an assistant adds and undoes, connected and alone: the same as the app"

  make_conflicts connected 8
  settle_all connected false
  until_it_says 30 yes is_level
  is_as_chosen connected
  the_same
  note "connected: 4 doors kept mine and theirs, all had the same list, and both computers have what was chosen"

  make_conflicts alone 8
  tell close
  until_it_says 15 offline sync .state
  settle_all alone true
  # What was kept is in the budget here, and nobody else has it yet.
  is "how much is queued" "$(sync .queued)" 5
  tell open
  until_it_says 60 yes is_level
  is_as_chosen alone
  is "how many are set aside" "$(sync .conflicts)" 0
  the_same
  note "with the main server away: the same, and what was kept was sent once it was back"

  # Another mind: what was left out is kept after all, at another door.
  make_conflicts mind 3
  conflict="$(number_of mind-here-2)"
  choose cli "$conflict" theirs
  said="$(on copy settle mcp "$conflict" mine)"
  [ "$(jq .no <<<"$said")" = null ] || fail "it cannot be kept after all: $said"
  until_it_says 30 yes is_level
  is "what it costs" "$(on main cost_of "${records[1]}")" 42

  # Somebody is quicker: the list is an old one, and nothing is replaced unseen.
  conflict="$(number_of mind-here-3)"
  the_same_list copy
  version="$(jq .version "$work/list")"
  said="$(on main change api edit_transaction quicker 90 "${records[2]}")"
  until_it_says 20 yes is_level
  for door in "${doors[@]}"; do
    said="$(on copy settle "$door" "$conflict" mine "$version")"
    is "what $door was told with an old list" "$(jq -r .no.code <<<"$said")" stale
  done
  is "what it costs" "$(on main cost_of "${records[2]}")" 90

  # And quicker while the copy is away: it comes back into the list with what was done there.
  tell close
  until_it_says 15 offline sync .state
  choose mcp "$conflict" mine
  is "how many are left" "$(sync .conflicts)" 1
  said="$(on main change api edit_transaction quicker-still 95 "${records[2]}")"
  tell open
  until_it_says 60 yes is_level
  is "what it costs" "$(on main cost_of "${records[2]}")" 95
  the_same_list copy
  is "how many are set aside again" "$(jq '.conflicts | length' "$work/list")" 2
  jq -r --argjson id "$conflict" '.conflicts[] | select(.conflict == $id) | .theirs[].did' "$work/list" | grep -q 95 ||
    fail "it does not say what was done there: $(cat "$work/list")"
  choose page "$conflict" theirs
  choose page "$(number_of mind-here-1)" theirs
  the_same_list copy
  is "what a person reads" "$(cat "$work/list.text")" "There are no conflicts."
  the_same
  note "another mind, an old list, and somebody who was quicker: nothing was replaced unseen"
  close_page
}
