#!/usr/bin/env bash
# The steps of a release that are done on the maintainer's machine: docs/RELEASING.md.
#
#   scripts/release.sh X.Y.Z prepare   the version everywhere it is written, as a pull request
#   scripts/release.sh X.Y.Z branch    release/X.Y.Z from develop, and its pull request into main
#   scripts/release.sh X.Y.Z tag       vX.Y.Z on main, which builds and publishes the packages
#   scripts/release.sh X.Y.Z notes     the notes of the version, from CHANGELOG.md
set -euo pipefail
cd "$(dirname "$0")/.."

fail() {
  echo "release: $*" >&2
  exit 1
}

version=${1:-}
step=${2:-}
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || fail "give a version, such as 0.1.0"

notes() {
  awk -v title="## $version" '
    index($0, "## ") == 1 { if (on) exit; on = ($0 == title || index($0, title " ") == 1); next }
    on { print }
  ' CHANGELOG.md | sed -e '/./,$!d'
}

ready() {
  [ -z "$(git status --porcelain)" ] || fail "there are changes that are not committed"
  git fetch --quiet --tags origin
  ! git rev-parse --quiet --verify "refs/tags/v$version" >/dev/null || fail "v$version is out already"
}

case $step in
  notes)
    text=$(notes)
    [ -n "$text" ] || fail "CHANGELOG.md has no \"## $version\""
    echo "$text"
    ;;

  prepare)
    ready
    git switch --quiet --create "chore/release-$version" origin/develop
    notes | grep -q . || fail "write \"## $version\" in CHANGELOG.md on develop first"
    # The first `version` of Cargo.toml is the workspace's.
    sed -i "0,/^version = .*/s//version = \"$version\"/" Cargo.toml
    cargo update --workspace --offline --quiet
    for part in ui desktop; do
      npm version "$version" --prefix "$part" --no-git-tag-version --allow-same-version >/dev/null
    done
    # The version is in the description of the API. Without KANZ_WRITE the same test compares it.
    KANZ_WRITE=1 cargo test --quiet -p kanz-api --test api >/dev/null
    npm run types --prefix ui >/dev/null
    # What waits in the queue of this version, for the tests of every later one.
    KANZ_WRITE=1 cargo test --quiet -p kanz-commands --test formats every_release >/dev/null
    git add crates/kanz-commands/tests/files
    git diff --quiet HEAD && fail "develop has version $version already: go on with \`branch\`"
    git commit --quiet --all --message "chore(release): $version"
    git push --quiet --set-upstream origin HEAD
    gh pr create --base develop --label no-issue --title "chore(release): $version" \
      --body "The version of the next release. What is new is in CHANGELOG.md."
    ;;

  branch)
    ready
    git show origin/develop:Cargo.toml | grep -qx "version = \"$version\"" ||
      fail "develop does not have version $version yet: merge the pull request of \`prepare\`"
    git push --quiet origin "origin/develop:refs/heads/release/$version"
    gh pr create --base main --head "release/$version" --title "chore(release): $version" \
      --body "Merge it with a merge commit, then run \`scripts/release.sh $version tag\`."
    ;;

  tag)
    ready
    git show origin/main:Cargo.toml | grep -qx "version = \"$version\"" ||
      fail "main does not have version $version yet: merge the pull request of \`branch\`"
    git tag --annotate "v$version" --message "Kanz $version" origin/main
    git push --quiet origin "refs/tags/v$version"
    echo "v$version is out. GitHub builds the packages and publishes them."
    ;;

  *)
    fail "say which step: prepare, branch, tag or notes"
    ;;
esac
