# Shipping tokenmaxx

The marketing site is the `website/` directory. Production is the Vercel project `tokenmaxx` (`prj_dIcYU0R2ZeAmGJCjR6bs6QuNUsQu`) on team `serein-az`, root directory `website`. Do not connect Vercel Git from this repo until you mean to; a deploy of an old `main` would roll the live site back.

The license API is `backend/`. It runs on Railway project **tokenmaxx** (`b46de2e5-de71-4de2-8e46-88b532916bdd`), environment **production**. See `backend/README.md`.

## Deploy the site from Git

1. Vercel → team serein-az → project tokenmaxx → Settings → Git.
2. Connect GitHub `codejunkie99/airlock`.
3. Root directory: `website`. Production branch: `main`.
4. Leave framework preset as Other. `/api/*` on the site redirects to `https://api.tokenmaxx.pro`, except `/api/geo`, the Vercel function that returns the visitor country for pricing.

Until that connection exists, deploy by hand from `main` with the Vercel CLI, root `website`.

## Deploy the API on Railway

1. Service root directory: `backend`. Builder: Dockerfile. Start command: `node src/server.js`.
2. Health check path: `/api/ready`. Entrypoint: `backend/src/server.js`. `/api/health` stays closed unless the request carries `HEALTH_CHECK_TOKEN`.
3. `backend/railway.json` references Redis and the shared variables. Do not paste values into the repo.
   - `REDIS_URL` = `${{Redis.REDIS_URL}}` (Redis service named Redis)
   - `LICENSE_TOKEN_PRIVATE_KEY` = `${{shared.LICENSE_TOKEN_PRIVATE_KEY}}`
   - `DOWNLOAD_SIGNING_SECRET` = `${{shared.DOWNLOAD_SIGNING_SECRET}}`
   - `BLOB_READ_WRITE_TOKEN` = `${{shared.BLOB_READ_WRITE_TOKEN}}`
4. Set `POLAR_ACCESS_TOKEN` and `POLAR_WEBHOOK_SECRET` on the service. Missing required configuration makes `/api/ready` return 503.
5. Point `api.tokenmaxx.pro` at the service. Until that name answers, set `API_BASE_URL` to `https://` plus the Railway public domain so signed download links use a host that responds. Leave `API_BASE_URL` unset once `https://api.tokenmaxx.pro` is the public host.
6. In Polar, set the webhook to `https://api.tokenmaxx.pro/api/polar/webhook`. The service checks the signature against the raw body.

## Ship an update

1. Set the secrets below. A tag build without them does not publish an installer.
2. Tag `vX.Y.Z` (semver, greater than the last tag). `CFBundleVersion` and `CFBundleShortVersionString` are that version with the leading `v` removed, so they increase when tags do.
3. The macOS release job signs with Developer ID, notarizes, staples, runs Sparkle `sign_update`, and `website/scripts/upload-release.mjs` uploads the dmg plus `releases/latest.json` to the private Blob store `tokenmaxx-releases`. The API reads that manifest from Blob. Installed copies that already have a license pick it up from `https://api.tokenmaxx.pro/api/update/appcast.xml`.
4. The same tag runs the Windows job on `windows-latest`. It builds `x86_64-pc-windows-msvc` and publishes `tokenmaxx-<version>-windows-x64.zip` on the GitHub Release (`airlock.exe`, `QUICKSTART.txt`, and `THIRD_PARTY_LICENSES.txt`). The macOS job downloads that zip into `dist/` before the Blob upload. The publisher accepts only that file name, stores it on `manifest.windows`, and `/api/release` then reports `windows: true` so `/success` and `/download` show the Windows button. A manual run can set `platforms` to `windows-only`: the macOS sign and notarize job is skipped, and the Windows job attaches the zip and merges it onto the current manifest without replacing the Mac disk image.

People on the old ad-hoc 1.0.0 build cannot Sparkle-update. They download once from the success page after buying, then later builds update themselves.

## Mac signing

Export the Developer ID Application certificate for Arnav Das (team `Z4TS3CNN32`):

1. Keychain Access → login → My Certificates → "Developer ID Application: Arnav Das (Z4TS3CNN32)".
2. Reveal the private key. Export both as a `.p12`. Set an export password.
3. `base64 < Certificates.p12 | pbcopy` and store it as `MACOS_CERT_P12_BASE64`. The export password is `MACOS_CERT_PASSWORD`.

Notarization, pick one:

- Apple ID: `APPLE_ID` and `APPLE_APP_SPECIFIC_PASSWORD` (appleid.apple.com → app-specific password), plus `APPLE_TEAM_ID=Z4TS3CNN32`.
- Or App Store Connect API: `ASC_KEY_ID`, `ASC_ISSUER_ID`, and `ASC_KEY_P8_BASE64` (base64 of the `.p8`).

Local equivalent, after the app is built:

```bash
./scripts/release-mac.sh
```

That script signs with the keychain identity, notarizes, staples, then runs `codesign --verify --strict --deep` and `spctl -a -vv`.

Keys:

```bash
./scripts/gen-keys.sh
```

`scripts/gen-keys.sh` is for a future rotation only. Do not run it now. The private halves are already in Railway (`LICENSE_TOKEN_PRIVATE_KEY`) and GitHub Actions (`SPARKLE_ED_PRIVATE_KEY`). Running the script would write new public keys that do not match those secrets. The public keys already in the repo are the ones that match: `licensing/license-token-public.b64`, `macos/SUPublicEDKey`, and `tokenPublicKey` in `LicenseStore.swift`.

The app is not sandboxed (`com.apple.security.app-sandbox` is not set). `SUEnableInstallerLauncherService` is YES. `SUEnableDownloaderService` is omitted on purpose.

## Secrets

Set these on the Railway service unless noted. `railway.json` already references the shared variables and Redis. Do not print the values.

| Name | Where | If missing |
| --- | --- | --- |
| `REDIS_URL` | Railway, `${{Redis.REDIS_URL}}` | License, download, webhook, and update routes return 503. |
| `POLAR_ACCESS_TOKEN` | Railway service | Checkout creation returns 503. Nothing is sold from the API. |
| `POLAR_WEBHOOK_SECRET` | Railway service | `POST /api/polar/webhook` returns 503. Refunds are not applied until this is set. |
| `POLAR_ORG_ID` | Railway, optional | Defaults to Serein `9966c546-d05b-4d81-9173-fcf8bc053220`. |
| `POLAR_PRODUCT_ID` | Railway, optional | Defaults to production `46a832d9-3ecd-4ae8-835b-13d0c5a636f2` ($3.99). Sandbox product is `7dc5f009-57be-4f19-b237-2a1c0ca4bd76`. |
| `POLAR_LICENSE_BENEFIT_ID` | Railway, optional | Defaults to the tokenmaxx license benefit `20d437c6-27d9-4327-af4a-84b6bd449698`. A key for another product in the same org is rejected. Sandbox benefit is `854a08a2-0d0d-4316-83d6-4744287724bd`. |
| `POLAR_ENVIRONMENT` | Railway, optional | `sandbox` or omit for production. |
| `BLOB_READ_WRITE_TOKEN` | Railway shared `${{shared.BLOB_READ_WRITE_TOKEN}}`, and GitHub Actions | Download and update URLs return 503. No installer bytes are returned. |
| `DOWNLOAD_SIGNING_SECRET` | Railway shared `${{shared.DOWNLOAD_SIGNING_SECRET}}` | Signed download URLs are not issued (503). |
| `LICENSE_TOKEN_PRIVATE_KEY` | Railway shared `${{shared.LICENSE_TOKEN_PRIVATE_KEY}}` | Activate and validate return 503. This is the 32-byte Ed25519 seed, base64. Do not rotate it with `scripts/gen-keys.sh`. |
| `API_BASE_URL` | Railway, optional | Defaults to `https://api.tokenmaxx.pro`. Set it to the Railway hostname only before that DNS name answers. |
| `SPARKLE_ED_PRIVATE_KEY` | GitHub Actions | `sign_update` cannot sign the dmg, so the appcast has no `sparkle:edSignature` and Sparkle will reject the update. |
| `MACOS_CERT_P12_BASE64`, `MACOS_CERT_PASSWORD`, `APPLE_TEAM_ID` | GitHub Actions | The tag job cannot sign or notarize. |
| `APPLE_ID` + `APPLE_APP_SPECIFIC_PASSWORD`, or `ASC_KEY_ID` + `ASC_ISSUER_ID` + `ASC_KEY_P8_BASE64` | GitHub Actions | Notarization does not run. |
| `POLAR_CUSTOMER_PORTAL_URL` | Railway, optional | Defaults to `https://polar.sh/serein/portal`. |
| Windows code-signing cert | GitHub Actions, optional | Windows artifacts stay unsigned. SmartScreen steps stay on the success page. |

No Polar sandbox token was available in this environment, so a live sandbox purchase was not run. With `POLAR_ENVIRONMENT=sandbox`, `POLAR_ACCESS_TOKEN` from the sandbox org, `POLAR_PRODUCT_ID=7dc5f009-57be-4f19-b237-2a1c0ca4bd76`, and `POLAR_LICENSE_BENEFIT_ID=854a08a2-0d0d-4316-83d6-4744287724bd`, card `4242 4242 4242 4242` completes a sandbox checkout.

## Protect the release job

`release.yml` starts on any pushed `v*` tag and loads the signing secrets. The workflow now uses a read-only GitHub token, does not leave that token on the runner, and pins every action to a commit. Two settings need the repository's admin, and are not in this file:

1. In Settings, Environments, create `release`, add a required reviewer, and allow only `v*` tags to deploy to it. Then add `environment: release` to the `build-macos-arm64` job. A workflow changed to drop that line gets no environment secrets. The reviewer cannot be the account that pushed the tag, so use a second account.
2. In Settings, Rules, Rulesets, add a rule that only the owner can create tags matching `v*`.

Run `scripts/gen-keys.sh` only in your own terminal. It writes new private keys to files under your home directory and never prints them.

## Engine licence gate

The Rust engine is what an AI agent drives, so the paid gate lives there as well as in the app window.

- **Enforced:** in release builds on macOS, `airlock mcp`, `airlock proxy`, `airlock run` and `airlock batch` exit with status 78 and print `tokenmaxx is not activated on this Mac. Open tokenmaxx and enter your license key.` unless `~/Library/Application Support/Airlock/license.token` holds two statements that verify against the key in `licensing/license-token-public.b64`: the grace token (five lines ending in `granted`, naming the same device id as the file, not expired) and a binding of that grant to one hardware id. The engine reads this Mac's hardware id from IOKit itself (SHA-256 of a prefix and the platform UUID, the value the app sends as `hardware_id`), so a token file copied to another Mac is refused. An expired token gets its own message that says to open tokenmaxx to renew it.
- **Not enforced:** every other command (`status`, `doctor`, `policy`, `install`, `checkpoint`, `usage-scan`, and the rest of what the app calls) always runs, so the app can activate and recover. Debug builds (`cargo build`, `cargo test`) never check, on any platform. Nothing in the environment skips the check. `AIRLOCK_LICENSE_TOKEN_FILE` only selects which file is read, and that file still has to verify on this Mac. The licence belongs to the Mac's user: `AIRLOCK_HOME` moves the data directory, not the token file.
- **Who writes the token file:** only the app. It writes the file after each successful activation or validation that carries a hardware binding (at launch, then every 4 hours while it runs), and at every launch from a stored license that has one. It replaces the file in one step with mode `0600` and deletes it whenever the key is cleared. The file holds the signed token, its signature, the device id, the signed binding and its signature. It never holds the license key. The engine reads it only when a gated command starts.
- **Licenses from before hardware binding:** a license activated with app version 1.0.3 or earlier has no binding. After upgrading, the app validates online once and receives one; the engine runs from then. Until then it refuses.
- **Developing and benchmarking:** a release binary needs an activated tokenmaxx on that Mac. Use a debug build for scripts and benchmarks (`cargo build`, then `./target/debug/airlock ...`). CI checks the MCP schema with the debug binary and asserts that the release binary refuses.

Moving a license to another Mac: choose **Deactivate** in tokenmaxx on the old Mac first, then activate on the new one. The server binds a license to one device id and one hardware id, and binds a hardware id only once: a request that saw no binding cannot overwrite one made in the meantime, so two Macs cannot bind the same license at once. A Keychain record carried over by Migration Assistant, or a logic board replacement, presents a different hardware id and is refused with `device_mismatch`. To release such a license, clear `device_id`, `activation_id` and `hardware_id` on its `lic:<sha256(key)>` record in Redis, after making sure Polar no longer counts an activation for the key.

## Bypass audit

| Path | Status |
| --- | --- |
| Public `/tokenmaxx-1.0.0-arm64.dmg` and `/tokenmaxx-Windows-x64.zip` | Closed in code. The files are deleted and are not redirected. After the next deploy they 404. Homepage, research, and success do not link to them. |
| Shared download link | Closed in code for the gate URL: HMAC, 5-minute TTL, bound to the key hash and device id, re-checked for revocation on use. Residual: after the gate redirects, the Blob URL itself can be replayed until that same 5-minute TTL, including for a few minutes after a refund. |
| Key sharing | Closed in code once a device is bound: Polar activation limit is 1, and the server refuses a second device id and a second hardware id. The app sends a hardware id derived from the Mac's platform UUID, and the app and the server both refuse a Keychain record that was activated on other hardware. Residuals: before the first activation, another person with the key can activate it, and a modified client can send the first Mac's device and hardware ids. |
| Running the engine without a license | Closed in code for the shipped engine. Release builds of the engine on macOS refuse `mcp`, `proxy`, `run` and `batch` until `~/Library/Application Support/Airlock/license.token` holds a token signed by the license server that has not expired. The app writes that file after every successful activation or validation and deletes it when the key is cleared. No environment variable or flag skips the check. Residuals: debug builds and non-macOS builds have no check, the Windows engine is not gated because nothing writes the token file there, a determined person can patch the binary, a token file copied to another Mac works there until it expires (7 days at most), and a server or proxy that is already running is not stopped when the license ends. See "Engine licence gate" below. |
| Offline edit or patched app | Closed in code for editing the grace token: it is Ed25519-signed, and the app and the engine both reject a bad signature, a token issued for another device id, and an expired `valid_until` (7 days). Residual: a determined person can patch the binary to skip the check, and setting the clock back makes an expired token look current again. Hardened runtime, notarization, and server-gated updates raise that cost. They do not make a desktop app uncrackable. |
| Refund or chargeback | Closed in code when `POLAR_WEBHOOK_SECRET` and `REDIS_URL` are set: `order.refunded`, refund events, and `benefit_grant.revoked` mark the key revoked and the next validate returns 403. The app then clears the key and deletes the engine's token file, so the engine refuses to start the next time an agent runs it. Closed by config until those secrets exist (the webhook returns 503 and does not pretend to record the refund). Residual: a Mac that never reaches the server keeps working until its token expires, at most 7 days. |
| Webhook spoofing | Closed in code. The Standard Webhooks signature is required. A bad signature returns 403. |
| Update feed | Closed in code. `/api/update/appcast.xml` and the JSON feed return 401 without a valid key bound to that device. The feed hands out a streamed `download/file` URL, so the updater's licence headers never reach Blob storage. |
| API abuse | Closed in code for the application layer. Per IP: activate 15, validate 60, deactivate 15, download, update and file 120, claim 120, checkout creation 10 (POST only), checkout status 600, release 120, and 600 requests across every other public route, each per 10 minutes. `/api/ready` and `/api/polar/webhook` are outside that ceiling. Only POST bodies to API routes are read (16 KiB, 64 KiB for the webhook) and at most three webhook signatures are checked per request. Residual: nothing at the network edge; a volumetric flood still needs a CDN or WAF in front of `api.tokenmaxx.pro`. |

## Owner acceptance test

Nothing is launched until you buy tokenmaxx yourself and the path below works. Do this only after this pull request is merged, the Railway variables above are attached, a release is in the private Blob store, and you have deployed `main`. Run `./scripts/preflight.sh` first. It checks `https://api.tokenmaxx.pro` and `https://tokenmaxx.pro`. It must print `preflight passed` and must not print any secret.

1. Open https://tokenmaxx.pro and choose **Buy**. You should land on Polar checkout with a one-time price of **$3.99**.
2. Pay with your own card. You should return to `https://tokenmaxx.pro/success?checkout_id=...` and see a license key that starts with `TMX-`. Copy it.
3. Use the Mac download button on that page, then the Windows one. Each should download a file from a short-lived signed URL. You should not see a link to `/tokenmaxx-1.0.0-arm64.dmg` or `/tokenmaxx-Windows-x64.zip`. If no Windows build has been uploaded yet, that button shows an error and does not download a public file.
4. Install the Mac disk image (drag tokenmaxx to Applications) and the Windows download. Open tokenmaxx. The first screen should be the activation screen, not the main window. Before activating, run `"/Applications/tokenmaxx.app/Contents/Resources/bin/airlock" run "echo hi"` in Terminal. It should print `tokenmaxx is not activated on this Mac. Open tokenmaxx and enter your license key.` and `echo $?` should print `78`.
5. In Settings, the row should read **tokenmaxx License**. Paste the key from the purchase email. The field accepts the key Polar issued, including `TMX-` followed by the rest of the key. Save. You should see **License active on this Mac.** Run the same engine command again. It should print `hi`, and `ls -l "$HOME/Library/Application Support/Airlock/license.token"` should show `-rw-------`.
6. Install on a second computer and paste the same key. Activation should be refused, and the first Mac should stay activated.
7. Open `https://tokenmaxx.pro/tokenmaxx-1.0.0-arm64.dmg` and `https://tokenmaxx.pro/tokenmaxx-Windows-x64.zip` directly. Both should be **404**.
8. On the activated Mac, choose **Check now** in Settings. If the installed build is older than the release in Blob, Sparkle should offer that newer version. If you are already on that version, it should say you are up to date, not offer a file from the website.
9. In the Polar dashboard, refund that order. Leave the Mac online and open tokenmaxx again, or press Save with the same key. You should see the license rejected as revoked and the app back on the activation screen. Run the engine command from step 4 once more. It should refuse again. The 7-day grace period applies only while the Mac cannot reach the server. An online check after the refund locks immediately.

Do not announce the product, post about it, or start any marketing from this checklist.

## Windows

`scripts/package-windows.py` builds `tokenmaxx-<version>-windows-x64.zip` from `target/release/airlock.exe`. Buyers unzip it and follow `QUICKSTART.txt`: save the `TMX-` key with `airlock.exe policy set --license-key`, then `airlock.exe install --with-rules`. The success page tells unsigned buyers about SmartScreen. The tao/wry `tokenmaxx.exe` GUI source is not in this repo. Windows update checks still use `/api/update/windows/{arch}/{version}`.
