# Two versions of Kanz with changes that wait: the copy is updated first, then the main server

updated_first=copy

# Has the newer version on this machine from now on.
update() {
  on "$1" signal kanz TERM
  on "$1" setting KANZ_PROGRAM=kanz
  if [ "$1" = main ]; then serve_main; else on copy serve; fi
}

the_case() {
  local one state
  [ -n "${OLDER:-}" ] || skip "OLDER does not say where the older kanz is"
  bring "$OLDER/kanz" kanz-older
  note "$(sha256sum "$OLDER/kanz" | cut -c1-12) is the older one, $(sha256sum "$binaries/kanz" | cut -c1-12) the newer"
  both setting KANZ_PROGRAM=kanz-older
  two
  change before
  is "what was told" "$(told)" saved
  # One is on its way, so an older version that cannot work alone keeps it too.
  tell "lose /v1/assign"
  change waits "" assign
  is "what was told" "$(told)" queued
  tell close rules

  update "$updated_first"
  tell open
  # With one data format they go on at once. With two each says which computer is behind, and waits.
  sleep 5
  state="$(sync '.state + " " + (.reason // "")')"
  note "with the $updated_first updated the copy is: $state"
  case "$state" in
    "connected "*) is "how much is queued" "$(sync .queued)" 0 ;;
    "needs_attention other_format") is "how much is queued" "$(sync .queued)" 1 ;;
    *) fail "nobody expects that: $(sync .)" ;;
  esac
  change between "" add_transaction
  is_one_of "what was told between the two updates" "$(told)" saved queued
  said="$(on main change api add_transaction there 1)"
  is "what the main server told" "$(told)" saved

  update "$([ "$updated_first" = copy ] && echo main || echo copy)"
  until_it_says 60 yes is_level
  for one in before waits between there; do is_once "$one"; done
  change after
  is "what was told after it" "$(told)" saved
  the_same
}
