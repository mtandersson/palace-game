#!/usr/bin/env bash
# Run manually: scripts/release-notes.sh [from-ref] [to-ref]
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
from=${1:-}
to=${2:-HEAD}
range=("$to")
if [[ -n "$from" ]]; then range=("$from..$to"); fi
printf '# Release notes\n\n'
git log --reverse --format='%s' "${range[@]}" -- |
  sed -nE 's/^(feat|fix|perf)(\([^)]+\))?!?: (.+)$/- \3/p'
