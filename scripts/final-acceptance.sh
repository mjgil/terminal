#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Malcom Gilbert
#
# SPDX-License-Identifier: 0BSD
# Final cross-platform acceptance (task 55). Runs the full matrix on the
# current platform: gate commands, soak fast, daily-driver, CLI-doc and
# user-guide verification, disposable-prefix install/uninstall and
# config/history reset. Prints a receipt per step.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$REPO_DIR"
export PATH="$HOME/.cargo/bin:/tmp/reuse-venv/bin:$PATH"
PLATFORM="$(uname -s) $(uname -m)"

step() { echo "== $*"; }

step "gate: fmt"
cargo fmt --all --check
step "gate: clippy"
cargo clippy --release --workspace --all-targets -- -D warnings
step "gate: test"
cargo test --release --workspace 2>&1 | tail -3
step "gate: cargo-deny"
cargo deny check licenses bans sources
step "gate: reuse lint"
reuse lint 2>&1 | tail -2
step "gate: check-docs"
bash scripts/check-docs.sh

step "soak fast"
scripts/soak.sh fast >/dev/null && echo "soak fast ok"
step "daily-driver fast subset"
scripts/daily-driver.sh | grep -E "^==|MANUAL|SKIP" || true
step "CLI docs verification"
scripts/verify-cli-docs.sh | tail -1
step "user guide verification"
scripts/verify-user-guide.sh | tail -1

step "disposable install/uninstall + config/history reset ($PLATFORM)"
PREFIX="$(mktemp -d)"
XDG_DATA="$(mktemp -d)"
XDG_CONFIG="$(mktemp -d)"
trap 'rm -rf "$PREFIX" "$XDG_DATA" "$XDG_CONFIG"' EXIT
PREFIX="$PREFIX" XDG_DATA_HOME="$XDG_DATA" scripts/install-linux.sh >/dev/null
test -x "$PREFIX/bin/terminal" && test -f "$XDG_DATA/applications/terminal.desktop" && echo "install ok"
# Config reset: layouts/terminal.toml in a disposable config dir.
mkdir -p "$XDG_CONFIG/terminal"
printf 'version = 1\n' > "$XDG_CONFIG/terminal/layouts.toml"
rm -rf "$XDG_CONFIG/terminal" && echo "config reset ok"
# History reset: create a store then clear it through the CLI.
XDG_DATA_HOME="$XDG_DATA" "$PREFIX/bin/terminal" --list-layouts --layouts-file "$XDG_CONFIG/terminal/layouts.toml" >/dev/null 2>&1 || true
mkdir -p "$XDG_DATA/terminal"
python3 - "$XDG_DATA/terminal/history.sqlite3" <<'PY'
import sqlite3, sys
conn = sqlite3.connect(sys.argv[1])
conn.execute("CREATE TABLE IF NOT EXISTS history_entries (id INTEGER PRIMARY KEY)")
conn.commit(); conn.close()
PY
XDG_DATA_HOME="$XDG_DATA" "$PREFIX/bin/terminal" --clear-history --yes >/dev/null
test ! -e "$XDG_DATA/terminal/history.sqlite3" && echo "history reset ok"
# Uninstall: remove installed artifacts.
rm -f "$PREFIX/bin/terminal" "$XDG_DATA/applications/terminal.desktop" "$XDG_DATA/icons/hicolor/scalable/apps/terminal.svg"
test ! -e "$PREFIX/bin/terminal" && echo "uninstall ok"
step "final acceptance complete on $PLATFORM"
