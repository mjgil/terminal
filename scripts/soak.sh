#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Malcom Gilbert
#
# SPDX-License-Identifier: 0BSD
# Memory/soak harness (task 43). Runs the reproducible soak suites against the
# release build. PR CI runs only the fast default (no TERMINAL_SOAK); the
# nightly/pinned-runner job sets TERMINAL_SOAK=1 for the full sets.
#
# Suites:
#   parser fuzz bounds      crates/terminal-core/tests/fuzz.rs
#   8-32 pane flood          apps/terminal --test memory_soak (TERMINAL_SOAK=1: 60 s, 8 panes)
#   1,000 pane cycles        apps/terminal --test lifecycle_cycles (TERMINAL_SOAK=1)
#   4h 8-pane soak           apps/terminal --test memory_soak (TERMINAL_SOAK=1, TERMINAL_SOAK_4H=1)
#   200k maintenance RSS     crates/terminal-history --test maintenance rss_settles (TERMINAL_HISTORY_LONG=1)
#   1M line/100k command     crates/terminal-history --test history_workload (TERMINAL_HISTORY_LONG=1)
#   512 MiB cgroup low-mem   apps/terminal --test memory_pressure (fixtures)
#   search p95               crates/terminal-history --test search search_latency
#   startup recovery         crates/terminal-history --test store_schema
#   baseline JSON metadata   scripts/memory-baseline.sh
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$REPO_DIR"

MODE="${1:-fast}"
echo "== soak harness mode=$MODE TERMINAL_SOAK=${TERMINAL_SOAK:-0}"

echo "== parser fuzz bounds"
cargo test --release -p terminal-core --test fuzz

echo "== 8-pane flood / memory soak"
cargo test --release -p terminal --test memory_soak

echo "== pane cycles"
cargo test --release -p terminal --test lifecycle_cycles

echo "== 512 MiB cgroup low-memory simulation (fixtures)"
cargo test --release -p terminal --test memory_pressure

echo "== search p95"
cargo test --release -p terminal-history --test search search_latency -- --nocapture

echo "== startup recovery"
cargo test --release -p terminal-history --test store_schema wal_truncate

echo "== baseline JSON metadata"
if [ -x "$REPO_DIR/target/release/terminal" ]; then
  "$SCRIPT_DIR/memory-baseline.sh" idle-1-pane
else
  echo "baseline skipped: build the release binary first (cargo build --release)"
fi

if [ "$MODE" = "full" ] || [ "${TERMINAL_SOAK:-0}" = "1" ]; then
  echo "== full soak: 200k-row maintenance RSS check"
  TERMINAL_HISTORY_LONG=1 cargo test --release -p terminal-history --test maintenance rss_settles
  echo "== full soak: 1M line/100k command history workload"
  TERMINAL_HISTORY_LONG=1 cargo test --release -p terminal-history --test history_workload
fi
echo "== soak harness done"
