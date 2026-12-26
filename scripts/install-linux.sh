#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Malcom Gilbert
#
# SPDX-License-Identifier: 0BSD
# Install Terminal on Linux: binary + .desktop entry.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"
BIN_DIR="$PREFIX/bin"
APPS_DIR="${XDG_DATA_HOME:-$PREFIX/share}/applications"
ICON_DIR="${XDG_DATA_HOME:-$PREFIX/share}/icons/hicolor/scalable/apps"
ICON_SVG="$REPO_ROOT/apps/terminal/assets/terminal.svg"

cargo build --release --manifest-path "$REPO_ROOT/Cargo.toml" --bin terminal

install -d "$BIN_DIR" "$APPS_DIR"
install -m 0755 "$REPO_ROOT/target/release/terminal" "$BIN_DIR/terminal"
if [[ -f "$ICON_SVG" ]]; then
  install -d "$ICON_DIR"
  install -m 0644 "$ICON_SVG" "$ICON_DIR/terminal.svg"
fi

cat > "$APPS_DIR/terminal.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Terminal
Comment=A 0BSD cross-platform terminal emulator
Exec=$BIN_DIR/terminal
Icon=terminal
Terminal=false
Categories=System;TerminalEmulator;
StartupNotify=false
DESKTOP

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APPS_DIR" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t "${XDG_DATA_HOME:-$PREFIX/share}/icons/hicolor" >/dev/null 2>&1 || true
fi

cat <<MSG
installed $BIN_DIR/terminal and $APPS_DIR/terminal.desktop
Run: terminal
MSG
