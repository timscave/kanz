# The main server saved the change, and its answer is lost
last_row() { on copy queue | tail -1; }

the_case() {
  local door
  two
  # The log still comes. It brings the change with its key.
  for door in api mcp cli; do
    on main from_now
    tell "cut-after 0 /v1/assign"
    change "answer-$door" "$door" assign
    is "what was told when the answer was lost" "$(told)" saved
    is "how often it was sent" "$(on main passed /v1/assign)" 1
    is_once "answer-$door"
    tell rules
  done
  note "only the answer lost: the log brought it, and it was sent once"

  # The log is lost too: it is late when the change is made, and then the network goes.
  for door in api mcp cli; do
    lose_the_answer_and_the_log "$door" "both-$door"
    is "the queue" "$(on copy queue | tail -1)" "both-$door sent"
    # Also when the copy was started again in between.
    if [ "$door" = cli ]; then
      on copy signal kanz KILL
      on copy serve
      until_it_says 10 offline sync .state
    fi
    on main from_now
    tell rules open
    until_it_says 45 yes is_level
    is "how often it was sent again" "$(on main passed /v1/assign)" 0
    until_it_says 5 "both-$door saved" last_row
    is_once "both-$door"
    # Whoever asks again gets the first answer.
    change "both-$door" "$door" assign
    is "what a retry was told" "$(told)" saved
    is_once "both-$door"
  done
  note "the answer and the log lost: found by its key, and not sent again"
  the_same
}
