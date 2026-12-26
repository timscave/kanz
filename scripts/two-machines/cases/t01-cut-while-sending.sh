# The connection is cut while a change is being sent
the_case() {
  local door bytes number path
  two
  # In the first line, in the headers, in the body. The copy sends it again within 3 seconds.
  for door in api mcp cli; do
    for bytes in 10 150 400; do
      on main from_now
      tell "once cut-request $bytes /v1/assign"
      change "cut-$door-$bytes" "$door" assign
      is "what was told after a cut at byte $bytes" "$(told)" saved
      is_once "cut-$door-$bytes"
      [ "$(on main passed /v1/assign)" -ge 2 ] || fail "the change was not cut"
      tell rules
    done
  done
  note "cut at 3 places at 3 doors: sent again, and saved once"

  # Every time, until nobody waits any more.
  for door in api mcp cli; do
    tell "cut-request 200 /v1/assign"
    change "always-$door" "$door" assign
    is "what was told when it was always cut" "$(told)" queued
    is "how much is queued" "$(sync .queued)" 1
    is "how often it is there" "$(on main times "always-$door")" 0
    tell close rules
    until_it_says 10 offline sync .state
    is "the queue" "$(on copy queue | tail -1)" "always-$door sent"
    change "later-$door" "$door" assign
    is "what a new change is told meanwhile" "$(told)" queued
    is "how much is queued" "$(sync .queued)" 2
    tell open
    until_it_says 45 yes is_level
    is_once "always-$door"
    is_once "later-$door"
  done
  note "always cut: told to be queued, a new one queued behind it, and both saved once later"

  # At any moment, while each part of an answer takes 40 ms longer.
  tell "wait 40"
  : >"$work/any"
  for number in $(seq 12); do
    # In the background, so what it was told comes by a file.
    on copy change "${doors[$((number % 3))]}" "${names[$((number / 3 % 3))]}" "any-$number" 1 >>"$work/any" &
    sleep "0.$(printf %03d $((RANDOM % 400)))"
    tell cut
    wait $!
  done
  tell rules
  the_same
  while read -r said; do is_as_told "$said"; done <"$work/any"
  note "cut at 12 moments of a change: $(tally "$work/any" told), and each is there as it was told"
}
