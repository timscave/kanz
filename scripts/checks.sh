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
failed="$logs/failed"
touch "$failed"

# A command of the part "$part".
step() {
  printf '\n==> %s\n' "$*"
  "$@" || {
    printf '%s: %s\n' "$part" "$*" >>"$failed"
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

# Is an error when the part could not go to its end.
run() {
  part=$1
  case "$part" in
    rust) rust ;;
    *) package "$part" ;;
  esac
}

# A part that ended early is named too when none of its commands was.
ended() {
  grep -q "^$1: " "$failed" || printf '%s: it did not go to its end\n' "$1" >>"$failed"
}

parts=(rust ui desktop)
if [ -n "${KANZ_REQUIRE_TIME_BUDGETS:-}" ]; then
  # The strict time budgets are for CI, and anyone who asks. One thing at a time: what runs beside a
  # measurement slows it.
  for name in "${parts[@]}"; do
    (run "$name") && continue
    ended "$name"
    # The page is built with the rules in Rust.
    [ "$name" != rust ] || break
  done
else
  pids=()
  for name in "${parts[@]}"; do
    (run "$name") >"$logs/$name" 2>&1 &
    pids+=($!)
  done
  for at in "${!parts[@]}"; do
    wait "${pids[$at]}" || ended "${parts[$at]}"
    cat "$logs/${parts[$at]}"
  done
fi

if [ -s "$failed" ]; then
  printf '\nFailed:\n'
  sed 's/^/  /' "$failed"
  exit 1
fi

printf '\nAll checks passed.\n'
