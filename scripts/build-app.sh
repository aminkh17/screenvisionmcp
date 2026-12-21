#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
DIST_DIR="$ROOT_DIR/dist"
APP_BUNDLE="$DIST_DIR/EagleEye.app"
CONTENTS_DIR="$APP_BUNDLE/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
RESOURCES_DIR="$CONTENTS_DIR/Resources"

echo "Building EagleEye release binaries..."
cd "$ROOT_DIR"
swift build -c release

BIN_DIR="$(swift build -c release --show-bin-path)"

echo "Packaging $APP_BUNDLE ..."
rm -rf "$APP_BUNDLE"
mkdir -p "$MACOS_DIR" "$RESOURCES_DIR"

cp "$ROOT_DIR/Config/Info.plist" "$CONTENTS_DIR/Info.plist"
cp "$BIN_DIR/EagleEyeApp" "$MACOS_DIR/EagleEyeApp"
cp "$BIN_DIR/eagleeye-mcp" "$MACOS_DIR/eagleeye-mcp"
chmod +x "$MACOS_DIR/EagleEyeApp" "$MACOS_DIR/eagleeye-mcp"

echo "Ad-hoc signing $APP_BUNDLE ..."
codesign --force --deep --sign - "$APP_BUNDLE"

echo "Done!"
echo "  App bundle:    $APP_BUNDLE"
echo "  Stdio bridge:  $MACOS_DIR/eagleeye-mcp"
echo "  Launch with:   open \"$APP_BUNDLE\""
