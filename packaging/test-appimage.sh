#!/usr/bin/env bash
# Run under xvfb-run on CI, where /dev/fuse may be unavailable.
set -euo pipefail
"$1" --appimage-extract-and-run &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
timeout 20 xdotool search --sync --onlyvisible --name '^Palace$'
kill -0 "$pid"
