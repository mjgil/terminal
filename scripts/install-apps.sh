#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Malcom Gilbert
#
# SPDX-License-Identifier: 0BSD
# Install Terminal as a macOS .app bundle in /Applications.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APPLICATIONS_DIR="${TERMINAL_APPLICATIONS_DIR:-/Applications}"
TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
BIN_PATH="$TARGET_DIR/release/terminal"
ICON_PNG="$REPO_ROOT/apps/terminal/assets/terminal.png"
LSREGISTER=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "install-apps.sh is macOS only; use scripts/install-linux.sh on Linux" >&2
  exit 1
fi

cargo build --release --manifest-path "$REPO_ROOT/Cargo.toml" --bin terminal

if [[ ! -f "$ICON_PNG" ]]; then
  python3 "$REPO_ROOT/scripts/make-icon.py" "$ICON_PNG"
fi

WORKDIR="$(mktemp -d)"
trap 'rm -rf "$WORKDIR"' EXIT

# Build the .icns from the 1024px PNG with iconutil.
ICONSET="$WORKDIR/Terminal.iconset"
mkdir -p "$ICONSET"
for size in 16 32 64 128 256 512; do
  sips -z "$size" "$size" "$ICON_PNG" --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
  sips -z $((size * 2)) $((size * 2)) "$ICON_PNG" --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
ICNS="$WORKDIR/Terminal.icns"
iconutil -c icns "$ICONSET" -o "$ICNS"

APP_NAME="Terminal"
EXEC_NAME="terminal"
BUNDLE_ID="com.mjgil.terminal"
APP_DIR="$APPLICATIONS_DIR/$APP_NAME.app"

rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cat > "$APP_DIR/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>$APP_NAME</string>
  <key>CFBundleExecutable</key><string>$EXEC_NAME</string>
  <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>$APP_NAME</string>
  <key>CFBundleIconFile</key><string>Terminal</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

cp "$BIN_PATH" "$APP_DIR/Contents/MacOS/$EXEC_NAME"
chmod 0755 "$APP_DIR/Contents/MacOS/$EXEC_NAME"
cp "$ICNS" "$APP_DIR/Contents/Resources/Terminal.icns"

SIGN_IDENTITY="${TERMINAL_CODESIGN_IDENTITY:-}"
if [[ -z "$SIGN_IDENTITY" ]]; then
  if security find-identity -v -p codesigning 2>/dev/null | grep -q "Rust Chatbot Local Signing"; then
    SIGN_IDENTITY="Rust Chatbot Local Signing"
  else
    SIGN_IDENTITY="-"
    echo "warning: no local codesigning identity found; ad-hoc signing $APP_NAME.app" >&2
  fi
fi
codesign --force --sign "$SIGN_IDENTITY" --identifier "$BUNDLE_ID" "$APP_DIR"
plutil -lint "$APP_DIR/Contents/Info.plist" >/dev/null

if [[ "$APPLICATIONS_DIR" == "/Applications" ]]; then
  "$LSREGISTER" -f "$APP_DIR"
fi

echo "installed $APP_DIR"
