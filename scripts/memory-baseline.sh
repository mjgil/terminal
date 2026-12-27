#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Malcom Gilbert
#
# SPDX-License-Identifier: 0BSD
# Capture a terminal --memory-report baseline with commit/build/hardware and
# workload metadata (task 37). Usage:
#   scripts/memory-baseline.sh [WORKLOAD] [OUT_DIR]
# Prints one JSON object to stdout and appends it to OUT_DIR/baseline.jsonl
# when OUT_DIR is given. Workloads: idle-1-pane, idle-8-panes, after-flood,
# soak-4h, history-search.
set -euo pipefail

WORKLOAD="${1:-idle-1-pane}"
OUT_DIR="${2:-}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
BIN="${TERMINAL_BIN:-$REPO_DIR/target/release/terminal}"

if [ ! -x "$BIN" ]; then
  echo "memory-baseline: release binary not found at $BIN (run cargo build --release)" >&2
  exit 1
fi

COMMIT="$(git -C "$REPO_DIR" rev-parse --short HEAD 2>/dev/null || echo unknown)"
BUILD_PROFILE="release"
OS="$(uname -s 2>/dev/null || echo unknown)"
ARCH="$(uname -m 2>/dev/null || echo unknown)"
HOSTNAME_VAL="$(hostname 2>/dev/null || echo unknown)"

REPORT="$("$BIN" --memory-report --json)"
METADATA=$(printf '{"commit":"%s","build_profile":"%s","os":"%s","arch":"%s","host":"%s","workload":"%s"}' \
  "$COMMIT" "$BUILD_PROFILE" "$OS" "$ARCH" "$HOSTNAME_VAL" "$WORKLOAD")

# Merge the two JSON objects (strip the braces and join).
BODY_REPORT="${REPORT#\{}"
BODY_REPORT="${BODY_REPORT%\}}"
BODY_META="${METADATA#\{}"
BODY_META="${BODY_META%\}}"
LINE="{${BODY_META},${BODY_REPORT}}"

printf '%s\n' "$LINE"
if [ -n "$OUT_DIR" ]; then
  mkdir -p "$OUT_DIR"
  printf '%s\n' "$LINE" >> "$OUT_DIR/baseline.jsonl"
fi
