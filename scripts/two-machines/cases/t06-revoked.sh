# The access of the copy is taken away
the_case() {
  local door before
  two
  change before
  before="$(on copy last_version)"
  on main kanz devices revoke "$device" >/dev/null
  until_it_says 10 "needs_attention revoked" sync '.state + " " + .reason'
  is "what it says" "$(sync .text)" "This computer has lost its access"
  [[ "$(sync .next)" = *"kanz devices add"*"connect again"* ]] || fail "it does not say what to do: $(sync .next)"
  # Everything can still be read, at each door.
  is "a read by the app" "$(on copy api GET /v1/overview | jq .status)" 200
  is "a read by an assistant" "$(on copy mcp get_overview '{}' | jq -r '.result.isError // false')" false
  on copy kanz get-overview >/dev/null
  for door in api mcp cli; do
    change "revoked-$door" "$door" assign
    is "what a change was told" "$(told)" refused
    is "how often it is there" "$(times "revoked-$door")" "0 0"
  done
  note "refused with: $(jq -r '.why.message' <<<"$said")"
  on copy signal kanz KILL
  on copy serve
  until_it_says 10 "needs_attention revoked" sync '.state + " " + .reason'
  is "the budget here" "$(on copy last_version)" "$before"

  # What was made on the main server meanwhile comes with the next file.
  said="$(on main change api add_transaction meanwhile 1)"
  is "what the main server told" "$(told)" saved
  device="$(let_in again)"
  connect >/dev/null
  until_it_says 20 connected sync .state
  is_once meanwhile
  change after
  is "what a change was told after it" "$(told)" saved
  is_once after

  # While nobody could tell the copy: it hears of it when it is back.
  tell close
  until_it_says 15 offline sync .state
  on main kanz devices revoke "$device" >/dev/null
  tell open
  until_it_says 45 "needs_attention revoked" sync '.state + " " + .reason'
  is "a read by the app" "$(on copy api GET /v1/overview | jq .status)" 200
  let_in third >/dev/null
  connect >/dev/null
  the_same
}
