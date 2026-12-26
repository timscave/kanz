# A backup is restored on the main server, for a copy that is no further and for one that is
the_case() {
  local backup
  two
  restore() {
    on main signal kanz TERM
    on main kanz backups restore "$1" --json >"$work/restored" || fail "not restored: $(cat "$work/restored")"
    serve_main
  }
  change kept
  is "what was told" "$(told)" saved
  backup="$(on main keep_backup)"

  restore "$backup"
  until_it_says 45 yes is_level
  is_once kept
  the_same
  note "a copy that is no further than the backup goes on by itself"

  # The main server saved a change, nobody heard of it, and the backup takes it away. The copy sends it again.
  lose_the_answer_and_the_log api unheard
  restore "$backup"
  is "how often it is there after the backup" "$(on main times unheard)" 0
  tell rules open
  until_it_says 45 yes is_level
  is_once unheard
  the_same
  note "a change that the backup took away before the copy heard of it is made again, once"

  # This one is on the copy, and the backup does not have it.
  change gone
  is "what was told" "$(told)" saved
  is_once gone
  restore "$backup"
  until_it_says 45 "needs_attention replaced" sync '.state + " " + .reason'
  is "what it says" "$(sync .text)" "The main server has changed"
  is "how often it is there and here" "$(times gone)" "0 1"
  change waits "" add_transaction
  is "what a change was told" "$(told)" queued
  # It is asked before what only this computer has goes.
  let_in new >/dev/null
  if connect >"$work/connected" 2>&1; then fail "nobody was asked: $(cat "$work/connected")"; fi
  is "how often it is there and here" "$(times gone)" "0 1"
  connect --replace >"$work/connected"
  [ "$(jq -r '.kept // ""' "$work/connected")" != "" ] || fail "the budget that was here is not kept"
  until_it_says 30 yes is_level
  is "how often it is there and here" "$(times gone)" "0 0"
  # R44: what was queued stays queued, and comes after the backup.
  is_once waits
  change after
  is "what a change was told after it" "$(told)" saved
  is_once after
  the_same
}
