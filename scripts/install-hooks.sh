#!/usr/bin/env bash
# Installs a git pre-push hook that runs scripts/checks.sh. Safe to run again.
set -euo pipefail

cd "$(dirname "$0")/.."

# Shared by every worktree of the clone, and follows core.hooksPath.
hooks="$(git rev-parse --git-path hooks)"
hook="$hooks/pre-push"
marker="# kanz:pre-push"

if [ -e "$hook" ] && ! grep -qF "$marker" "$hook"; then
  echo "$hook already exists and is not ours; not overwriting it." >&2
  echo "Add 'scripts/checks.sh' to it, or move it away and run this again." >&2
  exit 1
fi

mkdir -p "$hooks"
cat >"$hook" <<HOOK
#!/usr/bin/env bash
$marker
set -euo pipefail
root="\$(git rev-parse --show-toplevel)"
# git points hooks at this repository through GIT_*; tests that run git must not inherit that.
unset \$(git rev-parse --local-env-vars)
# A branch from before the check script existed has nothing to run.
[ -x "\$root/scripts/checks.sh" ] || exit 0
exec "\$root/scripts/checks.sh"
HOOK
chmod +x "$hook"
echo "Installed $hook"
