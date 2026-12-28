#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Malcom Gilbert
#
# SPDX-License-Identifier: 0BSD
# Verify docs/cli-reference.md against the release binary (task 45): every
# documented flag appears in --help, headless commands exit 0 and error cases
# exit with the documented codes.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$REPO_DIR"

BIN="$REPO_DIR/target/release/terminal"
# Always rebuild: target/release/terminal is gitignored, so a binary left over
# from an earlier tree can lack newly documented flags and fail this check for
# an otherwise correct source tree (order-dependence, not a real regression).
cargo build --release -p terminal

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
LAYOUTS="$WORK/layouts.toml"
cat > "$LAYOUTS" <<'TOML'
version = 1
[[layout]]
id = "dev"
kind = "tabset"
name = "dev"
[[layout.tabs]]
title = "a"
TOML

fail() { echo "FAIL: $*" >&2; exit 1; }

HELP="$("$BIN" --help)"
for flag in --layout --tabs --multipane --list-layouts --show-layout \
  --delete-layout --save-layout --from-layout --with-start-locations \
  --no-start-locations --save-commands --force --export-layout \
  --import-layout --rename --layouts-file --memory-report --json \
  --memory-max --clear-history --yes --check --strict-start-locations \
  --automation-run; do
  echo "$HELP" | grep -q -- "$flag" || fail "--help does not mention $flag"
done
echo "ok: --help mentions all documented flags"

"$BIN" --help >/dev/null || fail "--help exit"
"$BIN" --version >/dev/null || fail "--version exit"
"$BIN" --check >/dev/null || fail "--check exit"
"$BIN" --list-layouts --layouts-file "$LAYOUTS" | grep -q "dev" || fail "list-layouts"
"$BIN" --show-layout dev --layouts-file "$LAYOUTS" | grep -q 'id = "dev"' || fail "show-layout"
"$BIN" --save-layout dev-copy --from-layout dev --with-start-locations --force --layouts-file "$LAYOUTS" >/dev/null || fail "save-layout"
"$BIN" --export-layout dev "$WORK/dev.toml" --layouts-file "$LAYOUTS" >/dev/null || fail "export-layout"
"$BIN" --import-layout "$WORK/dev.toml" --rename imported-dev --layouts-file "$LAYOUTS" >/dev/null || fail "import-layout"
"$BIN" --layout "$WORK/dev.toml" --layouts-file "$LAYOUTS" >/dev/null || fail "path-like layout"
"$BIN" --memory-report --json | grep -q '"rss_bytes"' || fail "memory-report --json"
"$BIN" --memory-report | grep -q "pressure_level" || fail "memory-report text"

set +e
"$BIN" --delete-layout dev --layouts-file "$LAYOUTS" >/dev/null 2>&1
[ $? -eq 1 ] || fail "delete without --yes must exit 1"
"$BIN" --clear-history >/dev/null 2>&1
[ $? -eq 2 ] || fail "clear-history without --yes must exit 2"
"$BIN" --memory-max 999X >/dev/null 2>&1
[ $? -eq 2 ] || fail "invalid --memory-max size must exit 2"
"$BIN" --layout dev --list-layouts >/dev/null 2>&1
[ $? -eq 2 ] || fail "conflicting verbs must exit 2"
"$BIN" --show-layout missing --layouts-file "$LAYOUTS" >/dev/null 2>&1
[ $? -eq 1 ] || fail "missing layout must exit 1"
"$BIN" --save-layout x >/dev/null 2>&1
[ $? -eq 2 ] || fail "save-layout without --from-layout must exit 2"
set -e
echo "ok: documented exit codes verified"
echo "verify-cli-docs: all checks passed"
