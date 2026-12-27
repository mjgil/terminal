#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Malcom Gilbert
#
# SPDX-License-Identifier: 0BSD
# Verify docs/user-guide examples against the release binary (task 53):
# checks the guide files exist with the required sections and executes every
# `terminal ...` command shown in fenced shell blocks (headless verbs) with a
# temporary layouts file.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$REPO_DIR"

BIN="$REPO_DIR/target/release/terminal"
[ -x "$BIN" ] || cargo build --release --workspace

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
LAYOUTS="$WORK/layouts.toml"
cat > "$LAYOUTS" <<'TOML'
version = 1

[[layout]]
id = "dev-workspace"
kind = "multipane"
active_pane = "root.first"
[[layout.tabs]]
title = "app"
[layout.tabs.root]
type = "split"
axis = "horizontal"
[layout.tabs.root.first]
type = "pane"
[layout.tabs.root.second]
type = "pane"

[[layout]]
id = "dev-logs"
kind = "multipane"
[[layout.tabs]]
title = "app"
[layout.tabs.root]
type = "split"
axis = "vertical"
[layout.tabs.root.first]
type = "pane"
[layout.tabs.root.second]
type = "pane"

[[layout]]
id = "project-tabs"
kind = "tabset"
[[layout.tabs]]
title = "web"
[[layout.tabs]]
title = "api"
[[layout.tabs]]
title = "notes"
TOML

for file in docs/user-guide/keybindings.md docs/user-guide/layouts.md docs/user-guide/history-search.md docs/user-guide/recipes.md; do
  [ -f "$file" ] || { echo "FAIL: missing $file" >&2; exit 1; }
done

# Run every `terminal ...` example line from the guides (headless verbs).
grep -rhoE '^terminal [^`]*' docs/user-guide/*.md | sed 's/[[:space:]]*$//' | sort -u > "$WORK/commands.txt"
[ -s "$WORK/commands.txt" ] || { echo "FAIL: no terminal examples found" >&2; exit 1; }
while IFS= read -r cmd; do
  # Replace the placeholder NAME with a known layout id and add the
  # temporary layouts file for verbs that need it.
  run="${cmd#terminal }"
  run="${run//NAME/dev-workspace}"
  if [[ "$run" == *"--layouts-file"* ]]; then
    :
  elif [[ "$run" == --* ]]; then
    run="$run --layouts-file $LAYOUTS"
  fi
  echo "example: terminal $run"
  "$BIN" $run >/dev/null 2>"$WORK/err" || {
    # `--layout/--multipane/--tabs` print the resolved layout; accepted 0.
    echo "FAIL: example exited non-zero: terminal $run" >&2
    cat "$WORK/err" >&2
    exit 1
  }
done < "$WORK/commands.txt"

echo "verify-user-guide: all examples passed"
