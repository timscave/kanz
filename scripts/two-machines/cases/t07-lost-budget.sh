# The copy loses its kanz.db, with nothing queued and with a change on its way
the_case() {
  two
  change first
  on copy signal kanz TERM
  on copy lose kanz.db
  on copy serve
  until_it_says 30 yes is_level
  is_once first
  the_same

  # A change that is sent and not saved.
  tell "lose /v1/assign"
  change waits "" assign
  is "what was told" "$(told)" queued
  on copy signal kanz KILL
  on copy lose kanz.db
  tell close rules
  on copy serve
  # Without the main server there is nothing to show, and it says so.
  until_it_says 10 offline sync .state
  is "a read without a budget" "$(on copy api GET /v1/overview | jq -c '[.status, .body.code]')" '[503,"no_budget"]'
  is "how much is queued" "$(sync .queued)" 1
  # The network goes again in the middle of the download.
  tell "silent-after 20000 /v1/copy/file" open
  until_it_says 45 syncing sync .state
  until_it_says 15 offline sync .state
  is "a read without a budget" "$(on copy api GET /v1/overview | jq -c '[.status, .body.code]')" '[503,"no_budget"]'
  tell rules
  until_it_says 45 yes is_level
  is_once waits
  the_same
}
