# Random trouble while both are changed: cuts, silence, lost answers and kills, for MINUTES

rest() { sleep "$(($1 / 1000)).$(printf %03d $(($1 % 1000)))"; }

did() {
  printf '%s %s\n' "$(date +%T)" "$*" >>"$work/did"
  progress "$run: $*"
}

# One thing that goes wrong with the network, or with a server that is paused, and is over after a while.
trouble() {
  local long=$((RANDOM % 7000)) kind=$((RANDOM % 14)) bytes=$((RANDOM % 900)) late=$((RANDOM % 800))
  local -a of=(/v1/ /v1/copy/log /v1/copy/hello /v1/assign /v1/transactions "")
  local which="${of[$((RANDOM % 6))]}" who="$1"
  case "$kind" in
    0 | 1) did "cut"; tell cut; return ;;
    # Long enough for many changes that are made alone, on both.
    12 | 13) long=$((long * 5)); did "closed for $long ms"; tell close; rest "$long"; tell open ;;
    2) did "closed for $long ms"; tell close; rest "$long"; tell open ;;
    3) did "held for $long ms"; tell hold; rest "$long"; tell open ;;
    4) did "requests lost for $long ms: $which"; tell "lose $which"; rest "$long"; tell rules ;;
    5) did "answers of $which cut after $bytes bytes for $long ms"; tell "cut-after $bytes $which" cut; rest "$long"; tell rules ;;
    6) did "requests of $which cut after $bytes bytes for $long ms"; tell "cut-request $bytes $which"; rest "$long"; tell rules ;;
    7) did "answers of $which silent after $bytes bytes for $long ms"; tell "silent-after $bytes $which" cut; rest "$long"; tell rules cut ;;
    8 | 9) did "answers of $which $late ms late for $long ms"; tell "wait $late $which" cut; rest "$long"; tell rules ;;
    10 | 11)
      did "the server of the $who paused for $long ms"
      on "$who" signal kanz STOP
      rest "$long"
      on "$who" signal kanz CONT
      ;;
  esac
}

# It may be dead already, when the network went before anybody heard so.
kill_it() { on "$1" signal kanz KILL 2>/dev/null || true; }

start() { if [ "$1" = main ]; then serve_main; else on copy serve_again; fi; }

the_case() {
  local until round=0 number ends_at who other shared=() all
  local -a machines=(main copy)
  note "SEED=$seed MINUTES=$minutes"
  RANDOM="$seed"
  : >"$work/did"
  two
  for number in 1 2 3 4 5 6; do
    change "shared-$number" api add_transaction
    is "what was told" "$(told)" saved
    shared+=("$(jq -r .record <<<"$said")")
  done
  until=$((SECONDS + minutes * 60))
  # Every 5 minutes it all stops, and everything is compared.
  while [ "$SECONDS" -lt "$until" ]; do
    round=$((round + 1))
    ends_at=$((SECONDS + 300 < until ? SECONDS + 300 : until))
    did "round $round"
    on main begin_writing write_random "main-$round" "$((seed + round))" "${shared[@]}"
    on copy begin_writing write_random "copy-$round" "$((seed + round + 1000))" "${shared[@]}"
    while [ "$SECONDS" -lt "$ends_at" ]; do
      rest $((RANDOM % 5000))
      who="${machines[$((RANDOM % 2))]}"
      case $((RANDOM % 10)) in
        [0-5]) trouble "$who" ;;
        [6-8])
          did "the server of the $who killed"
          kill_it "$who"
          rest $((RANDOM % 6000))
          start "$who"
          ;;
        9)
          # Both, and the network is bad when they come back.
          other="${machines[$((RANDOM % 2))]}"
          did "both killed, the $other is back first"
          tell "wait $((RANDOM % 500))"
          kill_it main
          kill_it copy
          rest $((RANDOM % 4000))
          start "$other"
          rest $((RANDOM % 4000))
          start "$([ "$other" = main ] && echo copy || echo main)"
          tell rules
          ;;
      esac
    done
    both end_writing
    # A server that an assistant started was in the way of nothing, and is over with it.
    for who in main copy; do on "$who" process kanz >/dev/null || start "$who"; done
    the_same
    all_is_as_told
    all="$(jq -s length "$work/told")"
    note "round $round: $all asked for until now, $(tally "$work/told" told), $(sync .conflicts) set aside"
  done
  note "$(grep -vc round "$work/did") things went wrong: $(sed 's/^[^ ]* //; s/ms late.*/late/; s/ after.*//; s/ for .*//; s/[:,] .*//; s/ \/v1.*//; /^round/d; s/answers of.*/an answer changed/; s/requests of.*/a request cut/' "$work/did" | sort | uniq -c | sort -rn | awk '{n = $1; $1 = ""; printf "%s%s%s", sep, n, $0; sep = ", "}')"
}
