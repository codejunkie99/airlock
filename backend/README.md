# tokenmaxx API

Node service for license activation, gated downloads, the Polar webhook, and update feeds. The marketing site stays in `website/` on Vercel. This directory is the Railway service.

Railway project **tokenmaxx**, id `b46de2e5-de71-4de2-8e46-88b532916bdd`, environment **production**. The Redis service in that project is named **Redis**.

## Run

Entrypoint: `src/server.js`

Start command: `node src/server.js` (`npm start`)

Readiness: `GET /api/ready` returns only `{ "ok": true }` or `{ "ok": false }`. Railway uses this path.
Detailed health: `GET /api/health` returns 404 unless `Authorization: Bearer` matches `HEALTH_CHECK_TOKEN`. The detailed body lists check names and never the values.

Webhook: `POST /api/polar/webhook` (Standard Webhooks signature over the raw body)

The process listens on `0.0.0.0` and `PORT` (Railway sets `PORT`).

## Variables

`railway.json` wires these references. Do not paste secret values into the repo.

| Name | Reference |
| --- | --- |
| `REDIS_URL` | `${{Redis.REDIS_URL}}` |
| `LICENSE_TOKEN_PRIVATE_KEY` | `${{shared.LICENSE_TOKEN_PRIVATE_KEY}}` (32-byte Ed25519 seed, base64) |
| `DOWNLOAD_SIGNING_SECRET` | `${{shared.DOWNLOAD_SIGNING_SECRET}}` |
| `BLOB_READ_WRITE_TOKEN` | `${{shared.BLOB_READ_WRITE_TOKEN}}` |

Also set on the service, not as shared references: `POLAR_ACCESS_TOKEN`, `POLAR_WEBHOOK_SECRET`. Optional: `HEALTH_CHECK_TOKEN`, `API_BASE_URL` (default `https://api.tokenmaxx.pro`; set this to `https://` plus the Railway public domain only before that DNS name answers), `POLAR_ORG_ID`, `POLAR_PRODUCT_ID`, `POLAR_LICENSE_BENEFIT_ID`, `POLAR_ENVIRONMENT`, `POLAR_CUSTOMER_PORTAL_URL`, `SITE_URL`.

Missing required configuration makes `/api/ready` return 503. Do not put configuration check names on a public response.

Polar's webhook URL is `https://api.tokenmaxx.pro/api/polar/webhook`.

CORS allows only `https://tokenmaxx.pro` and `https://www.tokenmaxx.pro`.

## Abuse limits

Every route that reaches Polar or Blob storage on a caller's request is limited per IP address, and one ceiling covers all other routes. The readiness probe is never limited.

| Bucket | Routes | Limit per 10 minutes |
| --- | --- | --- |
| `checkout` | `POST /api/checkout` (the only method; a plain `GET` is 405) | 10 |
| `checkout-status` | `GET /api/checkout?checkout_id=`, `GET /api/checkout/session` | 600 |
| `activate` | `POST /api/license/activate`, `/api/license/deactivate` | 15 |
| `validate` | `POST /api/license/validate` | 60 |
| `download` | `GET /api/download/mac`, `/api/download/windows`, `/api/download/file`, `/api/update/*` | 120 |
| `claim` | `GET /api/license/claim` | 120 |
| `release` | `GET /api/release` | 120 |
| `global` | every other public route | 600 |

- `/api/ready` (Railway's probe) and `/api/polar/webhook` are outside the global ceiling. Webhooks arrive in bursts from Polar's own addresses and are authenticated by signature.
- The address is the one Railway's edge reports in `X-Real-IP`. If another proxy goes in front of the API, it has to set that header to the caller's address, or every caller behind it shares one limit.
- Only `POST` bodies to `/api/*` routes are read: 16 KiB, or 64 KiB for the webhook. Anything larger is a 413. Headers must arrive within 15 seconds and the whole request within 20 seconds; Node checks for expired connections every 5 seconds.
- The webhook signature check accepts at most three signatures and hashes the body once per key.
- Calls to Polar, Redis and Blob storage time out after 8 seconds. A Polar or Blob failure fails closed on licence routes; a download keeps working while Polar is unreachable.
- `checkout_id` must match `[A-Za-z0-9_-]{1,64}` and is encoded in the Polar request path.
- A licence key is accepted only in the JSON body, the `X-License-Key` header or `Authorization: Bearer`; not in the URL.
- Downloads and updates ask Polar whether the key is still granted, at most once per key per 5 minutes, so a refund whose webhook was missed still loses access. A refusal lasts a minute and is never written to the licence record, so a Polar configuration mistake cannot revoke customers. Only the webhook and validation paths mark a key revoked.
- The release manifest is kept in memory for 60 seconds after it is read from Blob storage.
- The update feed's download URL streams the file through `/api/download/file?stream=1`. Browser downloads still get a 302 to Blob storage. A streamed download has no overall time limit; it ends when nothing has moved for 60 seconds.
- `checkout-device:*` records are written for every checkout anyone creates and expire after 7 days. Records tied to a paid order (licence, receipt, claim) never expire.
