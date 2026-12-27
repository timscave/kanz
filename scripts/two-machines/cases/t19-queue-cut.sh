# The connection is cut again while the queue is being sent: the rest stays queued, in order

# How the queue has to look after a cut: what was sent is over, then one at most of which nobody knows, and the rest.
in_order() { awk '{print $2}' <<<"$1" | uniq | paste -sd' '; }

the_case() {
  local how number one there states kept many=24 made=()
  two
  tell close
  until_it_says 15 offline sync .state
  for number in $(seq "$many"); do
    change "line-$(printf %02d "$number")"
    is "what was told" "$(told)" queued
    made+=("line-$(printf %02d "$number")")
  done
  is "how much is queued" "$(sync .queued)" "$many"

  # Three ways to lose the connection. Each part of an answer comes later, so that the cut is in the middle.
  for how in close hold kill; do
    there="$(on main order_of line- | wc -l)"
    tell "wait 120" open
    # After four tries that were of no use the next one is 30 seconds later, also when some of it was sent since.
    until_it_says 60 yes some_more_than "$there"
    case "$how" in
      close | hold) tell "$how" ;;
      kill)
        on main signal kanz KILL
        ;;
    esac
    until_it_says 20 offline sync .state
    states="$(on copy queue)"
    case "$(in_order "$states")" in
      "saved queued" | "saved sent queued") ;;
      *) fail "after the cut by $how the queue is: $states" ;;
    esac
    [ "$(grep -c ' sent$' <<<"$states")" -le 1 ] || fail "more than one was on its way: $states"
    is "the order of the queue" "$(awk '{print $1}' <<<"$states" | paste -sd' ')" "${made[*]}"
    kept="$(grep -c ' queued$\| sent$' <<<"$states")"
    is "how much it says is queued" "$(sync .queued)" "$kept"
    # A new one goes to the end, behind all that waits.
    one="line-$((many + 1))"
    many=$((many + 1))
    change "$one"
    is "what was told of a new one" "$(told)" queued
    made+=("$one")
    note "cut by $how with $kept left: they are queued in their order, and a new one is behind them"
    [ "$how" != kill ] || serve_main
    # What the main server has is the beginning of it, and nothing out of its turn.
    there="$(on main order_of line- | paste -sd' ')"
    [[ "${made[*]} " = "$there "* ]] || fail "the main server has: $there"
  done
  tell rules open
  until_it_says 90 yes is_level
  is "the order on the main server" "$(on main order_of line- | paste -sd' ')" "${made[*]}"
  for one in "${made[@]}"; do is_once "$one"; done
  is "how many are set aside" "$(sync .conflicts)" 0
  the_same
}

# Three more than before, and not the whole queue.
some_more_than() { [ "$(on main order_of line- | wc -l)" -ge $(($1 + 3)) ] && echo yes; }
