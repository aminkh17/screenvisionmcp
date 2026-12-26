#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
DIST_DIR="$ROOT_DIR/dist"
APP_BUNDLE="$DIST_DIR/EagleEye.app"
CONTENTS_DIR="$APP_BUNDLE/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
RESOURCES_DIR="$CONTENTS_DIR/Resources"

SIGN_IDENTITY="${APPLE_SIGNING_IDENTITY:--}"
UNIVERSAL="${EAGLEEYE_UNIVERSAL:-0}"

cd "$ROOT_DIR"

if [[ "$UNIVERSAL" == "1" ]]; then
  echo "Building EagleEye universal release binaries (arm64 + x86_64)..."
  swift build -c release --arch arm64 --arch x86_64
  BIN_DIR="$(swift build -c release --arch arm64 --arch x86_64 --show-bin-path)"
else
  echo "Building EagleEye release binaries..."
  swift build -c release
  BIN_DIR="$(swift build -c release --show-bin-path)"
fi

echo "Packaging $APP_BUNDLE ..."
rm -rf "$APP_BUNDLE"
mkdir -p "$MACOS_DIR" "$RESOURCES_DIR"

cp "$ROOT_DIR/Config/Info.plist" "$CONTENTS_DIR/Info.plist"
if [[ -f "$ROOT_DIR/Assets/AppIcon.icns" ]]; then
  cp "$ROOT_DIR/Assets/AppIcon.icns" "$RESOURCES_DIR/AppIcon.icns"
fi
cp "$BIN_DIR/EagleEyeApp" "$MACOS_DIR/EagleEyeApp"
cp "$BIN_DIR/eagleeye-mcp" "$MACOS_DIR/eagleeye-mcp"
chmod +x "$MACOS_DIR/EagleEyeApp" "$MACOS_DIR/eagleeye-mcp"
touch "$APP_BUNDLE"

if [[ "$SIGN_IDENTITY" == "-" ]]; then
  echo "Ad-hoc signing $APP_BUNDLE ..."
  codesign --force --deep --sign - "$APP_BUNDLE"
else
  echo "Developer ID signing $APP_BUNDLE with hardened runtime..."
  codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$MACOS_DIR/eagleeye-mcp"
  codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$MACOS_DIR/EagleEyeApp"
  codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$APP_BUNDLE"
  codesign --verify --deep --strict --verbose=2 "$APP_BUNDLE"
fi

echo "Done!"
echo "  App bundle:    $APP_BUNDLE"
echo "  Stdio bridge:  $MACOS_DIR/eagleeye-mcp"
echo "  Launch with:   open \"$APP_BUNDLE\""
