#!/usr/bin/env bash
# The fast tier: what the pre-push hook runs, and what CI runs in parts for `CI passed`.
#
#   scripts/checks.sh                    all of it
#   scripts/checks.sh <part> [part...]   only these, one after the other
#
# The parts are `lint` (format and lint of the Rust code), the Rust tests as `kanz`, `commands`, `api`,
# `follow` and `crates`, then `times` (the time budgets in a release build), `ui` and `desktop`.
# KANZ_REQUIRE_TIME_BUDGETS=1 asks for the strict time budgets.
#
# What fails does not keep the rest from its turn, and the last lines name all of it.
set -euo pipefail

cd "$(dirname "$0")/.."

# rustup's default directory, for shells and git hooks that do not have it on PATH.
command -v cargo >/dev/null || PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"

logs=$(mktemp -d)
trap 'rm -rf "$logs"' EXIT
# The names of what failed, for the last lines. A full disk can lose them, so whether something failed is
# never read from here: the status of each part says it.
failed="$logs/failed"

# A command of the part "$part".
step() {
  printf '\n==> %s\n' "$*"
  "$@" || {
    broken=1
    printf '%s: %s\n' "$part" "$*" >>"$failed" || true
    return 1
  }
}

lint() {
  step cargo fmt --all --check || true
  step cargo clippy --workspace --all-targets --all-features --locked -- -D warnings || true
}

# The Rust tests that the arguments of cargo choose.
tests() {
  # Code that does not compile has nothing to run.
  step cargo test --locked "$@" --no-run || return
  step cargo test --locked "$@" --no-fail-fast || true
}

rust() {
  lint
  tests --workspace
}

# The tests of kanz-api but for `follow`, which takes as long as all the others. They are found as cargo
# finds them, so a new file is never left out.
api() {
  local file name chosen=(--lib --bins --examples)
  for file in crates/kanz-api/tests/*.rs crates/kanz-api/tests/*/main.rs; do
    name=${file#crates/kanz-api/tests/}
    name=${name%/main.rs}
    name=${name%.rs}
    [ "$name" = follow ] || chosen+=(--test "$name")
  done
  tests --package kanz-api "${chosen[@]}" || return
  # cargo does not take these together with chosen tests.
  step cargo test --locked --package kanz-api --doc || true
}

times() {
  step cargo test --workspace --locked --release --no-fail-fast --test timing -- \
    --nocapture --test-threads 1 || true
}

# The page or the shell.
package() {
  cd "$1" || return
  [ -d node_modules ] || step npm ci || return
  step npm run lint || true
  step npm run typecheck || true
  step npm run test || true
}

# Ends with 1 when something failed, and with 2 when the part could not go to its end.
run() {
  part=$1
  broken=
  case "$part" in
    rust | lint | api | times) "$part" || return 2 ;;
    kanz) tests --package kanz || return 2 ;;
    commands) tests --package kanz-commands || return 2 ;;
    follow) tests --package kanz-api --test follow || return 2 ;;
    # Every crate that has no part of its own.
    crates)
      tests --workspace --exclude kanz --exclude kanz-commands --exclude kanz-api || return 2
      ;;
    ui | desktop) package "$part" || return 2 ;;
  esac
  [ -z "$broken" ]
}

for name in "$@"; do
  case "$name" in
    lint | kanz | commands | api | follow | crates | times | ui | desktop) ;;
    *)
      echo "There is no part '$name'. The first lines of scripts/checks.sh name them all." >&2
      exit 2
      ;;
  esac
done

parts=("$@")
bad=()
if [ $# -gt 0 ] || [ -n "${KANZ_REQUIRE_TIME_BUDGETS:-}" ]; then
  [ $# -gt 0 ] || parts=(rust times ui desktop)
  # The strict time budgets are for CI, and anyone who asks. One thing at a time: what runs beside a
  # measurement slows it.
  for name in "${parts[@]}"; do
    status=0
    (run "$name") || status=$?
    [ "$status" -eq 0 ] || bad+=("$name")
    # The page is built with the rules in Rust, so it needs Rust that compiles.
    [ "$name$status" != rust2 ] || break
  done
else
  parts=(rust ui desktop)
  pids=()
  for name in "${parts[@]}"; do
    (run "$name") >"$logs/$name" 2>&1 &
    pids+=($!)
  done
  for at in "${!parts[@]}"; do
    wait "${pids[$at]}" || bad+=("${parts[$at]}")
    cat "$logs/${parts[$at]}"
  done
fi

if [ ${#bad[@]} -gt 0 ]; then
  printf '\nFailed:\n'
  for name in "${bad[@]}"; do
    grep -s "^$name: " "$failed" || printf '%s: its output above says what\n' "$name"
  done
  exit 1
fi

printf '\nAll checks passed.\n'
