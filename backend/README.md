# tokenmaxx API

Node service for license activation, gated downloads, the Polar webhook, and update feeds. The marketing site stays in `website/` on Vercel. This directory is the Railway service.

Railway project **tokenmaxx**, id `b46de2e5-de71-4de2-8e46-88b532916bdd`, environment **production**. The Redis service in that project is named **Redis**.

## Run

Entrypoint: `src/server.js`

Start command: `node src/server.js` (`npm start`)

Health: `GET /api/health` returns only `{ "ok": true }` or `{ "ok": false }` unless `Authorization: Bearer` matches `HEALTH_CHECK_TOKEN`. The detailed body lists check names and never the values. `GET /api/ready` returns the same bare readiness result. Railway health-checks `/api/health`.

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

Missing required configuration makes `/api/health` and `/api/ready` return 503. Do not put configuration check names on a public response.

Polar's webhook URL is `https://api.tokenmaxx.pro/api/polar/webhook`.

CORS allows only `https://tokenmaxx.pro` and `https://www.tokenmaxx.pro`.
