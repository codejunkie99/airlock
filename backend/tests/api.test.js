import assert from "node:assert/strict";
import { createHash, createHmac } from "node:crypto";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { readLimitedBody } from "../src/server.js";
import {
  apiOrigin,
  createMemoryStore,
  handle,
  openStore,
  PRICE_STEPS,
  priceForSales,
  publicKeyFromSeed,
  signLicenseToken,
  verifyLicenseToken,
  verifyWebhook,
} from "../src/app.js";

const SEED = Buffer.alloc(32, 7).toString("base64");
const SECRET = "whsec_" + Buffer.from("test-webhook-secret-32b-pad!!").toString("base64");
const DOWNLOAD_SECRET = "download-signing-secret";

function polarMock(state) {
  return {
    async activate({ key, deviceId }) {
      if (key === "missing-key") return { status: 404, json: { error: "ResourceNotFound" } };
      if (state.activations >= 1 && state.device !== deviceId) return { status: 403, json: { error: "NotPermitted" } };
      state.activations += 1;
      state.device = deviceId;
      return { status: 200, json: { id: "act-1", license_key_id: "lk-1", license_key: { id: "lk-1", status: "granted", benefit_id: "20d437c6-27d9-4327-af4a-84b6bd449698" } } };
    },
    async validate({ key, deviceId }) {
      if (state.revoked) return { status: 403, json: { error: "NotPermitted" } };
      if (key === "missing-key") return { status: 404, json: {} };
      if (state.device && deviceId && state.device !== deviceId) return { status: 404, json: {} };
      return { status: 200, json: { status: "granted", license_key_id: "lk-1", license_key: { id: "lk-1", benefit_id: "20d437c6-27d9-4327-af4a-84b6bd449698", status: "granted" } } };
    },
    async deactivate() {
      state.activations = 0;
      state.device = null;
      return { status: 204, json: null };
    },
    async getLicenseKey(id) {
      if (state.revoked || id === "lk-revoked") return { status: 200, json: { id, key: "REVOKED-KEY", status: "revoked" } };
      return { status: 200, json: { id, key: "GOOD-KEY", status: "granted", benefit_id: "20d437c6-27d9-4327-af4a-84b6bd449698" } };
    },
    async createCheckout() {
      return { status: 200, json: { id: "chk_1", url: "https://buy.polar.sh/test" } };
    },
    async getCheckout() {
      return { status: 200, json: { status: "succeeded", customer_id: "cus_1" } };
    },
    async listKeys() {
      return { status: 200, json: { items: [{ id: "lk-1", key: "GOOD-KEY", status: "granted" }] } };
    },
    async revokeKey() {
      state.revoked = true;
      return { status: 200, json: { status: "revoked" } };
    },
    async countSales() {
      return { status: 200, json: { items: [], pagination: { total_count: state.sold ?? 0 } } };
    },
    async getProduct() {
      return { status: 200, json: { prices: state.prices ?? [{ id: "pr_usd", amount_type: "fixed", price_currency: "usd", price_amount: 399, is_archived: false }] } };
    },
    async setPrices(prices) {
      state.patched = prices;
      return { status: 200, json: {} };
    },
  };
}

function ctx(extra = {}) {
  const state = { activations: 0, device: null, revoked: false };
  return {
    store: createMemoryStore(),
    polar: polarMock(state),
    state,
    env: {
      LICENSE_TOKEN_PRIVATE_KEY: SEED,
      DOWNLOAD_SIGNING_SECRET: DOWNLOAD_SECRET,
      POLAR_WEBHOOK_SECRET: SECRET,
      ...extra.env,
    },
    now: extra.now,
  };
}

async function webhook(c, id, payload) {
  const raw = JSON.stringify(payload);
  const ts = String(Math.floor(Date.now() / 1000));
  const key = Buffer.from(SECRET.slice(6), "base64");
  const sig = createHmac("sha256", key).update(`${id}.${ts}.${raw}`).digest("base64");
  return handle({
    method: "POST",
    url: "/api/polar/webhook",
    headers: { "webhook-id": id, "webhook-timestamp": ts, "webhook-signature": `v1,${sig}` },
    rawBody: raw,
  }, c);
}

async function call(c, method, pathname, { body, headers, query } = {}) {
  const q = query ? `?${new URLSearchParams(query)}` : "";
  return handle({ method, url: pathname + q, headers: headers || {}, body: body || {}, ip: "127.0.0.1" }, c);
}

test("valid key activates, validates, and returns a signed grace token", async () => {
  const c = ctx();
  const activated = await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  assert.equal(activated.status, 200);
  assert.equal(activated.json.ok, true);
  assert.equal(activated.json.activation_id, "act-1");
  const pub = publicKeyFromSeed(SEED);
  assert.equal(verifyLicenseToken(pub, activated.json.token, activated.json.signature), true);
  const validated = await call(c, "POST", "/api/license/validate", {
    body: { key: "GOOD-KEY", device_id: "dev-a", activation_id: "act-1" },
  });
  assert.equal(validated.status, 200);
  assert.equal(validated.json.status, "granted");
});

test("missing key is 401", async () => {
  const c = ctx();
  const res = await call(c, "POST", "/api/license/activate", { body: { device_id: "dev-a" } });
  assert.equal(res.status, 401);
  assert.equal(res.json.error, "missing_key");
});

test("invalid key is 401", async () => {
  const c = ctx();
  const res = await call(c, "POST", "/api/license/activate", { body: { key: "missing-key", device_id: "dev-a" } });
  assert.equal(res.status, 401);
  assert.equal(res.json.error, "invalid_key");
});

test("second device is rejected by the server", async () => {
  const c = ctx();
  const first = await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  assert.equal(first.status, 200);
  c.polar.activate = async () => ({ status: 200, json: { id: "act-2" } });
  const second = await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-b" } });
  assert.equal(second.status, 403);
  assert.equal(second.json.error, "device_mismatch");
});

test("expired signed download URL is 403 and a fresh URL is tied to the key", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "airlock-dl-"));
  await writeFile(path.join(dir, "tokenmaxx.dmg"), "dmg-bytes");
  const c = ctx({ env: { LOCAL_RELEASE_DIR: dir } });
  c.manifest = {
    version: "1.0.1",
    mac: { blob_path: "releases/tokenmaxx.dmg", filename: "tokenmaxx.dmg", sha256: "abc", size: 9, signed: true, notarized: true, ed_signature: "sig" },
  };
  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  const issued = await call(c, "GET", "/api/download/mac", { headers: { "x-license-key": "GOOD-KEY", "x-airlock-device-id": "dev-a" } });
  assert.equal(issued.status, 200);
  assert.match(issued.json.url, /kh=/);
  const issuedUrl = new URL(issued.json.url);
  const file = await handle({
    method: "GET",
    url: issuedUrl.pathname + issuedUrl.search,
    headers: {},
  }, { ...c, now: () => Math.floor(Date.now() / 1000) + 1000 });
  assert.equal(file.status, 403);
  assert.equal(file.json.error, "expired_url");
  const fresh = await handle({ method: "GET", url: issuedUrl.pathname + issuedUrl.search, headers: {} }, c);
  assert.equal(fresh.status, 200);
  assert.equal(Buffer.from(fresh.raw).toString(), "dmg-bytes");
  await rm(dir, { recursive: true, force: true });
});

test("webhook with a bad signature is 403", async () => {
  const c = ctx();
  const res = await handle({
    method: "POST",
    url: "/api/polar/webhook",
    headers: { "webhook-id": "msg_1", "webhook-timestamp": String(Math.floor(Date.now() / 1000)), "webhook-signature": "v1,aaaa" },
    rawBody: JSON.stringify({ type: "order.paid", data: {} }),
  }, c);
  assert.equal(res.status, 403);
});

test("signed webhook refund revokes the key and the next validate locks", async () => {
  const c = ctx();
  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  const hash = createHash("sha256").update("GOOD-KEY").digest("hex");
  const record = JSON.parse(await c.store.get(`lic:${hash}`));
  record.customer_id = "cus_1";
  record.polar_key_id = "lk-1";
  await c.store.set(`lic:${hash}`, JSON.stringify(record));
  await c.store.set("order-keys:ord_1", JSON.stringify(["GOOD-KEY"]));
  const raw = JSON.stringify({ type: "order.refunded", data: { id: "ord_1", customer_id: "cus_1", refunded_amount: 399 } });
  const ts = String(Math.floor(Date.now() / 1000));
  const id = "msg_refund";
  const key = Buffer.from(SECRET.slice(6), "base64");
  const sig = createHmac("sha256", key).update(`${id}.${ts}.${raw}`).digest("base64");
  const hook = await handle({
    method: "POST",
    url: "/api/polar/webhook",
    headers: { "webhook-id": id, "webhook-timestamp": ts, "webhook-signature": `v1,${sig}` },
    rawBody: raw,
  }, c);
  assert.equal(hook.status, 202);
  const validated = await call(c, "POST", "/api/license/validate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  assert.equal(validated.status, 403);
  assert.equal(validated.json.error, "revoked");
});

test("a refund that lands before deactivate saves is not undone", async () => {
  const c = ctx();
  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  const hash = createHash("sha256").update("GOOD-KEY").digest("hex");
  const rawGet = c.store.get.bind(c.store);
  let reads = 0;
  c.store.get = async (key) => {
    const value = await rawGet(key);
    if (key === `lic:${hash}`) {
      reads += 1;
      if (reads === 2 && value) {
        const current = JSON.parse(value);
        current.status = "revoked";
        await c.store.set(key, JSON.stringify(current));
      }
    }
    return value;
  };
  const deactivated = await call(c, "POST", "/api/license/deactivate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  assert.equal(deactivated.status, 403);
  assert.equal(JSON.parse(await rawGet(`lic:${hash}`)).status, "revoked");
});

test("a refund during deactivate stays revoked", async () => {
  const c = ctx();
  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  const hash = createHash("sha256").update("GOOD-KEY").digest("hex");
  c.polar.deactivate = async () => {
    const current = JSON.parse(await c.store.get(`lic:${hash}`));
    current.status = "revoked";
    await c.store.set(`lic:${hash}`, JSON.stringify(current));
    return { status: 204, json: null };
  };
  const deactivated = await call(c, "POST", "/api/license/deactivate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  assert.equal(deactivated.status, 403);
  const validated = await call(c, "POST", "/api/license/validate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  assert.equal(validated.status, 403);
});

test("a new checkout drops the previous claim, and a revoked claim is not returned", async () => {
  const c = ctx();
  await c.store.set("claim:dev-a", JSON.stringify({ key: "OLD-KEY", status: "ready" }));
  const started = await call(c, "POST", "/api/checkout", { body: { device_id: "dev-a" } });
  assert.equal(started.status, 200);
  assert.equal(await c.store.get("claim:dev-a"), null);
  await c.store.set("claim:dev-b", JSON.stringify({ key: "GOOD-KEY", status: "ready" }));
  const hash = createHash("sha256").update("GOOD-KEY").digest("hex");
  await c.store.set(`lic:${hash}`, JSON.stringify({ key: "GOOD-KEY", status: "revoked" }));
  const claimed = await call(c, "GET", "/api/license/claim", { query: { device_id: "dev-b" } });
  assert.equal(claimed.status, 404);
});

test("a stale activation is replaced", async () => {
  const c = ctx();
  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  c.polar.validate = async () => ({ status: 404, json: {} });
  let called = 0;
  const activate = c.polar.activate.bind(c.polar);
  c.polar.activate = async (input) => {
    called += 1;
    return activate(input);
  };
  const again = await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  assert.equal(again.status, 200);
  assert.equal(called, 1);
  assert.equal(again.json.token.split("\n").length, 5);
});

test("revoking a different benefit leaves the license active", async () => {
  const c = ctx();
  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  await c.store.set("order-keys:ord_1", JSON.stringify(["GOOD-KEY"]));
  const other = await webhook(c, "msg_other_benefit", {
    type: "benefit_grant.revoked",
    data: { order_id: "ord_1", benefit_id: "other-product" },
  });
  assert.equal(other.status, 202);
  const still = await call(c, "POST", "/api/license/validate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  assert.equal(still.status, 200);
});

test("a device id with a newline is not signed", async () => {
  const c = ctx();
  const rejected = await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev\n\n9999999999" } });
  assert.equal(rejected.status, 400);
  assert.equal(rejected.json.token, undefined);
});

test("a license lookup failure is not stored as a processed webhook", async () => {
  const c = ctx();
  c.polar.getLicenseKey = async () => ({ status: 503, json: {} });
  const first = await webhook(c, "msg_retry", {
    type: "benefit_grant.created",
    data: { order_id: "ord_retry", properties: { license_key_id: "lk-1" } },
  });
  assert.equal(first.status, 503);
  assert.equal(await c.store.get("wh:msg_retry"), null);
});

test("a key for another Polar product does not unlock tokenmaxx", async () => {
  const c = ctx();
  c.polar.activate = async () => ({
    status: 200,
    json: { id: "act-x", license_key_id: "lk-other", license_key: { id: "lk-other", benefit_id: "other-product", status: "granted" } },
  });
  const rejected = await call(c, "POST", "/api/license/activate", { body: { key: "OTHER-KEY", device_id: "dev-a" } });
  assert.equal(rejected.status, 401);
  const hash = createHash("sha256").update("OTHER-KEY").digest("hex");
  assert.equal(await c.store.get(`lic:${hash}`), null);
});

test("checkout skips a granted key for another product", async () => {
  const c = ctx();
  c.polar.listKeys = async () => ({
    status: 200,
    json: {
      items: [
        { id: "lk-other", key: "OTHER-KEY", status: "granted", benefit_id: "other-product" },
        { id: "lk-1", key: "GOOD-KEY", status: "granted", benefit_id: "20d437c6-27d9-4327-af4a-84b6bd449698" },
      ],
    },
  });
  const session = await call(c, "GET", "/api/checkout", { query: { checkout_id: "chk_1" } });
  assert.equal(session.json.status, "succeeded");
  assert.equal(session.json.key, "GOOD-KEY");
});

test("a confirmed checkout is not treated as paid", async () => {
  const c = ctx();
  c.polar.getCheckout = async () => ({ status: 200, json: { status: "confirmed", customer_id: "cus_1", paid: true } });
  const session = await call(c, "GET", "/api/checkout", { query: { checkout_id: "chk_1" } });
  assert.equal(session.json.status, "confirmed");
  assert.equal(session.json.key, undefined);
});

test("a missing activation does not revoke the stored license", async () => {
  const c = ctx();
  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  let seen = null;
  c.polar.validate = async (input) => {
    seen = input.activationId;
    return { status: 404, json: {} };
  };
  const missed = await call(c, "POST", "/api/license/validate", {
    body: { key: "GOOD-KEY", device_id: "dev-a", activation_id: "stale" },
  });
  assert.equal(seen, "act-1");
  assert.equal(missed.status, 409);
  assert.equal(missed.json.error, "activation_missing");
  const hash = createHash("sha256").update("GOOD-KEY").digest("hex");
  assert.equal(JSON.parse(await c.store.get(`lic:${hash}`)).status, "active");
  c.polar.validate = async () => ({ status: 200, json: { status: "granted", license_key_id: "lk-1", license_key: { id: "lk-1", benefit_id: "20d437c6-27d9-4327-af4a-84b6bd449698", status: "granted" } } });
  const again = await call(c, "POST", "/api/license/validate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  assert.equal(again.status, 200);
});

test("a Polar 404 for a deleted key stops downloads", async () => {
  const c = ctx();
  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  c.polar.validate = async () => ({ status: 404, json: {} });
  c.polar.getLicenseKey = async () => ({ status: 404, json: {} });
  const missed = await call(c, "POST", "/api/license/validate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  assert.equal(missed.status, 403);
  assert.equal(missed.json.error, "revoked");
  const download = await call(c, "GET", "/api/download/mac", {
    headers: { "x-license-key": "GOOD-KEY", "x-airlock-device-id": "dev-a" },
  });
  assert.equal(download.status, 403);
});

test("a grant that arrives before the order is claimed when the order lands", async () => {
  const c = ctx();
  await c.store.set("checkout-device:chk_1", "dev-a");
  const grant = await webhook(c, "msg_grant", {
    type: "benefit_grant.created",
    data: { order_id: "ord_9", customer_id: "cus_1", properties: { license_key_id: "lk-1", display_key: "GOOD-****" } },
  });
  assert.equal(grant.status, 202);
  const early = await call(c, "GET", "/api/license/claim", { query: { device_id: "dev-a" } });
  assert.equal(early.status, 404);
  const paid = await webhook(c, "msg_paid", {
    type: "order.paid",
    data: { id: "ord_9", checkout_id: "chk_1", customer_id: "cus_1", paid: true },
  });
  assert.equal(paid.status, 202);
  const claimed = await call(c, "GET", "/api/license/claim", { query: { device_id: "dev-a" } });
  assert.equal(claimed.status, 200);
  assert.equal(claimed.json.key, "GOOD-KEY");
});

test("a pending refund does not revoke, and a revoked catalog key is not treated as active", async () => {
  const c = ctx();
  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  const raw = JSON.stringify({ type: "refund.created", data: { id: "re_1", order_id: "ord_1", status: "pending" } });
  const ts = String(Math.floor(Date.now() / 1000));
  const id = "msg_pending";
  const key = Buffer.from(SECRET.slice(6), "base64");
  const sig = createHmac("sha256", key).update(`${id}.${ts}.${raw}`).digest("base64");
  const hook = await handle({
    method: "POST",
    url: "/api/polar/webhook",
    headers: { "webhook-id": id, "webhook-timestamp": ts, "webhook-signature": `v1,${sig}` },
    rawBody: raw,
  }, c);
  assert.equal(hook.status, 202);
  const still = await call(c, "POST", "/api/license/validate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  assert.equal(still.status, 200);
  c.polar.listKeys = async () => ({ status: 200, json: { items: [{ id: "lk-revoked", key: "REVOKED-KEY", status: "revoked" }] } });
  const session = await call(c, "GET", "/api/checkout", { query: { checkout_id: "chk_1" } });
  assert.equal(session.json.status, "pending");
  assert.equal(session.json.key, null);
});

test("the first stored activation wins when two devices activate together", async () => {
  const c = ctx();
  const hash = createHash("sha256").update("GOOD-KEY").digest("hex");
  c.store.createIfAbsent = async (key, value) => {
    await c.store.set(key, JSON.stringify({
      key: "GOOD-KEY",
      device_id: "dev-b",
      activation_id: "act-b",
      status: "active",
    }));
    return false;
  };
  const lost = await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  assert.equal(lost.status, 403);
  assert.equal(lost.json.token, undefined);
  const stored = JSON.parse(await c.store.get(`lic:${hash}`));
  assert.equal(stored.device_id, "dev-b");
  assert.equal(stored.activation_id, "act-b");
});

test("a refund that lands before the grant is registered still revokes the key", async () => {
  const c = ctx();
  const hash = createHash("sha256").update("GOOD-KEY").digest("hex");
  const rawGet = c.store.get.bind(c.store);
  let seen = 0;
  c.store.get = async (key) => {
    if (key === "order-revoke:ord_1") {
      seen += 1;
      return seen === 1 ? null : "1";
    }
    return rawGet(key);
  };
  const hook = await webhook(c, "msg_grant_late_refund", {
    type: "benefit_grant.created",
    data: {
      order_id: "ord_1",
      customer_id: "cus_1",
      properties: { license_key_id: "lk-1", benefit_id: "20d437c6-27d9-4327-af4a-84b6bd449698" },
    },
  });
  assert.equal(hook.status, 202);
  assert.equal(JSON.parse(await rawGet(`lic:${hash}`)).status, "revoked");
  assert.equal(await rawGet("claim:dev-a"), null);
});

test("a grant keeps a revocation and binding written while it was loading the key", async () => {
  const c = ctx();
  const hash = createHash("sha256").update("GOOD-KEY").digest("hex");
  await c.store.set(`lic:${hash}`, JSON.stringify({
    key: "GOOD-KEY",
    status: "revoked",
    device_id: "dev-b",
    activation_id: "act-b",
  }));
  const hook = await webhook(c, "msg_grant_race", {
    type: "benefit_grant.created",
    data: { customer_id: "cus_1", properties: { license_key_id: "lk-1", benefit_id: "20d437c6-27d9-4327-af4a-84b6bd449698" } },
  });
  assert.equal(hook.status, 202);
  const stored = JSON.parse(await c.store.get(`lic:${hash}`));
  assert.equal(stored.status, "revoked");
  assert.equal(stored.device_id, "dev-b");
  assert.equal(stored.activation_id, "act-b");
  assert.equal(stored.polar_key_id, "lk-1");
});

test("a validate does not issue a token after the key moves to another device", async () => {
  const c = ctx();
  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  const hash = createHash("sha256").update("GOOD-KEY").digest("hex");
  c.polar.validate = async () => {
    const current = JSON.parse(await c.store.get(`lic:${hash}`));
    current.device_id = "dev-b";
    current.activation_id = "act-b";
    await c.store.set(`lic:${hash}`, JSON.stringify(current));
    return { status: 200, json: { status: "granted", license_key_id: "lk-1", license_key: { id: "lk-1", benefit_id: "20d437c6-27d9-4327-af4a-84b6bd449698", status: "granted" } } };
  };
  const validated = await call(c, "POST", "/api/license/validate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  assert.equal(validated.status, 403);
  assert.equal(validated.json.error, "device_mismatch");
  assert.equal(validated.json.token, undefined);
  const stored = JSON.parse(await c.store.get(`lic:${hash}`));
  assert.equal(stored.device_id, "dev-b");
  assert.equal(stored.activation_id, "act-b");
});

test("a validate that overlaps a refund does not restore the key", async () => {
  const c = ctx();
  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  const hash = createHash("sha256").update("GOOD-KEY").digest("hex");
  c.polar.validate = async () => {
    const current = JSON.parse(await c.store.get(`lic:${hash}`));
    current.status = "revoked";
    await c.store.set(`lic:${hash}`, JSON.stringify(current));
    return { status: 200, json: { status: "granted" } };
  };
  const validated = await call(c, "POST", "/api/license/validate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  assert.equal(validated.status, 403);
  assert.equal(validated.json.error, "revoked");
});

test("the published blob manifest is what the update feed serves", async () => {
  const c = ctx();
  c.readBlob = async (pathname) => {
    assert.equal(pathname, "releases/latest.json");
    return JSON.stringify({
      version: "1.2.0",
      mac: { blob_path: "releases/1.2.0/app.dmg", sha256: "aa", size: 4, ed_signature: "from-blob", filename: "app.dmg" },
    });
  };
  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  const feed = await call(c, "GET", "/api/update/appcast.xml", {
    headers: { "x-license-key": "GOOD-KEY", "x-airlock-device-id": "dev-a" },
  });
  assert.equal(feed.status, 200);
  assert.match(feed.text, /sparkle:edSignature="from-blob"/);
});

test("the update route uses the version in the path", async () => {
  const c = ctx();
  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  c.manifest = { version: "1.0.1", mac: { blob_path: "releases/app.dmg", sha256: "ff", size: 1, ed_signature: "sig" }, windows: { blob_path: "releases/app.exe", sha256: "ff", size: 1 } };
  const current = await call(c, "GET", "/api/update/windows/x64/1.0.1", {
    headers: { "x-license-key": "GOOD-KEY", "x-airlock-device-id": "dev-a" },
  });
  assert.equal(current.json.update_available, false);
  assert.equal(current.json.current, "1.0.1");
  c.manifest = {
    version: "1.2.0",
    mac: { blob_path: "releases/new.dmg", sha256: "ff", size: 1, ed_signature: "sig" },
    windows: { blob_path: "releases/old.exe", sha256: "ff", size: 1, version: "1.0.0" },
  };
  const held = await call(c, "GET", "/api/update/windows/x64/1.0.0", {
    headers: { "x-license-key": "GOOD-KEY", "x-airlock-device-id": "dev-a" },
  });
  assert.equal(held.json.update_available, false);
  assert.equal(held.json.version, "1.0.0");
});

test("installer download stays available from a browser after the Mac activates", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "airlock-redl-"));
  await writeFile(path.join(dir, "tokenmaxx.dmg"), "dmg-bytes");
  const c = ctx({ env: { LOCAL_RELEASE_DIR: dir } });
  c.manifest = { version: "1.0.1", mac: { blob_path: "releases/tokenmaxx.dmg", filename: "tokenmaxx.dmg", sha256: "abc", size: 9 } };
  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "mac-keychain" } });
  const issued = await call(c, "GET", "/api/download/mac", {
    headers: { "x-license-key": "GOOD-KEY", "x-airlock-device-id": "browser-uuid" },
  });
  assert.equal(issued.status, 200);
  const issuedUrl = new URL(issued.json.url);
  const file = await handle({ method: "GET", url: issuedUrl.pathname + issuedUrl.search, headers: {} }, c);
  assert.equal(file.status, 200);
  await rm(dir, { recursive: true, force: true });
});

test("update feed is 401 without a key and returns edSignature when authorized", async () => {
  const c = ctx();
  const missing = await call(c, "GET", "/api/update/appcast.xml");
  assert.equal(missing.status, 401);
  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  c.manifest = {
    version: "1.0.1",
    build: "1.0.1",
    notes: "fix",
    mac: { blob_path: "releases/app.dmg", sha256: "ff", size: 42, ed_signature: "edsig", filename: "app.dmg", signed: true, notarized: true },
  };
  const feed = await call(c, "GET", "/api/update/appcast.xml", {
    headers: { "x-license-key": "GOOD-KEY", "x-airlock-device-id": "dev-a" },
  });
  assert.equal(feed.status, 200);
  assert.match(feed.text, /sparkle:edSignature="edsig"/);
  assert.match(feed.text, /length="42"/);
  const other = await call(c, "GET", "/api/update/appcast.xml", {
    headers: { "x-license-key": "GOOD-KEY", "x-airlock-device-id": "dev-b" },
  });
  assert.equal(other.status, 401);
});

test("a tampered license token does not verify", () => {
  const token = signLicenseToken(SEED, { deviceId: "dev-a", key: "GOOD-KEY", validUntil: 9999999999 });
  const pub = publicKeyFromSeed(SEED);
  assert.equal(verifyLicenseToken(pub, token.token, token.signature), true);
  assert.equal(verifyLicenseToken(pub, token.token.replace("dev-a", "dev-b"), token.signature), false);
});

test("webhook verifier rejects a swapped body", () => {
  const raw = "{\"type\":\"order.paid\"}";
  const ts = "1700000000";
  const id = "msg_x";
  const key = Buffer.from(SECRET.slice(6), "base64");
  const sig = createHmac("sha256", key).update(`${id}.${ts}.${raw}`).digest("base64");
  const headers = { "webhook-id": id, "webhook-timestamp": ts, "webhook-signature": `v1,${sig}` };
  assert.equal(verifyWebhook(raw, headers, SECRET, 1700000000), true);
  assert.equal(verifyWebhook(raw + " ", headers, SECRET, 1700000000), false);
  const legacy = createHmac("sha256", Buffer.from(SECRET)).update(`${id}.${ts}.${raw}`).digest("base64");
  const legacyHeaders = { "webhook-id": id, "webhook-timestamp": ts, "webhook-signature": `v1,${legacy}` };
  assert.equal(verifyWebhook(raw, legacyHeaders, SECRET, 1700000000), true);
});

test("a request body over 1 MiB is refused before the rest is buffered", async () => {
  let yielded = 0;
  const req = {
    destroy() {},
    async *[Symbol.asyncIterator]() {
      yielded += 1;
      yield Buffer.alloc(600_000);
      yielded += 1;
      yield Buffer.alloc(600_000);
      yielded += 1;
      yield Buffer.alloc(10);
    },
  };
  const result = await readLimitedBody(req);
  assert.equal(result.tooLarge, true);
  assert.equal(yielded, 2);
  const aborted = {
    async *[Symbol.asyncIterator]() {
      throw new Error("socket closed");
    },
  };
  assert.equal((await readLimitedBody(aborted)).aborted, true);
});

test("one Redis URL reuses the same store", () => {
  const env = { REDIS_URL: "redis://127.0.0.1:1" };
  const first = openStore(env);
  assert.equal(openStore(env), first);
  first.disconnect();
});

test("the public API host defaults to api.tokenmaxx.pro", () => {
  assert.equal(apiOrigin({}), "https://api.tokenmaxx.pro");
  assert.equal(apiOrigin({ API_BASE_URL: "https://example.test/" }), "https://example.test");
  assert.equal(apiOrigin({}, "service.up.railway.app"), "https://service.up.railway.app");
});

async function checkoutPayload(headers, ip) {
  let payload = null;
  const fetchImpl = async (_url, init) => {
    payload = JSON.parse(init.body);
    return {
      status: 200,
      async text() {
        return JSON.stringify({ id: "chk_ip", url: "https://buy.polar.sh/test" });
      },
    };
  };
  const res = await handle({
    method: "POST",
    url: "/api/checkout",
    headers: headers || {},
    body: { device_id: "dev-ip" },
    ip,
  }, {
    store: createMemoryStore(),
    env: { POLAR_ACCESS_TOKEN: "polar_test_token" },
    fetchImpl,
  });
  return { res, payload };
}

test("POST /api/checkout forwards customer_ip_address when X-Real-IP is a public IP", async () => {
  const cases = [
    ["203.0.113.7", "203.0.113.7"],
    ["::ffff:198.51.100.23", "198.51.100.23"],
    ["192.0.2.10:51514", "192.0.2.10"],
    ["[2001:db8::8a2e:370:7334]:443", "2001:db8::8a2e:370:7334"],
    ["::ffff:203.0.113.8:8443", "203.0.113.8"],
  ];
  for (const [real, expected] of cases) {
    const { res, payload } = await checkoutPayload({ "X-Real-IP": real }, "127.0.0.1");
    assert.equal(res.status, 200, real);
    assert.equal(payload.customer_ip_address, expected, real);
    assert.equal(payload.metadata.device_id, "dev-ip");
  }
  const direct = await checkoutPayload({}, "::ffff:203.0.113.9");
  assert.equal(direct.payload.customer_ip_address, "203.0.113.9");
});

test("a buyer can't pick their checkout currency with a fake X-Forwarded-For", async () => {
  // An Indian buyer claims a US address; Polar must still see the IP Railway's edge recorded.
  const { payload } = await checkoutPayload({ "X-Forwarded-For": "8.8.8.8", "X-Real-IP": "49.36.12.7" }, "10.0.0.2");
  assert.equal(payload.customer_ip_address, "49.36.12.7");
  const noEdge = await checkoutPayload({ "X-Forwarded-For": "8.8.8.8" }, "203.0.113.9");
  assert.equal(noEdge.payload.customer_ip_address, "203.0.113.9");
});

test("POST /api/checkout omits customer_ip_address when the IP is missing, loopback, or invalid", async () => {
  const cases = [
    [{}, undefined],
    [{ "X-Real-IP": "127.0.0.1" }, "203.0.113.7"],
    [{ "X-Real-IP": "::1" }, "8.8.8.8"],
    [{ "X-Real-IP": "10.1.2.3" }, undefined],
    [{ "X-Real-IP": "192.168.1.9" }, undefined],
    [{ "X-Real-IP": "172.31.5.5" }, undefined],
    [{ "X-Real-IP": "169.254.1.1" }, undefined],
    [{ "X-Real-IP": "not-an-ip" }, undefined],
    [{ "X-Real-IP": "203.0.113.7:99999" }, undefined],
    [{ "X-Real-IP": "::ffff:127.0.0.1" }, undefined],
    [{ "X-Real-IP": "::ffff:7f00:1" }, undefined],
    [{ "X-Real-IP": "0.0.0.0" }, undefined],
    [{ "X-Real-IP": "fd00::1" }, undefined],
    [{ "X-Real-IP": "127.0.0.1, 203.0.113.7" }, undefined],
  ];
  for (const [headers, ip] of cases) {
    const { res, payload } = await checkoutPayload(headers, ip);
    assert.equal(res.status, 200, JSON.stringify(headers));
    assert.equal(Object.hasOwn(payload, "customer_ip_address"), false, JSON.stringify(headers));
    assert.equal(res.json.url, "https://buy.polar.sh/test");
  }
});

test("public health stays closed and readiness does not list configuration", async () => {
  const closed = await handle({ method: "GET", url: "/api/health", headers: {} }, { env: {}, store: null });
  assert.equal(closed.status, 404);
  assert.equal(closed.json.error, "not_found");
  assert.equal(Object.hasOwn(closed.json, "checks"), false);

  const bare = await handle({ method: "GET", url: "/api/ready", headers: {} }, { env: {}, store: null });
  assert.equal(bare.status, 503);
  assert.deepEqual(bare.json, { ok: false });

  const readyEnv = {
    POLAR_ACCESS_TOKEN: "super-secret-value",
    POLAR_WEBHOOK_SECRET: "whsec_not-printed",
    DOWNLOAD_SIGNING_SECRET: "signing",
    BLOB_READ_WRITE_TOKEN: "blob",
    LICENSE_TOKEN_PRIVATE_KEY: SEED,
    HEALTH_CHECK_TOKEN: "health-token",
  };
  const ready = await handle({ method: "GET", url: "/api/ready", headers: {} }, {
    env: readyEnv,
    store: createMemoryStore(),
  });
  assert.equal(ready.status, 200);
  assert.deepEqual(ready.json, { ok: true });

  const denied = await handle({
    method: "GET",
    url: "/api/health",
    headers: { authorization: "Bearer wrong-token" },
  }, { env: readyEnv, store: createMemoryStore() });
  assert.equal(denied.status, 404);

  const detail = await handle({
    method: "GET",
    url: "/api/health",
    headers: { authorization: "Bearer health-token" },
  }, { env: readyEnv, store: createMemoryStore() });
  assert.equal(detail.status, 200);
  assert.equal(detail.json.ok, true);
  assert.equal(Array.isArray(detail.json.checks), true);
  const printed = JSON.stringify(detail.json);
  assert.equal(printed.includes("super-secret-value"), false);
  assert.equal(printed.includes("whsec_not-printed"), false);
  assert.equal(printed.includes(SEED), false);
  assert.equal(printed.includes("health-token"), false);
});

test("activate is rate limited", async () => {
  const c = ctx();
  let last;
  for (let i = 0; i < 16; i++) {
    last = await call(c, "POST", "/api/license/activate", { body: { key: "missing-key", device_id: "dev-a" } });
  }
  assert.equal(last.status, 429);
});

test("price schedule holds $3.99 until 15 sales, steps every 20 after, only climbs, and caps at $20 from 995", () => {
  assert.equal(priceForSales(0), 399);
  assert.equal(priceForSales(14), 399);
  assert.equal(priceForSales(15), 425);
  assert.equal(priceForSales(994), 1985);
  assert.equal(priceForSales(995), 2000);
  assert.equal(priceForSales(50000), 2000);
  for (let i = 1; i < PRICE_STEPS.length; i++) {
    assert.equal(PRICE_STEPS[i][0], i * 20 - 5);
    assert.ok(PRICE_STEPS[i][1] > PRICE_STEPS[i - 1][1]);
  }
  assert.ok(PRICE_STEPS.every(([, cents]) => cents <= 2000));
});

test("the 15th paid order raises USD and INR prices and the public price follows", async () => {
  const c = ctx();
  c.state.prices = [
    { id: "pr_usd", amount_type: "fixed", price_currency: "usd", price_amount: 399, is_archived: false, tax_behavior: "inclusive" },
    { id: "pr_inr", amount_type: "fixed", price_currency: "inr", price_amount: 40000, is_archived: false },
    { id: "pr_old", amount_type: "fixed", price_currency: "usd", price_amount: 999, is_archived: true },
  ];
  c.state.sold = 14;
  await webhook(c, "msg_14", { type: "order.paid", data: { id: "ord_14", checkout_id: "chk_14", customer_id: "cus_1", paid: true } });
  assert.equal(c.state.patched, undefined);
  c.state.sold = 15;
  const paid = await webhook(c, "msg_15", { type: "order.paid", data: { id: "ord_15", checkout_id: "chk_15", customer_id: "cus_1", paid: true } });
  assert.equal(paid.status, 202);
  assert.deepEqual(c.state.patched, [
    { amount_type: "fixed", price_currency: "usd", price_amount: 425, tax_behavior: "inclusive" },
    { amount_type: "fixed", price_currency: "inr", price_amount: 42600 },
  ]);
  const shown = await call(c, "GET", "/api/price");
  assert.equal(shown.json.price, "4.25");
  assert.equal(shown.json.inr, "426");
  // Spots left move with the webhook, not after the cache expires.
  // ₹426 scaled by 485/425 is ₹486.1, which rounds to ₹486, the same rounding the next raise applies.
  assert.deepEqual(shown.json.next, { left: 20, progress: 0, price: "4.85", inr: "486" });
});

test("each paid order takes a spot off right away, without waiting for the count cache to expire", async () => {
  const c = ctx();
  c.state.sold = 12;
  assert.equal((await call(c, "GET", "/api/price")).json.next.left, 3);
  c.state.sold = 13;
  // Still cached: no sale reached the backend yet.
  assert.equal((await call(c, "GET", "/api/price")).json.next.left, 3);
  await webhook(c, "msg_13", { type: "order.paid", data: { id: "ord_13", checkout_id: "chk_13", customer_id: "cus_1", paid: true } });
  assert.equal((await call(c, "GET", "/api/price")).json.next.left, 2);
});

test("price endpoint reports spots left toward the next step, never the sales count, and nothing at the cap", async () => {
  const c = ctx();
  // Launch state: 2 real sales, so 13 spots left at $3.99.
  c.state.sold = 2;
  const early = await call(c, "GET", "/api/price");
  assert.deepEqual(Object.keys(early.json).sort(), ["inr", "next", "price"]);
  assert.equal(early.json.price, "3.99");
  assert.equal(early.json.inr, null);
  assert.deepEqual(early.json.next, { left: 13, progress: 0.13, price: "4.25", inr: null });
  const capped = ctx();
  capped.state.sold = 1200;
  assert.equal((await call(capped, "GET", "/api/price")).json.next, null);
  const blind = ctx();
  blind.polar.countSales = async () => ({ status: 401, json: {} });
  const noCount = await call(blind, "GET", "/api/price");
  assert.equal(noCount.status, 200);
  assert.equal(noCount.json.next, null);
});

test("a price already above the schedule is left alone", async () => {
  const c = ctx();
  c.state.prices = [{ id: "pr_usd", amount_type: "fixed", price_currency: "usd", price_amount: 999, is_archived: false }];
  c.state.sold = 60;
  await webhook(c, "msg_hi", { type: "order.paid", data: { id: "ord_hi", checkout_id: "chk_hi", customer_id: "cus_1", paid: true } });
  assert.equal(c.state.patched, undefined);
});

test("a failed price update still delivers the order", async () => {
  const c = ctx();
  c.state.sold = 50;
  c.polar.setPrices = async () => ({ status: 403, json: { error: "insufficient_scope" } });
  const paid = await webhook(c, "msg_fail", { type: "order.paid", data: { id: "ord_f", checkout_id: "chk_f", customer_id: "cus_1", paid: true } });
  assert.equal(paid.status, 202);
  const again = await webhook(c, "msg_fail", { type: "order.paid", data: { id: "ord_f", checkout_id: "chk_f", customer_id: "cus_1", paid: true } });
  assert.equal(again.json.duplicate, true);
});

const TOKENMAXX_BENEFIT = "20d437c6-27d9-4327-af4a-84b6bd449698";

function macManifest(c) {
  c.manifest = {
    version: "1.0.1",
    mac: { blob_path: "releases/tokenmaxx.dmg", filename: "tokenmaxx.dmg", sha256: "abc", size: 9 },
  };
  return c;
}

test("a Polar license key that never reached the success page can download without binding a device", async () => {
  const c = macManifest(ctx());
  let lookups = 0;
  let activated = false;
  c.polar.activate = async () => {
    activated = true;
    return { status: 500, json: {} };
  };
  c.polar.validateKey = async ({ key, benefitId }) => {
    lookups += 1;
    assert.equal(key, "TMX-RECOVER");
    assert.equal(benefitId, TOKENMAXX_BENEFIT);
    return {
      status: 200,
      json: {
        id: "lk-9",
        status: "granted",
        benefit_id: benefitId,
        key,
        customer_id: "cus_9",
        customer: { email: "buyer@example.com" },
      },
    };
  };
  const issued = await call(c, "GET", "/api/download/mac", {
    headers: { "x-license-key": "TMX-RECOVER", "x-airlock-device-id": "browser-uuid" },
  });
  assert.equal(issued.status, 200);
  assert.match(issued.json.url, /\/api\/download\/file\?/);
  assert.equal(issued.json.url.includes("TMX-RECOVER"), false);
  assert.equal(issued.json.url.includes("blob.vercel"), false);
  assert.equal(activated, false);
  const hash = createHash("sha256").update("TMX-RECOVER").digest("hex");
  const stored = JSON.parse(await c.store.get(`lic:${hash}`));
  assert.equal(stored.status, "active");
  assert.equal(stored.device_id, null);
  assert.equal(stored.activation_id, null);
  assert.equal(stored.polar_key_id, "lk-9");
  assert.equal(stored.customer_id, "cus_9");
  assert.equal(JSON.stringify(stored).includes("buyer@example.com"), false);
  const again = await call(c, "GET", "/api/download/mac", {
    headers: { "x-license-key": "TMX-RECOVER", "x-airlock-device-id": "other-browser" },
  });
  assert.equal(again.status, 200);
  assert.equal(lookups, 1);
  assert.equal(JSON.parse(await c.store.get(`lic:${hash}`)).device_id, null);
});

test("an unknown, revoked, or wrong-benefit key does not get a download url", async () => {
  const unknown = macManifest(ctx());
  unknown.polar.validateKey = async () => ({ status: 404, json: {} });
  const missing = await call(unknown, "GET", "/api/download/mac", { headers: { "x-license-key": "TMX-MISSING" } });
  assert.equal(missing.status, 401);
  assert.equal(missing.json.error, "invalid_key");
  assert.equal(missing.json.url, undefined);

  const revoked = macManifest(ctx());
  revoked.polar.validateKey = async () => ({
    status: 200,
    json: { id: "lk-r", status: "revoked", benefit_id: TOKENMAXX_BENEFIT, key: "TMX-REV" },
  });
  const blocked = await call(revoked, "GET", "/api/download/mac", { headers: { "x-license-key": "TMX-REV" } });
  assert.equal(blocked.status, 403);
  assert.equal(blocked.json.error, "revoked");
  assert.equal(await revoked.store.get(`lic:${createHash("sha256").update("TMX-REV").digest("hex")}`), null);

  const other = macManifest(ctx());
  other.polar.validateKey = async () => ({
    status: 200,
    json: { id: "lk-o", status: "granted", benefit_id: "not-tokenmaxx", key: "TMX-OTHER" },
  });
  const foreign = await call(other, "GET", "/api/download/mac", { headers: { "x-license-key": "TMX-OTHER" } });
  assert.equal(foreign.status, 401);
  assert.equal(await other.store.get(`lic:${createHash("sha256").update("TMX-OTHER").digest("hex")}`), null);

  const down = macManifest(ctx());
  down.polar.validateKey = async () => ({ status: 500, json: {} });
  const failed = await call(down, "GET", "/api/download/mac", { headers: { "x-license-key": "TMX-LATER" } });
  assert.equal(failed.status, 502);
  assert.equal(failed.json.error, "polar_error");
  assert.equal(await down.store.get(`lic:${createHash("sha256").update("TMX-LATER").digest("hex")}`), null);
});

test("download recovery does not revive a revoked key or replace a device binding", async () => {
  const c = macManifest(ctx());
  const hash = createHash("sha256").update("TMX-RECOVER").digest("hex");
  await c.store.set(`lic:${hash}`, JSON.stringify({
    key: "TMX-RECOVER",
    status: "revoked",
    device_id: "mac-1",
    activation_id: "act-1",
  }));
  let called = false;
  c.polar.validateKey = async () => {
    called = true;
    return { status: 200, json: { id: "lk-9", status: "granted", benefit_id: TOKENMAXX_BENEFIT, key: "TMX-RECOVER" } };
  };
  const blocked = await call(c, "GET", "/api/download/mac", { headers: { "x-license-key": "TMX-RECOVER" } });
  assert.equal(blocked.status, 403);
  assert.equal(called, false);
  assert.equal(JSON.parse(await c.store.get(`lic:${hash}`)).device_id, "mac-1");

  const race = macManifest(ctx());
  const raceHash = createHash("sha256").update("TMX-RACE").digest("hex");
  race.polar.validateKey = async () => {
    await race.store.set(`lic:${raceHash}`, JSON.stringify({
      key: "TMX-RACE",
      status: "active",
      device_id: "mac-1",
      activation_id: "act-1",
      polar_key_id: "lk-9",
    }));
    return { status: 200, json: { id: "lk-9", status: "granted", benefit_id: TOKENMAXX_BENEFIT, key: "TMX-RACE", customer_id: "cus_9" } };
  };
  const issued = await call(race, "GET", "/api/download/mac", {
    headers: { "x-license-key": "TMX-RACE", "x-airlock-device-id": "browser-uuid" },
  });
  assert.equal(issued.status, 200);
  const stored = JSON.parse(await race.store.get(`lic:${raceHash}`));
  assert.equal(stored.device_id, "mac-1");
  assert.equal(stored.activation_id, "act-1");
});

test("activation attaches to an unbound row created while Polar was activating", async () => {
  const c = ctx();
  const hash = createHash("sha256").update("GOOD-KEY").digest("hex");
  const original = c.store.createIfAbsent.bind(c.store);
  c.store.createIfAbsent = async (key, value) => {
    if (key !== `lic:${hash}`) return original(key, value);
    await c.store.set(key, JSON.stringify({
      key: "GOOD-KEY",
      status: "active",
      device_id: null,
      activation_id: null,
      polar_key_id: "lk-from-download",
      customer_id: "cus_9",
    }));
    return false;
  };
  const activated = await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  assert.equal(activated.status, 200);
  assert.equal(activated.json.activation_id, "act-1");
  assert.equal(activated.json.device_id, "dev-a");
  const stored = JSON.parse(await c.store.get(`lic:${hash}`));
  assert.equal(stored.device_id, "dev-a");
  assert.equal(stored.activation_id, "act-1");
  assert.equal(stored.customer_id, "cus_9");
  assert.equal(stored.status, "active");
  const other = await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-b" } });
  assert.equal(other.status, 403);
  assert.equal(other.json.error, "device_mismatch");
  assert.equal(JSON.parse(await c.store.get(`lic:${hash}`)).device_id, "dev-a");
});

test("a download that mirrors the key during activation leaves that device bound", async () => {
  const c = macManifest(ctx());
  let activations = 0;
  const activate = c.polar.activate.bind(c.polar);
  c.polar.validateKey = async ({ key, benefitId }) => ({
    status: 200,
    json: { id: "lk-1", status: "granted", benefit_id: benefitId, key, customer_id: "cus_9" },
  });
  c.polar.activate = async (input) => {
    activations += 1;
    if (activations === 1) {
      const download = await call(c, "GET", "/api/download/mac", {
        headers: { "x-license-key": "GOOD-KEY", "x-airlock-device-id": "browser-uuid" },
      });
      assert.equal(download.status, 200);
      const mid = JSON.parse(await c.store.get(`lic:${createHash("sha256").update("GOOD-KEY").digest("hex")}`));
      assert.equal(mid.device_id, null);
    }
    return activate(input);
  };
  const activated = await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "mac-1" } });
  assert.equal(activated.status, 200);
  assert.equal(activations, 1);
  const hash = createHash("sha256").update("GOOD-KEY").digest("hex");
  const stored = JSON.parse(await c.store.get(`lic:${hash}`));
  assert.equal(stored.device_id, "mac-1");
  assert.equal(stored.activation_id, "act-1");
  assert.equal(stored.customer_id, "cus_9");
  const again = await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "mac-1" } });
  assert.equal(again.status, 200);
  assert.equal(activations, 1);
  assert.equal(JSON.parse(await c.store.get(`lic:${hash}`)).device_id, "mac-1");
});

test("installer download is not device-gated and does not spend an activation", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "airlock-nodev-"));
  await writeFile(path.join(dir, "tokenmaxx.dmg"), "dmg-bytes");
  await writeFile(path.join(dir, "tokenmaxx.zip"), "zip-bytes");
  const c = ctx({ env: { LOCAL_RELEASE_DIR: dir } });
  c.manifest = {
    version: "1.0.1",
    mac: { blob_path: "releases/tokenmaxx.dmg", filename: "tokenmaxx.dmg", sha256: "abc", size: 9 },
    windows: { blob_path: "releases/tokenmaxx.zip", filename: "tokenmaxx.zip", sha256: "def", size: 9 },
  };
  let activations = 0;
  const activate = c.polar.activate.bind(c.polar);
  c.polar.activate = async (input) => {
    activations += 1;
    return activate(input);
  };
  c.polar.validateKey = async ({ key, benefitId }) => {
    if (key !== "TMX-FRESH") return { status: 404, json: {} };
    return { status: 200, json: { id: "lk-fresh", status: "granted", benefit_id: benefitId, key, customer_id: "cus_fresh" } };
  };
  const fresh = await call(c, "GET", "/api/download/mac", { headers: { "x-license-key": "TMX-FRESH" } });
  assert.equal(fresh.status, 200);
  assert.equal(new URL(fresh.json.url).searchParams.get("device"), null);
  assert.equal(activations, 0);
  const freshHash = createHash("sha256").update("TMX-FRESH").digest("hex");
  assert.equal(JSON.parse(await c.store.get(`lic:${freshHash}`)).device_id, null);
  const freshFile = await handle({ method: "GET", url: new URL(fresh.json.url).pathname + new URL(fresh.json.url).search, headers: {} }, c);
  assert.equal(freshFile.status, 200);
  assert.equal(Buffer.from(freshFile.raw).toString(), "dmg-bytes");

  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "mac-1" } });
  const bound = activations;
  for (const [platform, bytes] of [["mac", "dmg-bytes"], ["windows", "zip-bytes"]]) {
    const bare = await call(c, "GET", `/api/download/${platform}`, { headers: { "x-license-key": "GOOD-KEY" } });
    assert.equal(bare.status, 200, platform);
    assert.equal(new URL(bare.json.url).searchParams.get("device"), null);
    const other = await call(c, "GET", `/api/download/${platform}`, {
      headers: { "x-license-key": "GOOD-KEY", "x-airlock-device-id": "incognito-browser" },
    });
    assert.equal(other.status, 200, platform);
    assert.equal(other.json.url.includes("incognito-browser"), false);
    assert.equal(other.json.url.includes("mac-1"), false);
    const file = await handle({ method: "GET", url: new URL(other.json.url).pathname + new URL(other.json.url).search, headers: {} }, c);
    assert.equal(file.status, 200, platform);
    assert.equal(Buffer.from(file.raw).toString(), bytes);
  }
  assert.equal(activations, bound);
  const hash = createHash("sha256").update("GOOD-KEY").digest("hex");
  assert.equal(JSON.parse(await c.store.get(`lic:${hash}`)).device_id, "mac-1");

  const revokedRecord = JSON.parse(await c.store.get(`lic:${hash}`));
  revokedRecord.status = "revoked";
  await c.store.set(`lic:${hash}`, JSON.stringify(revokedRecord));
  const revoked = await call(c, "GET", "/api/download/mac", { headers: { "x-license-key": "GOOD-KEY" } });
  assert.equal(revoked.status, 403);
  assert.equal(revoked.json.error, "revoked");
  const missing = await call(c, "GET", "/api/download/windows", { headers: { "x-license-key": "TMX-NOPE" } });
  assert.equal(missing.status, 401);
  assert.equal(missing.json.error, "invalid_key");
  await rm(dir, { recursive: true, force: true });
});

test("a mac-only manifest keeps the Mac download and reports no Windows release", async () => {
  const c = macManifest(ctx());
  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  const windows = await call(c, "GET", "/api/download/windows", { headers: { "x-license-key": "GOOD-KEY" } });
  assert.equal(windows.status, 404);
  assert.equal(windows.json.error, "no_release");
  const mac = await call(c, "GET", "/api/download/mac", { headers: { "x-license-key": "GOOD-KEY" } });
  assert.equal(mac.status, 200);
  assert.match(mac.json.url, /\/api\/download\/file\?/);
  const release = await call(c, "GET", "/api/release");
  assert.equal(release.json.mac, true);
  assert.equal(release.json.windows, false);
  assert.equal(JSON.stringify(release.json).includes("blob_path"), false);
  assert.equal(JSON.stringify(release.json).includes("releases/"), false);
});

test("the windows x64 zip is served without spending the one-device activation", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "airlock-winzip-"));
  const zipName = "tokenmaxx-1.0.10-windows-x64.zip";
  await writeFile(path.join(dir, "tokenmaxx.dmg"), "dmg-bytes");
  await writeFile(path.join(dir, zipName), "zip-bytes");
  const c = ctx({ env: { LOCAL_RELEASE_DIR: dir } });
  c.manifest = {
    version: "1.0.10",
    mac: { blob_path: "releases/1.0.10/tokenmaxx.dmg", filename: "tokenmaxx.dmg", sha256: "abc", size: 9, signed: true, notarized: true },
    windows: { blob_path: `releases/1.0.10/${zipName}`, filename: zipName, sha256: "def", size: 9, signed: false },
  };
  const activated = await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "dev-a" } });
  assert.equal(activated.status, 200);
  const bound = c.state.activations;
  const release = await call(c, "GET", "/api/release");
  assert.equal(release.json.mac, true);
  assert.equal(release.json.windows, true);
  assert.equal(release.json.windows_signed, false);
  assert.equal(release.json.price, "3.99");
  const windows = await call(c, "GET", "/api/download/windows", {
    headers: { "x-license-key": "GOOD-KEY", "x-airlock-device-id": "browser-on-windows" },
  });
  assert.equal(windows.status, 200);
  assert.equal(windows.json.filename, zipName);
  assert.equal(new URL(windows.json.url).searchParams.get("device"), null);
  const file = await handle({
    method: "GET",
    url: new URL(windows.json.url).pathname + new URL(windows.json.url).search,
    headers: {},
  }, c);
  assert.equal(file.status, 200);
  assert.equal(Buffer.from(file.raw).toString(), "zip-bytes");
  assert.match(file.headers["content-disposition"], new RegExp(zipName));
  const mac = await call(c, "GET", "/api/download/mac", { headers: { "x-license-key": "GOOD-KEY" } });
  assert.equal(mac.status, 200);
  assert.equal(c.state.activations, bound);
  const second = await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "other-pc" } });
  assert.equal(second.status, 403);
  assert.equal(second.json.error, "device_mismatch");
  await rm(dir, { recursive: true, force: true });
});

test("a stored license still downloads when Polar validate is down", async () => {
  const c = macManifest(ctx());
  await call(c, "POST", "/api/license/activate", { body: { key: "GOOD-KEY", device_id: "mac-keychain" } });
  c.polar.validateKey = async () => {
    throw new Error("polar down");
  };
  const issued = await call(c, "GET", "/api/download/mac", {
    headers: { "x-license-key": "GOOD-KEY", "x-airlock-device-id": "browser-uuid" },
  });
  assert.equal(issued.status, 200);
  assert.match(issued.json.url, /\/api\/download\/file\?/);
});

test("price endpoint reads Polar and reports when it cannot", async () => {
  const c = ctx();
  const live = await call(c, "GET", "/api/price");
  assert.equal(live.status, 200);
  assert.equal(live.json.price, "3.99");
  const down = ctx();
  down.polar.getProduct = async () => ({ status: 401, json: {} });
  assert.equal((await call(down, "GET", "/api/price")).status, 503);
});
