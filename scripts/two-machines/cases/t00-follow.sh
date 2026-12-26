# Nothing goes wrong: each door on the copy, and changes on the main server
the_case() {
  local number
  two
  for number in 1 2 3 4 5 6 7 8 9; do
    change "calm-$number"
    is "what $(jq -r '.door + " " + .name' <<<"$said") was told" "$(told)" saved
    is_once "calm-$number"
  done
  for number in 1 2 3; do
    said="$(on main change "${doors[$((number - 1))]}" "${names[$((number - 1))]}" "there-$number" 1)"
    is "what the main server told" "$(told)" saved
  done
  the_same
}
