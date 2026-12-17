#!/usr/bin/env bash
# Confirm the site and the API are ready for the owner purchase.
# Prints pass/fail and HTTP status only. Never prints secret values.
set -euo pipefail

SITE="${1:-https://tokenmaxx.pro}"
API="${2:-${TOKENMAXX_API:-https://api.tokenmaxx.pro}}"
SITE="${SITE%/}"
API="${API%/}"
fail=0
BODY="$(mktemp)"
trap 'rm -f "$BODY"' EXIT

say() { printf '%s\n' "$1"; }

need() {
  local name="$1"
  local got="$2"
  local want="$3"
  if [[ "$got" == "$want" ]]; then
    say "pass  $name  HTTP $got"
  else
    say "fail  $name  HTTP $got (wanted $want)"
    fail=1
  fi
}

code() {
  curl -s -o "$BODY" -w '%{http_code}' "$@" || echo 000
}

health_code="$(code "$API/api/health")"
need "GET /api/health without a token" "$health_code" "200"
if [[ "$health_code" == "200" || "$health_code" == "503" ]]; then
  BODY="$BODY" node -e '
    const fs = require("fs");
    const body = fs.readFileSync(process.env.BODY, "utf8");
    let data;
    try { data = JSON.parse(body); } catch { console.log("fail  health body is not JSON"); process.exit(2); }
    if (Object.hasOwn(data, "checks") || body.includes("whsec_") || /Bearer [A-Za-z0-9]/.test(body)) {
      console.log("fail  public health response exposes configuration or a secret");
      process.exit(2);
    }
    if (!data.ok) process.exit(2);
  ' || fail=1
fi
ready_code="$(code "$API/api/ready")"
need "GET /api/ready" "$ready_code" "200"
if [[ -n "${TOKENMAXX_HEALTH_TOKEN:-}" ]]; then
  header_file="$(mktemp)"
  chmod 600 "$header_file"
  printf 'Authorization: Bearer %s\n' "$TOKENMAXX_HEALTH_TOKEN" > "$header_file"
  detail_code="$(code -H "@${header_file}" "$API/api/health")"
  rm -f "$header_file"
  need "GET /api/health with a token" "$detail_code" "200"
  if [[ "$detail_code" == "200" || "$detail_code" == "503" ]]; then
    BODY="$BODY" node -e '
      const fs = require("fs");
      const body = fs.readFileSync(process.env.BODY, "utf8");
      let data;
      try { data = JSON.parse(body); } catch { console.log("fail  health body is not JSON"); process.exit(2); }
      const checks = Array.isArray(data.checks) ? data.checks : [];
      for (const item of checks) {
        const mark = item.ok ? "pass" : "fail";
        console.log(mark + "  env " + item.name);
      }
      if (body.includes("whsec_") || /Bearer [A-Za-z0-9]/.test(body)) {
        console.log("fail  health response looks like it includes a secret");
        process.exit(2);
      }
      if (!data.ok) process.exit(2);
    ' || fail=1
  fi
fi

need "GET /api/download/mac without a key" "$(code "$API/api/download/mac")" "401"
need "GET /api/update/appcast.xml without a key" "$(code "$API/api/update/appcast.xml")" "401"
need "POST /api/polar/webhook without a signature" "$(code -X POST "$API/api/polar/webhook")" "403"
need "GET /tokenmaxx-1.0.0-arm64.dmg" "$(code -o /dev/null "$SITE/tokenmaxx-1.0.0-arm64.dmg")" "404"
need "GET /tokenmaxx-Windows-x64.zip" "$(code -o /dev/null "$SITE/tokenmaxx-Windows-x64.zip")" "404"

success_code="$(code "$SITE/success")"
need "GET /success" "$success_code" "200"
if [[ "$success_code" == "200" ]]; then
  if grep -q 'tokenmaxx-1.0.0-arm64.dmg\|tokenmaxx-Windows-x64.zip\|href="tokenmaxx-' "$BODY"; then
    say "fail  /success still names a public installer"
    fail=1
  else
    say "pass  /success has no direct installer link"
  fi
fi

if [[ "$fail" -ne 0 ]]; then
  say "preflight failed"
  exit 1
fi
say "preflight passed"
