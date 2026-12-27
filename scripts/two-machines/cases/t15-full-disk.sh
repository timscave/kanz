# The disk of the copy is full, and then the one of the main server

# The real disk of the computer is left alone. A library is loaded before the C library of our servers and
# answers "no space left" in the data folder of the run, for as long as the case says so.
faults="${FAULTS:-crates/kanz/tests/files/faults.c}"

the_case() {
  local door
  grep -q KANZ_FAULT_FULL_WHILE "$faults" || skip "$faults cannot fill a disk for a while"
  cc -shared -fPIC -O1 -o "$work/faults.so" "$faults" -ldl
  bring "$work/faults.so" faults.so
  both setting KANZ_FAULTS=faults.so
  two

  # Connected: nothing is changed anywhere, and whoever asked hears why.
  change room
  on copy disk full
  for door in "${doors[@]}"; do
    change "full-$door" "$door" assign
    is "what was told on a full disk" "$(told)" refused
    # The words differ: an assistant that connects for the first time finds the disk full before its change.
    [[ "$(jq -r .why.message <<<"$said")" = "The disk of "*" is full"* ]] || fail "it says: $said"
    is "how often it is on the main server" "$(on main times "full-$door")" 0
  done
  is "what it says" "$(sync .text)" "The disk of this computer is full"
  is "a read by the app" "$(on copy api GET /v1/overview | jq .status)" 200
  on copy disk room
  until_it_says 60 yes is_level
  the_same

  # Alone: what was queued before stays, a new one is refused, and it goes on once there is room.
  tell close
  until_it_says 15 offline sync .state
  change alone
  is "what was told" "$(told)" queued
  on copy disk full
  change alone-full "" assign
  is "what was told on a full disk" "$(told)" refused
  is "how much is queued" "$(sync .queued)" 1
  on copy signal kanz KILL
  on copy disk room
  on copy serve
  is "how much is queued after a kill" "$(sync .queued)" 1
  change alone-room "" assign
  is "what was told with room again" "$(told)" queued
  tell open
  until_it_says 60 yes is_level
  is_once alone
  is_once alone-room
  is "how often the refused one is there" "$(times alone-full)" "0 0"
  the_same

  # The main server has no room: the change waits here, and it is in the figures.
  on main disk full
  change there "" assign
  is "what was told" "$(told)" queued
  is "what it says" "$(sync .text)" "The disk of the main server is full"
  is "how often it is there and here" "$(times there)" "0 1"
  on main disk room
  until_it_says 60 yes is_level
  is_once there
  the_same
}
