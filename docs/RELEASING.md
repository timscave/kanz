# Releasing

The maintainer makes a release from their own machine, with `gh` signed in. The pull requests are
opened by `scripts/release.sh` and not by a workflow, because one that a workflow opens does not
start the required checks.

```
develop ──● chore(release): X.Y.Z
           \
            release/X.Y.Z ──► main (merge commit) ── tag vX.Y.Z
```

## Before

- Write the notes in [`CHANGELOG.md`](../CHANGELOG.md), under `## X.Y.Z`, in a pull request of their
  own. They are for the person who uses the app: what is new and what changed, in plain words.
- Build the packages with `npm run package --prefix desktop` and use the app for a while, on a copy of
  a real budget.
- Look at the pictures of the README. They must still be the app.

## The steps

Each one needs a clean working tree, and says what is missing.

1. `scripts/release.sh X.Y.Z prepare` sets the version in `Cargo.toml`, in both `package.json` and in
   `docs/openapi.json`, and opens a pull request into `develop`. It also writes
   `crates/kanz-commands/tests/files/queue-X.Y.Z.sql`: a queue of this version with every kind of write
   in it. Every later version is tested with it, so it is never changed. Merge the pull request.
2. `scripts/release.sh X.Y.Z branch` makes `release/X.Y.Z` from `develop` and opens its pull request
   into `main`. Merge it with a merge commit, once the checks have passed:
   `gh pr merge release/X.Y.Z --merge`.
3. `scripts/release.sh X.Y.Z tag` puts `vX.Y.Z` on `main`. **A `v*` tag cannot be moved or deleted.**

On the tag, [`package.yml`](../.github/workflows/package.yml) builds the AppImage and the .deb, opens
both on a clean Ubuntu with no network, has both
update themselves, and publishes a GitHub release with the two packages, the command `kanz` as a
file of its own, `latest-linux.yml`, `SHA256SUMS` and the
notes. `latest-linux.yml` is what the app of an older version reads to update itself, and `kanz update` reads `SHA256SUMS`. A version with a `-`, such as `0.2.0-rc.1`, becomes a pre-release.

If the workflow fails for a passing reason, run it again with `gh run rerun`. If the code is at fault,
fix it and release the next version: the tag stays.

## After

```sh
dir=$(mktemp -d)
gh release download vX.Y.Z --dir "$dir"
(cd "$dir" && sha256sum --check SHA256SUMS)
```

Open the app of the version before and update it with its button. Then install the package from there on a
computer that has none, and open it: with no budget on the computer it shows First run, and
with one it shows Home.

## A fix that cannot wait

It starts from `main`: push `hotfix/X.Y.Z` from it, open the fix as a pull request into that branch
with its notes, the new version and its `queue-X.Y.Z.sql`, merge that branch into `main`, and tag it as in step 3. Then
bring the fix to `develop` with a pull request, as any change.
