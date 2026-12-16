#!/usr/bin/env bash
# Build, sign, and (when Apple credentials are present) notarize tokenmaxx.app.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export AIRLOCK_VERSION="${AIRLOCK_VERSION:-${1:-}}"
if [[ -z "$AIRLOCK_VERSION" ]]; then
  if tag="$(git describe --tags --exact-match 2>/dev/null)"; then
    AIRLOCK_VERSION="${tag#v}"
  else
    echo "Pass a version or run this on a vX.Y.Z tag." >&2
    exit 1
  fi
fi
export AIRLOCK_VERSION

./scripts/build-mac-app.sh
APP="$ROOT/dist/tokenmaxx.app"
IDENTITY="${AIRLOCK_SIGNING_IDENTITY:-Developer ID Application: Arnav Das (Z4TS3CNN32)}"
./scripts/sign-mac-app.sh "$APP" "$IDENTITY"

DMG="$ROOT/dist/tokenmaxx-${AIRLOCK_VERSION}-arm64.dmg"
if [[ -n "${APPLE_ID:-}" && -n "${APPLE_APP_SPECIFIC_PASSWORD:-}" ]]; then
  xcrun notarytool submit "$DMG" --apple-id "$APPLE_ID" --password "$APPLE_APP_SPECIFIC_PASSWORD" --team-id "${APPLE_TEAM_ID:-Z4TS3CNN32}" --wait
  xcrun stapler staple "$DMG"
  xcrun stapler staple "$APP"
elif [[ -n "${ASC_KEY_ID:-}" && -n "${ASC_ISSUER_ID:-}" && -n "${ASC_KEY_P8_BASE64:-}" ]]; then
  key="$(mktemp)"
  trap 'rm -f "$key"' EXIT
  printf '%s' "$ASC_KEY_P8_BASE64" | base64 -d > "$key"
  xcrun notarytool submit "$DMG" --key "$key" --key-id "$ASC_KEY_ID" --issuer "$ASC_ISSUER_ID" --wait
  xcrun stapler staple "$DMG"
  xcrun stapler staple "$APP"
else
  echo "Apple notarization credentials are not set. The app is signed only."
  exit 0
fi

echo "==> codesign --verify --strict --deep"
codesign --verify --strict --deep --verbose=2 "$APP"
echo "==> spctl -a -vv"
spctl -a -vv --type execute "$APP"
echo "Notarized and stapled $DMG"
