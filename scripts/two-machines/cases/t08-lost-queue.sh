# The copy loses its queue.db, and is connected again
the_case() {
  two
  change first
  tell "lose /v1/assign"
  change waits "" assign
  is "what was told" "$(told)" queued
  on copy signal kanz KILL
  on copy lose queue.db
  tell rules
  on copy serve
  # It knows of no main server any more, and has the budget as it was.
  is "what it is" "$(sync .role)" main
  is "how often the first is on both" "$(times first)" "1 1"
  # What was not sent is lost, as docs/architecture/sync.md says.
  is "how often the one that waited is on both" "$(times waits)" "0 0"
  let_in new >/dev/null
  connect >/dev/null
  until_it_says 30 yes is_level
  is_once first
  change after
  is "what a change was told after it" "$(told)" saved
  is_once after
  the_same
}
