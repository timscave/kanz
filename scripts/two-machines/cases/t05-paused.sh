# A server is paused, and no connection is closed
the_case() {
  local at noticed door
  two
  for door in api mcp cli; do
    at="$(on copy now_ms)"
    on main signal kanz STOP
    until_it_says 15 offline sync .state
    noticed="$(on copy when_it_was offline "$at")"
    note "the main server was paused: noticed after $((noticed - at)) ms"
    [ $((noticed - at)) -ge 1500 ] && [ $((noticed - at)) -le 6000 ] || fail "this is not about 3 seconds"
    change "while-$door" "$door" assign
    is "what was told meanwhile" "$(told)" queued
    is "whether History has it as queued" "$(on copy is_marked_queued "while-$door")" true
    on main signal kanz CONT
    until_it_says 45 yes is_level
    is_once "while-$door"
    is "whether History has it as queued" "$(on copy is_marked_queued "while-$door")" false
  done

  # With a change on its way.
  for door in api mcp cli; do
    on main signal kanz STOP
    change "way-$door" "$door" assign
    is "what was told of a change on its way" "$(told)" queued
    note "a change at the door $door was told to be queued after $(jq .ms <<<"$said") ms"
    on main signal kanz CONT
    until_it_says 45 yes is_level
    is_once "way-$door"
  done

  # The network alone, which holds what both say.
  tell hold
  until_it_says 15 offline sync .state
  tell open
  until_it_says 45 yes is_level

  # And the copy itself, for longer than the main server waits for anything.
  on copy signal kanz STOP
  said="$(on main change api assign there 1)"
  is "what the main server told while the copy was paused" "$(told)" saved
  sleep 8
  on copy signal kanz CONT
  until_it_says 20 yes is_level
  is_once there
  the_same
}
