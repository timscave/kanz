# The two are in time zones a day apart, also at the end of a month, and then one clock is wrong

# Starts both with these settings: a time zone, or another day for the program. No clock is changed.
with() {
  # A setting has no space in it, and there may be two.
  # shellcheck disable=SC2086
  if [ -z "${is_begun:-}" ]; then
    on main setting $1
    on copy setting $2
    two
    is_begun=yes
  else
    both signal kanz TERM
    on main setting $1
    on copy setting $2
    serve_main
    on copy serve
    until_it_says 30 yes is_level
  fi
  here="$(on copy today)" there="$(on main today)"
  [ "$here" != "$there" ] || fail "it is $here on both"
}

# Makes a change of a day and one of a month on the copy at each door, and says which day they have to get.
get_the_day() {
  local day="$1" about="$2" number
  for number in 0 1 2; do
    change "day-$about-$number" "${doors[$number]}" add_transaction
    is "what was told" "$(told)" saved
    is_once "day-$about-$number"
    is "the day, the month and the day of day-$about-$number" "$(on main made "day-$about-$number")" "$day ${day%-*} $day"
    change "month-$about-$number" "${doors[$number]}" assign
    is "what was told" "$(told)" saved
    is "the day and the month of month-$about-$number" "$(on main made "month-$about-$number")" "$day ${day%-*}"
    said="$(on main change "${doors[$number]}" add_transaction "there-$about-$number" 1)"
    is "what the main server told" "$(told)" saved
  done
  the_same
  note "$about: $there on the main server, $here on the copy, and a change there has $day"
}

the_case() {
  # The names have their sign the other way round: the first is 12 hours behind, the second 12 ahead.
  local west=TZ=Etc/GMT+12 east=TZ=Etc/GMT-12
  clocks=two
  with "$west" "$east"
  get_the_day "$here" east
  with "$east" "$west"
  get_the_day "$here" west
  # One moment, in two months.
  with "$west KANZ_TODAY=2026-12-31" "$east KANZ_TODAY=2027-01-01"
  get_the_day "$here" new-month-here
  with "$east KANZ_TODAY=2027-01-01" "$west KANZ_TODAY=2026-12-31"
  get_the_day "$here" new-month-there

  # R19: a clock that is before the last version, and one that is more than two days ahead.
  with "KANZ_TODAY=2027-01-10" "KANZ_TODAY=2027-01-05"
  said="$(on main change api assign clock 1)"
  is "what the main server told" "$(told)" saved
  until_it_says 20 yes is_level
  get_the_day "$there" clock-behind
  with "KANZ_TODAY=2027-01-10" "KANZ_TODAY=2027-01-20"
  get_the_day "$there" clock-ahead
}
