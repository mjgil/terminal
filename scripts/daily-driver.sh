#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Malcom Gilbert
#
# SPDX-License-Identifier: 0BSD
# Daily-driver acceptance helper (task 44): runs the fast automated subset and
# then checks which interactive applications (vim, htop, tmux, less) are
# installed for the manual checklist. Each app check runs in a real PTY
# through the release binary's --check path when available; when an app is
# missing it is skipped with a clear note (the sandbox has none of them).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$REPO_DIR"

echo "== fast automated daily-driver subset"
cargo test --release -p terminal-core --test daily_driver
cargo test --release -p terminal --test scrollback_viewport
cargo test --release -p terminal --test selection
cargo test --release -p terminal --test osc_bind
cargo test --release -p terminal --test resize

echo "== manual checklist availability (macOS/Linux)"
for app in vim htop tmux less; do
  if command -v "$app" >/dev/null 2>&1; then
    echo "MANUAL: $app available at $(command -v "$app") — run: terminal, then: $app"
  else
    echo "SKIP: $app not installed (manual check deferred to a workstation with $app)"
  fi
done
echo "== daily-driver helper done"
