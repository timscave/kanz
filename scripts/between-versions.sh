#!/usr/bin/env bash
# Two computers with two versions of Kanz: an older one and this one. A change waits on a copy while both
# are updated, one after the other (R36 and R38 in docs/architecture/sync.md).
#
#   scripts/between-versions.sh          builds the older version and runs the test
#   scripts/between-versions.sh which    the commit of the older version, and nothing when there is none
#
# The older version is the last release that has a queue. While there is none it is KANZ_BASE, which is
# develop before the pull request in CI, or where this branch left develop.
set -euo pipefail
cd "$(dirname "$0")/.."

command -v cargo >/dev/null || PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"

# Whether a version can sync and keep what waits. The migration never goes away.
has_a_queue() {
  git cat-file -e "$1:crates/kanz-store/migrations/queue/0003_queue.sql" 2>/dev/null
}

# Whether the first version is this one or an earlier one.
is_not_later() {
  [ "$(printf '%s\n%s\n' "$1" "$2" | sort --version-sort | head -n 1)" = "$1" ]
}

older() {
  local here tag base
  here=$(sed -n '0,/^version = /s/^version = "\(.*\)"/\1/p' Cargo.toml)
  while read -r tag; do
    # A pre-release was for trying.
    [[ $tag == *-* ]] && continue
    is_not_later "${tag#v}" "$here" || continue
    has_a_queue "$tag" || break
    git rev-parse "$tag^{commit}"
    return
  done < <(git tag --list 'v*' --sort=-version:refname)
  base=${KANZ_BASE:-$(git merge-base HEAD origin/develop)}
  # The first push of a branch has no commit before it.
  [[ $base =~ ^0+$ ]] && base=HEAD^
  if ! git cat-file -e "$base^{commit}" 2>/dev/null; then
    echo "The older version $base is not in this clone. Fetch it, or give another one in KANZ_BASE." >&2
    return 1
  fi
  if has_a_queue "$base"; then
    git rev-parse "$base^{commit}"
  fi
}

commit=$(older)
if [ "${1:-}" = which ]; then
  echo "$commit"
  exit
fi
if [ -z "$commit" ]; then
  echo "No version before this one can sync, so there is nothing to compare with."
  exit
fi

place=$PWD/target/between-versions/$commit
if [ ! -x "$place/kanz" ]; then
  echo "==> Building Kanz as it was at $commit"
  mkdir -p target
  source=$(mktemp -d "$PWD/target/between-versions.XXXXXX")
  trap 'rm -rf "$source"' EXIT
  mkdir "$source/code"
  git archive "$commit" | tar -x -C "$source/code"
  # It has a folder of its own for all that is built. In one folder cargo takes a crate of the older
  # version for the one of now: both have the same name, and the one that was built last is newer than
  # the files of the other.
  (cd "$source/code" &&
    CARGO_BUILD_BUILD_DIR="$source/target" CARGO_TARGET_DIR="$source/target" \
      cargo build --quiet --locked -p kanz)
  mkdir -p "$place"
  strip -o "$place/kanz.new" "$source/target/debug/kanz"
  mv "$place/kanz.new" "$place/kanz"
fi

echo "==> $("$place/kanz" --version) at $commit, and this version"
KANZ_OLDER=$place/kanz cargo test --locked -p kanz --test updated
