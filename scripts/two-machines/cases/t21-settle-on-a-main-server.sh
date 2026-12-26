# Conflicts are settled on a main server: a copy that left with its conflicts
the_case() {
  local number=0 door keep conflict version before
  two
  make_conflicts left 8
  the_same_list copy
  jq -S 'del(.version)' "$work/list" >"$work/before"
  before="$(on main last_version)"
  on copy kanz disconnect --json >"$work/left" || fail "it cannot leave: $(cat "$work/left")"
  is "what it is" "$(sync .role)" main
  the_same_list copy
  jq -S 'del(.version)' "$work/list" >"$work/after"
  cmp -s "$work/before" "$work/after" || note "the list says something else now: $(diff "$work/before" "$work/after" | head -c 800)"
  open_page copy
  for door in cli page mcp api; do
    for keep in mine theirs; do
      number=$((number + 1))
      conflict="$(number_of "left-here-$number")"
      the_same_list copy
      if [ "$door" = page ]; then
        cp "$work/list" "$work/list.page"
        step conflicts "$work/list.page" "main-$conflict"
        step settle "$conflict" "$keep"
      else
        version="$(jq .version "$work/list")"
        said="$(on copy settle "$door" "$conflict" "$keep" "$version")"
        [ "$(jq .no <<<"$said")" = null ] || fail "$door was refused: $said"
        is "whether $door was told that it waits" "$(jq -r '.queued // false' <<<"$said")" false
      fi
      is "how many are left" "$(sync .conflicts)" $((8 - number))
      # It is made here at once.
      is "what it costs" "$(on copy cost_of "${records[$((number - 1))]}")" \
        "$(if [ "$number" = 1 ]; then echo 60; elif [ "$keep" = mine ]; then echo $((40 + number)); else echo $((20 + number)); fi)"
    done
  done
  close_page
  is "whether the books add up" "$(on copy kanz check --json | jq .fine)" true
  is "the budget of the other main server" "$(on main last_version)" "$before"
  note "a main server settled 8 at 4 doors, and the other one heard nothing of it"
}
