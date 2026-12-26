#!/usr/bin/env bash
# The fast tier: what CI runs as `CI passed` and what the pre-push hook runs.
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

rust() {
  step cargo fmt --all --check || true
  step cargo clippy --workspace --all-targets --all-features --locked -- -D warnings || true
  # Code that does not compile has nothing to run.
  step cargo test --workspace --locked --no-run || return
  step cargo test --workspace --locked --no-fail-fast || true
  if [ -n "${KANZ_REQUIRE_TIME_BUDGETS:-}" ]; then
    step cargo test --workspace --locked --release --no-fail-fast --test timing -- \
      --nocapture --test-threads 1 || true
  fi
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
    rust) rust || return 2 ;;
    *) package "$part" || return 2 ;;
  esac
  [ -z "$broken" ]
}

parts=(rust ui desktop)
bad=()
if [ -n "${KANZ_REQUIRE_TIME_BUDGETS:-}" ]; then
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
