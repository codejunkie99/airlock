#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="${AIRLOCK_VERSION:-}"
VERSION="${VERSION#v}"
if [[ -z "$VERSION" ]]; then
  if tag="$(git -C "$ROOT_DIR" describe --tags --exact-match 2>/dev/null)"; then
    VERSION="${tag#v}"
  else
    VERSION="1.0.0"
  fi
fi
APP_NAME="tokenmaxx"
DIST_DIR="$ROOT_DIR/dist"
APP_BUNDLE="$DIST_DIR/${APP_NAME}.app"
INSTALLED_APP="/Applications/${APP_NAME}.app"
SUPPORT_BIN="$HOME/Library/Application Support/Airlock/bin/airlock"
DMG_STAGING="$DIST_DIR/dmg-staging"
DMG_NAME="${APP_NAME}-${VERSION}-arm64.dmg"
DMG_PATH="$DIST_DIR/$DMG_NAME"
DOWNLOADS_DMG="${TOKENMAXX_OUTPUT_DIR:-$HOME/Downloads}/$DMG_NAME"

FAST_UI=0
RELAUNCH=0
INSTALL_APP=0
for arg in "$@"; do
  case "$arg" in
    --fast|--ui-only) FAST_UI=1 ;;
    --relaunch) RELAUNCH=1 ;;
    --install) INSTALL_APP=1 ;;
    -h|--help)
      echo "Usage: $0 [--fast|--ui-only] [--install] [--relaunch]"
      echo "  --fast, --ui-only  Skip Rust/icon/DMG steps when artifacts already exist"
      echo "  --install          Copy built tokenmaxx.app into /Applications (also automatic if already installed there)"
      echo "  --relaunch         Quit any running tokenmaxx.app and open the updated bundle"
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 1
      ;;
  esac
done

if [[ "$FAST_UI" -eq 1 && -x "$ROOT_DIR/target/release/airlock" ]]; then
  echo "==> [1/6] Reusing existing Rust engine binary (--fast)"
else
  echo "==> [1/6] Building Rust engine (release arm64)..."
  (cd "$ROOT_DIR" && cargo build --release --locked)
fi

echo "==> [2/6] Building native SwiftUI macOS app (release)..."
(cd "$ROOT_DIR/macos" && swift build -c release -Xswiftc -warnings-as-errors)

mkdir -p "$DIST_DIR"
if [[ "$FAST_UI" -eq 1 && -f "$DIST_DIR/AppIcon.icns" ]]; then
  echo "==> [3/6] Reusing existing AppIcon.icns (--fast)"
else
  echo "==> [3/6] Generating sculpted AppIcon.icns..."
  swift "$ROOT_DIR/scripts/generate-icon.swift" "$DIST_DIR/AppIcon.icns"
fi

echo "==> [4/6] Assembling ${APP_NAME}.app bundle..."
rm -rf "$APP_BUNDLE"
mkdir -p \
  "$APP_BUNDLE/Contents/MacOS" \
  "$APP_BUNDLE/Contents/Resources/bin"

cp "$ROOT_DIR/macos/.build/release/$APP_NAME" "$APP_BUNDLE/Contents/MacOS/$APP_NAME"
chmod 755 "$APP_BUNDLE/Contents/MacOS/$APP_NAME"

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
    <string>${APP_NAME}</string>
    <key>CFBundleExecutable</key>
    <string>${APP_NAME}</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>com.airlock.mac</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>${APP_NAME}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>SUFeedURL</key>
    <string>${AIRLOCK_LICENSE_API:-https://api.tokenmaxx.pro}/api/update/appcast.xml</string>
    <key>SUPublicEDKey</key>
    <string>$(tr -d '[:space:]' < "$ROOT_DIR/macos/SUPublicEDKey")</string>
    <key>SUEnableAutomaticChecks</key>
    <true/>
    <key>SUAutomaticallyUpdate</key>
    <true/>
    <key>SUEnableInstallerLauncherService</key>
    <true/>
    <key>CFBundleURLTypes</key>
    <array>
        <dict>
            <key>CFBundleURLName</key>
            <string>com.airlock.mac.activate</string>
            <key>CFBundleURLSchemes</key>
            <array><string>airlock</string></array>
        </dict>
    </array>
    <key>LSMinimumSystemVersion</key>
    <string>14.0</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSHumanReadableCopyright</key>
    <string>Copyright © 2026 ${APP_NAME}. See THIRD_PARTY_LICENSES.txt for open-source notices.</string>
</dict>
</plist>
EOF

SPARKLE_FW="$(find "$ROOT_DIR/macos/.build" -type d -name Sparkle.framework -print -quit)"
if [[ -z "$SPARKLE_FW" ]]; then
  echo "Sparkle.framework was not found under macos/.build. Run swift build so the package is resolved." >&2
  exit 1
fi
echo "==> Embedding Sparkle.framework from $SPARKLE_FW"
mkdir -p "$APP_BUNDLE/Contents/Frameworks"
ditto "$SPARKLE_FW" "$APP_BUNDLE/Contents/Frameworks/Sparkle.framework"
if ! otool -l "$APP_BUNDLE/Contents/MacOS/$APP_NAME" | grep -q '@executable_path/../Frameworks'; then
  install_name_tool -add_rpath @executable_path/../Frameworks "$APP_BUNDLE/Contents/MacOS/$APP_NAME"
fi

echo "==> [5/6] Signing ${APP_NAME}.app inside-out (no --deep)..."
"$ROOT_DIR/scripts/sign-mac-app.sh" "$APP_BUNDLE"

if [[ "$FAST_UI" -eq 1 ]]; then
  echo "==> [6/6] Skipping DMG packaging (--fast)"
  echo "Updated app: $APP_BUNDLE"
else
  echo "==> [6/6] Packaging ${DMG_NAME}..."
  rm -rf "$DMG_STAGING" "$DMG_PATH"
  mkdir -p "$DMG_STAGING"
  cp -R "$APP_BUNDLE" "$DMG_STAGING/"
  ln -s /Applications "$DMG_STAGING/Applications"
  cat > "$DMG_STAGING/README.txt" <<EOF
tokenmaxx v${VERSION} for Apple Silicon macOS
===========================================

1. Drag tokenmaxx.app into the Applications folder.
2. Open tokenmaxx from Applications. It lives in your macOS menu bar.
3. Use the AI Agents tab to connect Claude Code, Cursor, Antigravity, Codex,
   Claude Desktop, or Windsurf with one click (automatic backups saved).
4. Optional: Click "Install CLI to ~/.local/bin/airlock" in Settings > CLI & Data
   to use the \`airlock\` CLI from Terminal.

Note on local builds:
This build is ad-hoc signed for local use. For public distribution outside your
own Mac, sign with an Apple Developer ID certificate and notarize via notarytool.
EOF

  hdiutil create \
    -volname "$APP_NAME" \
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
fi

if [[ "$INSTALL_APP" -eq 1 || -d "$INSTALLED_APP" ]]; then
  echo "==> Syncing ${INSTALLED_APP}..."
  if [[ "$RELAUNCH" -eq 1 ]]; then
    pkill -x "$APP_NAME" || true
    sleep 0.4
  fi
  mkdir -p "$INSTALLED_APP"
  rsync -a --delete "$APP_BUNDLE/" "$INSTALLED_APP/"
  codesign --verify --deep --strict "$INSTALLED_APP"
  echo "Updated installed app: $INSTALLED_APP"
fi

if [[ -d "$(dirname "$SUPPORT_BIN")" ]]; then
  cp "$ROOT_DIR/target/release/airlock" "${SUPPORT_BIN}.tmp.$$"
  chmod 755 "${SUPPORT_BIN}.tmp.$$"
  mv -f "${SUPPORT_BIN}.tmp.$$" "$SUPPORT_BIN"
  echo "Updated engine binary: $SUPPORT_BIN"
fi

if [[ "$RELAUNCH" -eq 1 ]]; then
  LAUNCH_TARGET="$APP_BUNDLE"
  if [[ -d "$INSTALLED_APP" ]]; then
    LAUNCH_TARGET="$INSTALLED_APP"
  fi
  echo "==> Relaunching ${LAUNCH_TARGET}..."
  pkill -x "$APP_NAME" || true
  sleep 0.4
  open "$LAUNCH_TARGET"
fi
