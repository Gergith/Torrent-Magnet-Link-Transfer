#!/bin/bash
# set-version.sh 1.2.3
# Changes the version everywhere it appears, including the README pictures.
# Needs Playwright with Chromium for the pictures.
set -euo pipefail
cd "$(dirname "$0")/.."
version=${1:?Usage: scripts/set-version.sh 1.2.3}
if ! grep -qE '^[0-9]+\.[0-9]+\.[0-9]+$' <<<"$version"; then
  echo "The version must look like 1.2.3" >&2
  exit 1
fi
sed -i.bak -E "s/^version = \".*\"/version = \"$version\"/" Cargo.toml
rm Cargo.toml.bak
cargo update --workspace --quiet
node docs/screenshots/make.js
git status --short
