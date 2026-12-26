#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Malcom Gilbert
#
# SPDX-License-Identifier: 0BSD
#
# Check relative Markdown links across the repository documentation.
set -euo pipefail

cd "$(dirname "$0")/.."

python3 - <<'PY'
import glob
import os
import re
import sys

files = ["README.md", "CONTRIBUTING.md"] + sorted(glob.glob("docs/**/*.md", recursive=True))
link = re.compile(r"\]\(([^)\s]+)\)")
broken = []
for name in files:
    lines = open(name, encoding="utf-8").read().splitlines()
    in_fence = False
    for line_no, line in enumerate(lines, 1):
        if line.lstrip().startswith("```"):
            in_fence = not in_fence
            continue
        if in_fence:
            continue
        base = os.path.dirname(name)
        for target in link.findall(line):
            if target.startswith(("http://", "https://", "mailto:", "#")):
                continue
            path, _, _anchor = target.partition("#")
            if not path:
                continue
            resolved = os.path.normpath(os.path.join(base, path))
            if not os.path.exists(resolved):
                broken.append((f"{name}:{line_no}", target))
if broken:
    for where, target in broken:
        print(f"{where}: broken link {target}", file=sys.stderr)
    sys.exit(1)
print(f"check-docs: {len(files)} files, links OK")
PY
