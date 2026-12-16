#!/usr/bin/env bash
# Import MACOS_CERT_P12_BASE64 into a temporary keychain so codesign can see
# Developer ID Application: Arnav Das (Z4TS3CNN32). The p12 is legacy PBE.
# Never print the certificate, the password, or the keychain password.
set -euo pipefail

if [[ -z "${MACOS_CERT_P12_BASE64:-}" || -z "${MACOS_CERT_PASSWORD:-}" ]]; then
  echo "MACOS_CERT_P12_BASE64 and MACOS_CERT_PASSWORD are required." >&2
  exit 1
fi

workdir="$(mktemp -d)"
cleanup() { rm -rf "$workdir"; }
trap cleanup EXIT

printf '%s' "$MACOS_CERT_P12_BASE64" | base64 --decode > "$workdir/cert.p12"
export MACOS_CERT_PASSWORD
read_p12() {
  openssl pkcs12 -in "$workdir/cert.p12" -out "$workdir/cert.pem" -nodes "$@" \
    -passin env:MACOS_CERT_PASSWORD >/dev/null 2>"$workdir/openssl.err"
}
if ! read_p12 -legacy; then
  if ! read_p12; then
    echo "Could not read the Developer ID PKCS#12." >&2
    if ! grep -q -F -- "$MACOS_CERT_PASSWORD" "$workdir/openssl.err"; then
      cat "$workdir/openssl.err" >&2
    fi
    exit 1
  fi
fi
openssl pkcs12 -export -in "$workdir/cert.pem" -out "$workdir/modern.p12" \
  -passout env:MACOS_CERT_PASSWORD >/dev/null
rm -f "$workdir/cert.pem" "$workdir/cert.p12"

KEYCHAIN="${RUNNER_TEMP:-$workdir}/signing.keychain-db"
KEYCHAIN_PASSWORD="$(openssl rand -base64 24)"
security create-keychain -p "$KEYCHAIN_PASSWORD" "$KEYCHAIN"
security set-keychain-settings -lut 21600 "$KEYCHAIN"
security unlock-keychain -p "$KEYCHAIN_PASSWORD" "$KEYCHAIN"
security import "$workdir/modern.p12" -k "$KEYCHAIN" -P "$MACOS_CERT_PASSWORD" \
  -T /usr/bin/codesign -T /usr/bin/security >/dev/null
security set-key-partition-list -S apple-tool:,apple:,codesign: -s \
  -k "$KEYCHAIN_PASSWORD" "$KEYCHAIN" >/dev/null
existing="$(security list-keychains -d user | sed -e 's/^[[:space:]]*"//' -e 's/"[[:space:]]*$//')"
# shellcheck disable=SC2086
security list-keychains -d user -s "$KEYCHAIN" $existing >/dev/null

if ! security find-identity -v -p codesigning "$KEYCHAIN" | grep -q "Developer ID Application: Arnav Das (Z4TS3CNN32)"; then
  echo "The keychain has no Developer ID Application: Arnav Das (Z4TS3CNN32) identity." >&2
  exit 1
fi
echo "Developer ID Application identity is available to codesign."
