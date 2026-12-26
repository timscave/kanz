# The page in a browser on the copy, while the main server is off and after it is back

# The page of the server itself, in the Chromium of this computer. The copy may be another one: then its
# address on 127.0.0.1 is reached through ssh.
the_case() {
  local url page number pictures
  [ -d ui/node_modules/playwright-core ] || skip "ui/node_modules is not there: npm ci --prefix ui"
  pictures="$HOME/$folder/pictures/$run"
  mkdir -p "$pictures"
  two
  url="$(on copy where_it_is | jq -r .url)"
  on copy where_it_is >"$work/server.json"
  if ! curl -sf -m 5 "$url/" 2>/dev/null | grep -q '/assets/' && [ "$(name_of copy)" = here ]; then
    skip "this kanz has no page in it: npm run build --prefix ui, and then build it"
  fi
  if [ "$(name_of copy)" != here ]; then
    ssh -O forward -o ControlPath="$work/copy.ssh" -L "${url##*:}:127.0.0.1:${url##*:}" "$(name_of copy)"
  fi

  mkfifo "$work/page.in"
  node scripts/two-machines/page.mjs "$work/server.json" "$pictures" <>"$work/page.in" >"$work/page.out" 2>&1 &
  page=$!
  number=0
  # One step in the page, and what it found.
  step() {
    number=$((number + 1))
    echo "$1" >"$work/page.in"
    until_it_says 40 "$number" grep -c '^\(done\|WRONG\)' "$work/page.out"
    ! grep '^WRONG' "$work/page.out" || fail "$(cat "$work/page.out")"
  }
  step connected
  on main signal kanz TERM
  until_it_says 20 offline sync .state
  step offline
  step change
  is "how much is queued" "$(sync .queued)" 1
  # The main server is off, so nobody asks it.
  is "how often it is here" "$(on copy titled "From the page")" 1
  step look-offline
  serve_main
  until_it_says 60 yes is_level
  step look-back
  is "how often it is there and here" "$(times_named "From the page")" "1 1"
  echo end >"$work/page.in"
  wait "$page"
  the_same
  note "the pictures are in $folder/pictures/$run: somebody has to look at them"
}

# How often a transaction with this title is on both.
times_named() { echo "$(on main titled "$1") $(on copy titled "$1")"; }
