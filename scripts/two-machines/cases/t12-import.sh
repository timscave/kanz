# Lines are imported on the main server while the copy makes changes: how long each change waits

# Imports that many lines at a rate, and has the copy make one small change after the other meanwhile.
while_it_imports() {
  local name="$1" rate="$2" many="$3" added took begun behind
  on copy begin_writing write_small "$name"
  if [ "$many" = 0 ]; then
    sleep 10
    added=0 took=10000
  else
    on main begin_import "$name" "$rate" "$many"
    until_it_says 300 yes on main import_is_over
    read -r added took < <(on main how_much_was_imported "$name")
    is "how many lines were added" "$added" "$many"
  fi
  behind=$(($(on main last_version | cut -d' ' -f1) - $(on copy last_version | cut -d' ' -f1)))
  begun="$(date +%s%3N)"
  # The last change waits until the copy has everything.
  on copy end_writing
  until_it_says 120 yes is_level
  shell_on copy "cat $(folder_of copy)/runs/$run/told" | jq -c --arg name "$name-" 'select(.key | startswith($name))' >"$work/times"
  note "$name, $((added * 1000 / took)) lines a second: $(tally "$work/times" told). A change took $(
    jq -rs 'map(.ms) | sort | "\(.[length / 2 | floor]) ms in the middle and \(.[-1]) ms at most"' "$work/times"
  ). The copy was $behind versions behind at the end, and level $(($(date +%s%3N) - begun)) ms later"
}

the_case() {
  local speed slow="${SLOW_DISK:-0}"
  if [ "$slow" != 0 ]; then
    cc -shared -fPIC -O1 -o "$work/slow-disk.so" "$here/slow-disk.c" -ldl
    bring "$work/slow-disk.so" slow-disk.so
    on copy setting "KANZ_SLOW_DISK=$slow"
  fi
  two
  note "a write to the disk takes $(on main time_of_the_disk) ms on the main server and $(on copy time_of_the_disk) ms on the copy, and there $slow ms more for Kanz"
  while_it_imports calm none 0
  # Lines a second. Each runs for 20 seconds.
  for speed in 2 5 10 15 20 40; do while_it_imports "speed-$speed" "$speed/s" $((speed * 20)); done
  while_it_imports fast none 2000
  the_same
  all_is_as_told
}
