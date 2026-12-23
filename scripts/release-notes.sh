#!/bin/bash
# release-notes.sh 1.2.3
# Prints that version's part of CHANGELOG.md, and fails if there is none.
set -euo pipefail
cd "$(dirname "$0")/.."
notes=$(awk -v v="$1" '/^## /{on = ($2 == v); next} on' CHANGELOG.md | sed '/./,$!d')
if [ -z "$notes" ]; then
  echo "CHANGELOG.md says nothing about $1. Add a \"## $1 (date)\" section first." >&2
  exit 1
fi
echo "$notes"
