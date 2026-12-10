#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="1.0.0"
APP_NAME="Airlock"
DIST_DIR="$ROOT_DIR/dist"
APP_BUNDLE="$DIST_DIR/${APP_NAME}.app"
DMG_STAGING="$DIST_DIR/dmg-staging"
DMG_NAME="${APP_NAME}-${VERSION}-arm64.dmg"
DMG_PATH="$DIST_DIR/$DMG_NAME"
DOWNLOADS_DMG="$HOME/Downloads/$DMG_NAME"

echo "==> [1/6] Building Rust engine (release arm64)..."
(cd "$ROOT_DIR" && cargo build --release)

echo "==> [2/6] Building native SwiftUI macOS app (release)..."
(cd "$ROOT_DIR/macos" && swift build -c release)

echo "==> [3/6] Generating sculpted AppIcon.icns..."
mkdir -p "$DIST_DIR"
swift "$ROOT_DIR/scripts/generate-icon.swift" "$DIST_DIR/AppIcon.icns"

echo "==> [4/6] Assembling ${APP_NAME}.app bundle..."
rm -rf "$APP_BUNDLE"
mkdir -p \
  "$APP_BUNDLE/Contents/MacOS" \
  "$APP_BUNDLE/Contents/Resources/bin"

cp "$ROOT_DIR/macos/.build/release/Airlock" "$APP_BUNDLE/Contents/MacOS/Airlock"
chmod 755 "$APP_BUNDLE/Contents/MacOS/Airlock"

cp "$ROOT_DIR/target/release/airlock" "$APP_BUNDLE/Contents/Resources/bin/airlock"
chmod 755 "$APP_BUNDLE/Contents/Resources/bin/airlock"

cp "$DIST_DIR/AppIcon.icns" "$APP_BUNDLE/Contents/Resources/AppIcon.icns"
cp "$ROOT_DIR/THIRD_PARTY_LICENSES.txt" "$APP_BUNDLE/Contents/Resources/THIRD_PARTY_LICENSES.txt"

cat > "$APP_BUNDLE/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>Airlock</string>
    <key>CFBundleExecutable</key>
    <string>Airlock</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>com.airlock.mac</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>Airlock</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>1</string>
    <key>LSMinimumSystemVersion</key>
    <string>14.0</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSHumanReadableCopyright</key>
    <string>Copyright © 2026 Airlock. See THIRD_PARTY_LICENSES.txt for open-source notices.</string>
</dict>
</plist>
EOF

echo "==> [5/6] Signing ${APP_NAME}.app (ad-hoc)..."
codesign --force --deep --sign - "$APP_BUNDLE"
codesign --verify --deep --strict "$APP_BUNDLE"

echo "==> [6/6] Packaging ${DMG_NAME}..."
rm -rf "$DMG_STAGING" "$DMG_PATH"
mkdir -p "$DMG_STAGING"
cp -R "$APP_BUNDLE" "$DMG_STAGING/"
ln -s /Applications "$DMG_STAGING/Applications"
cat > "$DMG_STAGING/README.txt" <<EOF
Airlock v${VERSION} for Apple Silicon macOS
===========================================

1. Drag Airlock.app into the Applications folder.
2. Open Airlock from Applications. It lives in your macOS menu bar.
3. Use the AI Agents tab to connect Claude Code, Cursor, Antigravity, Codex,
   Claude Desktop, Windsurf, ZCode, or DSH with one click (automatic backups saved).
4. Optional: Click "Install CLI to ~/.local/bin/airlock" in Diagnostics & Pro
   to use the \`airlock\` CLI from Terminal.

Note on local builds:
This build is ad-hoc signed for local use. For public distribution outside your
own Mac, sign with an Apple Developer ID certificate and notarize via notarytool.
EOF

hdiutil create \
  -volname "Airlock" \
  -srcfolder "$DMG_STAGING" \
  -ov \
  -format UDZO \
  "$DMG_PATH" >/dev/null

rm -rf "$DMG_STAGING"
hdiutil verify "$DMG_PATH" >/dev/null
cp -f "$DMG_PATH" "$DOWNLOADS_DMG"

echo "Built app: $APP_BUNDLE"
echo "Built DMG: $DMG_PATH"
echo "Copied to: $DOWNLOADS_DMG"
