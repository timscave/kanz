#!/usr/bin/env bash
# Scans the history of the checked-out commit for secrets. The repository is public.
set -euo pipefail

cd "$(dirname "$0")/.."

if ! command -v gitleaks >/dev/null; then
  echo "gitleaks is not installed: https://github.com/gitleaks/gitleaks#installing" >&2
  exit 1
fi

# --redact: CI logs are public, so a finding must not print the secret again.
exec gitleaks git --redact --no-banner --verbose --log-opts="--full-history HEAD" .
