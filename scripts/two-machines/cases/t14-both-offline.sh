# Both change the budget while there is no network, also the same things, and then meet again
the_case() {
  local shared=() one door before
  two
  for one in edited deleted; do
    change "$one" api add_transaction
    is "what was told" "$(told)" saved
    shared+=("$(jq -r .record <<<"$said")")
  done
  tell close
  until_it_says 15 offline sync .state
  before="$(on copy assigned Groceries)"

  # What fits together: each adds, and each makes something new.
  for door in "${doors[@]}"; do
    change "here-$door" "$door" assign
    is "what was told here" "$(told)" queued
    said="$(on main change "$door" assign "there-$door" 10)"
    is "what was told there" "$(told)" saved
    change "bread-$door" "$door" add_transaction
    is "what was told here" "$(told)" queued
    said="$(on main change "$door" add_transaction "other-bread-$door" 2)"
    is "what was told there" "$(told)" saved
  done
  is "what is assigned here meanwhile" "$(on copy assigned Groceries)" "$(jq -n "$before + 3")"

  # A change that uses what was made alone: it has a temporary number until the main server has it.
  change alone api add_transaction
  one="$(jq -r .record <<<"$said")"
  [ "$one" -gt 4000000000000 ] || fail "$one is no temporary number"
  said="$(on copy change mcp edit_transaction alone-edited 7 "$one")"
  is "what was told of a change of it" "$(told)" queued
  said="$(on copy change cli undo alone-undone 1)"
  is "what was told of its undo" "$(told)" queued
  said="$(on copy change api delete_transaction alone-deleted 1 "$one")"
  is "what was told of its deletion" "$(told)" queued

  # The same things on both. The amounts do not fit. The deletion is done already when it comes there.
  said="$(on main change api set_amount set-there 300)"
  said="$(on copy change api set_amount set-here 450)"
  is "what was told here" "$(told)" queued
  said="$(on main change api edit_transaction edit-there 11 "${shared[0]}")"
  said="$(on copy change mcp edit_transaction edit-here 12 "${shared[0]}")"
  is "what was told here" "$(told)" queued
  said="$(on main change api delete_transaction delete-there 1 "${shared[1]}")"
  said="$(on copy change cli delete_transaction delete-here 1 "${shared[1]}")"
  is "what was told here" "$(told)" queued

  # Nothing of it is only in the memory of the server.
  before="$(on copy queue)"
  on copy signal kanz KILL
  on copy serve
  is "the queue after a kill" "$(on copy queue)" "$before"
  is "how often a change is here" "$(on copy times here-api)" 1
  is "whether History has it as queued" "$(on copy is_marked_queued here-api)" true
  is "how much is queued" "$(sync .queued)" 13

  tell open
  until_it_says 60 yes is_level
  for door in "${doors[@]}"; do
    for one in here there bread other-bread; do is_once "$one-$door"; done
  done
  for one in alone alone-edited alone-undone alone-deleted set-there edit-there delete-there; do
    is "how often $one is there" "$(on main all_times | jq -r --arg key "$one" '.[$key][0] // 0')" 1
  done
  on copy all_rows >"$work/queue"
  for one in set-here edit-here; do
    is "what became of $one" "$(jq -c --arg key "$one" '.[$key]' "$work/queue")" '["conflict",null,"changed"]'
  done
  is "what became of delete-here" "$(jq -c '.["delete-here"]' "$work/queue")" '["saved",null,null]'
  is "how many are set aside" "$(sync .conflicts)" 2
  is "what is assigned to Fuel" "$(on copy assigned Fuel)" 300
  is "whether there is an offline.db" "$(on copy is_there_file offline.db)" no
  the_same
  note "13 changes were made alone: 10 are on both once, one had nothing left to do, and 2 are set aside"
}
