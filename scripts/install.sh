#!/usr/bin/env bash
# Dispatch to the platform installer.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
case "$(uname -s)" in
  Darwin) exec "$here/install-apps.sh" "$@" ;;
  Linux) exec "$here/install-linux.sh" "$@" ;;
  *) echo "unsupported platform: $(uname -s)" >&2; exit 1 ;;
esac
