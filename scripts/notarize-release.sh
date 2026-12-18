#!/usr/bin/env bash
# Notarize the signed app, staple it, rebuild the disk image from that app,
# then notarize and staple the disk image. Sparkle must sign this final image.
# Do not leave a notarization zip in dist/. The publisher treats every zip there
# as the Windows build. The Windows asset is copied into dist/ after this script.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="${AIRLOCK_VERSION:-}"
VERSION="${VERSION#v}"
if [[ -z "$VERSION" ]]; then
  echo "Set AIRLOCK_VERSION (for example 1.0.0)." >&2
  exit 1
fi
for name in APPLE_ID APPLE_APP_SPECIFIC_PASSWORD APPLE_TEAM_ID; do
  if [[ -z "${!name:-}" ]]; then
    echo "$name is not set." >&2
    exit 1
  fi
done

APP="$ROOT/dist/tokenmaxx.app"
DMG="$ROOT/dist/tokenmaxx-${VERSION}-arm64.dmg"
if [[ ! -d "$APP" ]]; then
  echo "Missing $APP" >&2
  exit 1
fi
if [[ ! -f "$DMG" ]]; then
  echo "Missing $DMG" >&2
  exit 1
fi

submit() {
  echo "==> notarytool submit $(basename "$1")"
  xcrun notarytool submit "$1" \
    --apple-id "$APPLE_ID" \
    --password "$APPLE_APP_SPECIFIC_PASSWORD" \
    --team-id "$APPLE_TEAM_ID" \
    --wait
}

zipdir="$(mktemp -d -t tokenmaxx-notarize)"
zip="$zipdir/tokenmaxx.zip"
staging=""
cleanup() {
  rm -rf "$zipdir"
  if [[ -n "$staging" ]]; then
    rm -rf "$staging"
  fi
}
trap cleanup EXIT

ditto -c -k --keepParent "$APP" "$zip"
submit "$zip"
echo "==> stapler staple app"
xcrun stapler staple "$APP"
xcrun stapler validate "$APP"
echo "==> codesign --verify --strict --deep"
codesign --verify --strict --deep --verbose=2 "$APP"
echo "==> spctl -a -vv --type execute"
spctl -a -vv --type execute "$APP"

echo "==> rebuild disk image from the stapled app"
staging="$(mktemp -d)"
cp -R "$APP" "$staging/"
ln -s /Applications "$staging/Applications"
rm -f "$DMG"
hdiutil create -volname tokenmaxx -srcfolder "$staging" -ov -format UDZO "$DMG" >/dev/null
hdiutil verify "$DMG" >/dev/null
submit "$DMG"
echo "==> stapler staple dmg"
xcrun stapler staple "$DMG"
xcrun stapler validate "$DMG"
if [[ -n "${GITHUB_ENV:-}" ]]; then
  echo "AIRLOCK_NOTARIZED=1" >> "$GITHUB_ENV"
fi
(
  cd "$ROOT/dist"
  files=("tokenmaxx-${VERSION}-arm64.dmg")
  if [[ -f airlock-macos-arm64 ]]; then
    files+=(airlock-macos-arm64)
  fi
  shasum -a 256 "${files[@]}" > SHA256SUMS.txt
)
echo "==> SHA256SUMS of the stapled disk image"
cat "$ROOT/dist/SHA256SUMS.txt"
echo "Notarized and stapled $DMG"
