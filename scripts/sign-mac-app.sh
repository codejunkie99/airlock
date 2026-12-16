#!/usr/bin/env bash
# Sign a tokenmaxx.app that embeds Sparkle. Sign inside-out. Do not pass --deep.
# Developer ID + hardened runtime + timestamp when that identity is in the keychain.
# Ad-hoc otherwise, so a machine without the cert can still build. Gatekeeper
# assessment is always run; it is required only when AIRLOCK_REQUIRE_GATEKEEPER=1.
# release-mac.sh verifies Gatekeeper itself after stapling and does not sign again.
set -euo pipefail

APP="${1:-}"
if [[ -z "$APP" || ! -d "$APP" ]]; then
  echo "usage: $0 /path/to/tokenmaxx.app [identity]" >&2
  exit 2
fi

IDENTITY="${2:-${AIRLOCK_SIGNING_IDENTITY:-}}"
if [[ -z "$IDENTITY" ]]; then
  if security find-identity -v -p codesigning 2>/dev/null | grep -q "Developer ID Application: Arnav Das (Z4TS3CNN32)"; then
    IDENTITY="Developer ID Application: Arnav Das (Z4TS3CNN32)"
  else
    IDENTITY="-"
  fi
fi

FW="$APP/Contents/Frameworks/Sparkle.framework"
VER="$FW/Versions/B"
if [[ ! -d "$VER" && -d "$FW/Versions/A" ]]; then
  VER="$FW/Versions/A"
fi

sign_one() {
  local target="$1"
  if [[ ! -e "$target" ]]; then
    echo "missing sign target: $target" >&2
    exit 1
  fi
  if [[ "$IDENTITY" == "-" ]]; then
    codesign --force --sign - "$target"
  else
    codesign --force --sign "$IDENTITY" --options runtime --timestamp \
      --preserve-metadata=identifier,entitlements "$target"
  fi
}

echo "Signing identity: $IDENTITY"
if [[ -d "$VER/XPCServices/Installer.xpc" ]]; then
  sign_one "$VER/XPCServices/Installer.xpc"
fi
if [[ -d "$VER/XPCServices/Downloader.xpc" ]]; then
  # The app is not sandboxed, so SUEnableDownloaderService is unset.
  # The XPC bundle is still inside Sparkle.framework and must be signed.
  sign_one "$VER/XPCServices/Downloader.xpc"
fi
if [[ -e "$VER/Autoupdate" ]]; then
  sign_one "$VER/Autoupdate"
fi
if [[ -d "$VER/Updater.app" ]]; then
  sign_one "$VER/Updater.app"
fi
if [[ -d "$FW" ]]; then
  sign_one "$FW"
fi

if [[ -e "$APP/Contents/Resources/bin/airlock" ]]; then
  sign_one "$APP/Contents/Resources/bin/airlock"
fi
ENTITLEMENTS="$(cd "$(dirname "$0")/.." && pwd)/macos/entitlements.plist"
if [[ "$IDENTITY" == "-" ]]; then
  codesign --force --sign - "$APP"
else
  codesign --force --sign "$IDENTITY" --options runtime --timestamp \
    --entitlements "$ENTITLEMENTS" "$APP"
fi

echo "==> codesign --verify --strict --deep"
codesign --verify --strict --deep --verbose=2 "$APP"

echo "==> spctl -a -vv"
set +e
spctl -a -vv --type execute "$APP"
spctl_status=$?
set -e
if [[ "${AIRLOCK_REQUIRE_GATEKEEPER:-0}" == "1" && "$spctl_status" -ne 0 ]]; then
  echo "Gatekeeper rejected $APP" >&2
  exit "$spctl_status"
fi
if [[ "$spctl_status" -ne 0 ]]; then
  echo "spctl did not accept this build. That is expected before notarization, or for an ad-hoc signature."
fi
