# The server of the copy is killed at many moments of a change

not_over() { on copy queue | grep -vc ' saved$' || true; }

the_case() {
  local number key door name wait one first
  two
  : >"$work/kills"
  change before
  # R12: the caller is answered first, and the row says so up to two seconds later.
  until_it_says 5 "before saved" on copy queue
  first="$(on copy queue)"
  for number in $(seq "$kills"); do
    key="kill-$number"
    door="${doors[$((number % 3))]}" name="${names[$((number / 3 % 3))]}"
    # The first half on the network as it is. In the second each part of an answer comes later, so more
    # of the kills are while the change is on its way.
    [ "$number" != $((kills / 2 + 1)) ] || tell "wait 60"
    wait=$((RANDOM % 160))
    # A program that is started for one change takes longer to begin.
    [ "$door" = api ] || wait=$((RANDOM % 260))
    one="$(on copy kill_in "$wait" "$door" "$name" "$key")"
    printf '%s\n' "$one" >>"$work/kills"
    # The queue has this change or it does not, and nothing else is another one.
    is "how many are queued after the kill of $key" \
      "$(jq '.after - .before' <<<"$one")" "$(jq 'if .row == "none" then 0 else 1 end' <<<"$one")"
    on copy serve
    until_it_says 30 yes is_level
    if [ "$(jq -r .row <<<"$one")" = none ]; then
      # Nobody was told that it was made.
      is "what was told about $key" "$(jq -r '.told | IN("nothing", "refused")' <<<"$one")" true
      is "how often $key is there" "$(times "$key")" "0 0"
    else
      is_once "$key"
    fi
    said="$(on copy change "$door" "$name" "$key" 1)"
    is "what a retry of $key was told" "$(told)" saved
    is_once "$key"
  done
  tell rules
  is "the rows that were there before" "$(on copy queue | head -1)" "$first"
  until_it_says 5 0 not_over
  the_same
  note "killed $kills times. The change on the disk then: $(tally "$work/kills" row)"
}
