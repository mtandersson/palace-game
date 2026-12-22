#!/usr/bin/env bash
# Unknown ranges and empty diffs keep builds enabled.
set -eu
files=$(mktemp)
trap 'rm -f "$files"' EXIT
docs=false
if git diff --no-renames --name-only -z "$1" -- >"$files" && [[ -s $files ]]; then
  docs=true
  while IFS= read -r -d '' path; do
    case "$path" in
      docs/*.md|tools/tablebase/README.md) ;;
      */*) docs=false; break ;; # assets/fonts/README.md ships in packages
      *.md) ;;
      *) docs=false; break ;;
    esac
  done <"$files"
fi
echo "docs=$docs"
