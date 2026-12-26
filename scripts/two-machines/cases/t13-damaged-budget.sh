# The kanz.db of the copy is damaged, or removed, while its server runs
the_case() {
  local door many
  two
  change first
  # Nothing is going on, and nobody starts anything.
  on main from_now
  on copy spoil kanz.db
  until_it_says 20 1 on main passed /v1/copy/file
  until_it_says 30 yes is_level
  is_once first
  is "how many damaged files are kept" "$(on copy spoilt_ones)" 1
  the_same
  note "noticed and downloaded again with no new start"

  # A change meets it. A copy asks for the file by itself once a day, and again after a start.
  many=1
  for door in api mcp cli; do
    on copy signal kanz TERM
    on copy serve
    until_it_says 20 yes is_level
    on copy spoil kanz.db
    change "meets-$door" "$door" assign
    is "what a change at the door $door was told" "$(told)" saved
    until_it_says 30 yes is_level
    is_once "meets-$door"
    many=$((many + 1))
    is "how many damaged files are kept" "$(on copy spoilt_ones)" "$many"
  done
  note "a change that met it waited, and was made once"

  # With a change on its way, and no main server to ask.
  on copy signal kanz TERM
  on copy serve
  until_it_says 20 yes is_level
  tell "lose /v1/assign"
  change waits "" assign
  is "what was told" "$(told)" queued
  tell close rules
  until_it_says 15 offline sync .state
  # The file that is served now is another one, and it is made again of the budget and the queue.
  is "whether there is an offline.db" "$(on copy is_there_file offline.db)" yes
  on copy spoil offline.db
  change waits-too "" add_transaction
  is "what was told with a damaged offline.db" "$(told)" queued
  is "how often both are here" "$(on copy times waits) $(on copy times waits-too)" "1 1"
  on copy spoil kanz.db
  tell open
  until_it_says 60 yes is_level
  is_once waits
  is_once waits-too
  is "whether there is an offline.db" "$(on copy is_there_file offline.db)" no
  the_same

  on copy signal kanz TERM
  on copy serve
  until_it_says 20 yes is_level
  on copy lose kanz.db
  until_it_says 60 yes is_level
  is_once waits
  change after
  is "what was told after it" "$(told)" saved
  is_once after
  the_same
}
