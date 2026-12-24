#!/usr/bin/env bash
# The fast tier: what CI runs as `CI passed` and what the pre-push hook runs.
set -euo pipefail

cd "$(dirname "$0")/.."

# rustup's default directory, for shells and git hooks that do not have it on PATH.
command -v cargo >/dev/null || PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"

step() {
  printf '\n==> %s\n' "$*"
  "$@"
}

step cargo fmt --all --check
step cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
step cargo test --workspace --locked
# The strict time budgets are for a release build: CI, and anyone who asks.
if [ -n "${KANZ_REQUIRE_TIME_BUDGETS:-}" ]; then
  step cargo test --workspace --locked --release --test timing -- --nocapture --test-threads 1
fi

# The page and the shell join as their issues create them.
for dir in ui desktop; do
  [ -f "$dir/package.json" ] || continue
  cd "$dir"
  [ -d node_modules ] || step npm ci
  step npm run lint
  step npm run typecheck
  step npm run test
  cd ..
done

printf '\nAll checks passed.\n'
