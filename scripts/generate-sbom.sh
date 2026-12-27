#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Malcom Gilbert
#
# SPDX-License-Identifier: 0BSD
# Generate a lightweight SBOM (JSON package list with licenses) from
# `cargo metadata --locked` for the release audit (task 51). Includes the
# workspace crates and every resolved third-party package, with name/version/
# license/source. Usage: scripts/generate-sbom.sh [OUT_PATH]
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
OUT="${1:-$REPO_DIR/docs/sbom.json}"

cd "$REPO_DIR"
cargo metadata --format-version 1 --locked > /tmp/terminal-metadata.json

python3 - "$OUT" <<'PY'
import json, sys
out_path = sys.argv[1]
data = json.load(open('/tmp/terminal-metadata.json'))
packages = []
for pkg in sorted(data['packages'], key=lambda p: (p['name'], p['version'])):
    packages.append({
        'name': pkg['name'],
        'version': pkg['version'],
        'license': pkg.get('license') or 'UNKNOWN',
        'source': pkg.get('source') or 'workspace',
    })
sbom = {
    'spdxVersion': 'SPDX-2.3',
    'dataLicense': 'CC0-1.0',
    'name': 'terminal',
    'documentNamespace': 'https://github.com/mjgil/terminal/sbom',
    'packages': packages,
}
with open(out_path, 'w') as f:
    json.dump(sbom, f, indent=2)
    f.write('\n')
print(f"sbom: {len(packages)} packages -> {out_path}")
PY
