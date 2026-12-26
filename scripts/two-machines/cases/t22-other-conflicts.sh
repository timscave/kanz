# Conflicts that cannot be kept as they are: deleted there, a name that is taken, and what nobody can make again

# That a conflict can only be left out now, at every door, and that an assistant hears why.
cannot_be_kept() {
  local conflict="$1" one
  one="$(jq -c --argjson id "$conflict" '.conflicts[] | select(.conflict == $id)' "$work/list")"
  is "the choices" "$(jq -c .choices <<<"$one")" '["theirs"]'
  said="$(on copy settle mcp "$conflict" mine "$(jq .version "$work/list")")"
  is "what an assistant hears that keeps mine" "$(jq -r '.no.message' <<<"$said")" "$(jq -r .message <<<"$one")"
  note "$2: $(jq -r '.short + ". " + .message + " " + .next' <<<"$one")"
}

in_the_page() {
  the_same_list copy
  cp "$work/list" "$work/list.page"
  step conflicts "$work/list.page" "$1"
}

the_case() {
  local number records=() backup
  two
  open_page copy
  for number in 1 2; do
    change "gone-$number" api add_transaction
    records+=("$(jq -r .record <<<"$said")")
  done
  until_it_says 20 yes is_level
  backup="$(on main keep_backup)"
  tell close
  until_it_says 15 offline sync .state
  for number in 1 2; do
    said="$(on main change api delete_transaction "gone-there-$number" 1 "${records[$((number - 1))]}")"
    is "what was told there" "$(told)" saved
    said="$(on copy change mcp edit_transaction "gone-here-$number" $((40 + number)) "${records[$((number - 1))]}")"
    is "what was told here" "$(told)" queued
    said="$(on main change api add_account "name-there-$number" "$number")"
    is "what was told there" "$(told)" saved
    said="$(on copy change mcp add_account "name-here-$number" "$number")"
    is "what was told here" "$(told)" queued
  done
  tell open
  until_it_says 60 yes is_level
  in_the_page cannot
  is "how many there are" "$(jq '.conflicts | length' "$work/list")" 4
  cannot_be_kept "$(number_of gone-here-1)" "deleted there"
  cannot_be_kept "$(number_of name-here-1)" "a name that is taken"
  step settle "$(number_of gone-here-2)" theirs
  the_same_list copy
  said="$(on copy settle mcp "$(number_of name-here-2)" theirs "$(jq .version "$work/list")")"
  is "how many an assistant left" "$(jq .conflicts <<<"$said")" 2

  # What was in the way goes, and the choice is there again.
  said="$(on main change api restore_transaction back 1 "${records[0]}")"
  is "what was told there" "$(told)" saved
  said="$(on main change api rename_account other-name 1)"
  is "what was told there" "$(told)" saved
  until_it_says 20 yes is_level
  in_the_page again
  is "the choices" "$(jq -c '[.conflicts[].choices] | unique' "$work/list")" '[["mine","theirs"]]'
  said="$(on copy settle mcp "$(number_of gone-here-1)" mine "$(jq .version "$work/list")")"
  [ "$(jq .no <<<"$said")" = null ] || fail "it was refused: $said"
  in_the_page last
  step settle "$(number_of name-here-1)" mine
  until_it_says 30 yes is_level
  is "what it costs" "$(on main cost_of "${records[0]}")" 41
  is_once gone-here-1
  is_once name-here-1
  the_same

  # A backup takes the main server back, and what waited can mean something else there.
  tell close
  until_it_says 15 offline sync .state
  for number in 1 2; do
    said="$(on copy change mcp edit_transaction "lost-$number" $((50 + number)) "${records[$((number - 1))]}")"
    [ "$number" = 1 ] || said="$(on copy change mcp add_transaction "lost-$number" 52)"
    is "what was told here" "$(told)" queued
  done
  on main signal kanz TERM
  on main kanz backups restore "$backup" --json >"$work/restored"
  serve_main
  tell open
  until_it_says 45 "needs_attention replaced" sync '.state + " " + .reason'
  connect --replace >"$work/connected"
  until_it_says 30 yes is_level
  in_the_page lost
  is "how many there are" "$(jq '.conflicts | length' "$work/list")" 2
  cannot_be_kept "$(number_of lost-1)" "nobody can make it again"
  step settle "$(number_of lost-1)" theirs
  the_same_list copy
  said="$(on copy settle mcp "$(number_of lost-2)" theirs)"
  is "how many an assistant left" "$(jq .conflicts <<<"$said")" 0
  close_page
  the_same
}
