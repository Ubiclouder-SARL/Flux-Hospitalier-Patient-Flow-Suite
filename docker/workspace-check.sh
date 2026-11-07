#!/bin/sh
# Confirm the repo-root workspace still resolves to only the server crates and is
# NOT disturbed by the nested apps/desktop/src-tauri workspace.
set -e
cd /src
echo "=== workspace members ==="
cargo metadata --no-deps --format-version 1 2>/dev/null \
  | tr ',' '\n' \
  | grep -E '"members"' || true
echo "=== root members (expanded) ==="
cargo metadata --no-deps --format-version 1 2>/dev/null \
  | sed 's/.*"workspace_members":\[/[/' | sed 's/\].*//' | tr ' ' '\n' | grep -oE 'pm-[a-z]+' | sort -u
echo "=== does root try to build the kiosk? (should be empty) ==="
cargo metadata --no-deps --format-version 1 2>/dev/null | grep -o 'pm-kiosk' || echo "pm-kiosk NOT in root workspace (correct)"
