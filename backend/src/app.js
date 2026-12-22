import { createHmac, createHash, createPrivateKey, createPublicKey, sign, verify, timingSafeEqual, randomUUID } from "node:crypto";
import { readFile } from "node:fs/promises";
import { isIP } from "node:net";
import path from "node:path";
import Redis from "ioredis";

export const PRICE_USD = "3.99";
export const PRICE_CENTS = 399;
// [paid orders, USD cents]. $4.25 at 15 sales (launch had 2 sold, so the site opens at 13 spots left),
// then a step every 20, jump sizes drawn at random once and frozen here so the price only climbs
// and stops at the $20 cap at 995 sales.
export const PRICE_STEPS = [
  [0, 399], [15, 425], [35, 485], [55, 525], [75, 560], [95, 605], [115, 625], [135, 665], [155, 685],
  [175, 725], [195, 740], [215, 760], [235, 820], [255, 865], [275, 885], [295, 945], [315, 1010],
  [335, 1025], [355, 1055], [375, 1135], [395, 1160], [415, 1200], [435, 1215], [455, 1250], [475, 1270],
  [495, 1305], [515, 1360], [535, 1380], [555, 1395], [575, 1450], [595, 1465], [615, 1480], [635, 1510],
  [655, 1535], [675, 1575], [695, 1595], [715, 1615], [735, 1645], [755, 1685], [775, 1730], [795, 1750],
  [815, 1770], [835, 1785], [855, 1805], [875, 1845], [895, 1880], [915, 1910], [935, 1935], [955, 1955],
  [975, 1985], [995, 2000],
];
export const PRICE_CACHE_SEC = 300;
export const DOWNLOAD_TTL_SEC = 300;
export const GRACE_SEC = 7 * 24 * 60 * 60;
export const ORG_ID = "9966c546-d05b-4d81-9173-fcf8bc053220";
export const PRODUCT_ID = "46a832d9-3ecd-4ae8-835b-13d0c5a636f2";
export const BENEFIT_ID = "20d437c6-27d9-4327-af4a-84b6bd449698";
export const SANDBOX_PRODUCT_ID = "7dc5f009-57be-4f19-b237-2a1c0ca4bd76";
export const SITE = "https://tokenmaxx.pro";
export const API_ORIGIN = "https://api.tokenmaxx.pro";
export const APPCAST_PATH = "/api/update/appcast.xml";

const RATE = {
  activate: { limit: 15, window: 600 },
  validate: { limit: 60, window: 600 },
  // One check is two requests (feed and file); offices share one address.
  download: { limit: 120, window: 600 },
  claim: { limit: 120, window: 600 },
  // Every route that reaches Polar or the release store on a caller's request has its own limit.
  checkout: { limit: 10, window: 600 },
  // The success page polls every two seconds while payment is pending, up to 30 times per load.
  "checkout-status": { limit: 600, window: 600 },
  release: { limit: 120, window: 600 },
  // A ceiling across every public route, so unlimited routes still cost the caller.
  global: { limit: 600, window: 600 },
};
/** Polar and the release store must answer within this time; a stalled dependency must not hold a request. */
const UPSTREAM_TIMEOUT_MS = 8_000;
/** A release download ends when nothing has moved in either direction for this long. */
const STREAM_IDLE_TIMEOUT_MS = 60_000;
/** The release manifest changes only on release, so it is kept in memory between storage reads. */
const MANIFEST_TTL_MS = 60_000;
/** A key that Polar still grants keeps its download and update access for this long before Polar is asked again. */
const GRANT_CACHE_SEC = 300;
const CHECKOUT_ID = /^[A-Za-z0-9_-]{1,64}$/;
/** Railway's readiness probe must answer under any load, so it is never rate limited. */
const READINESS_PATH = "/api/ready";
/** Polar sends webhooks from a few addresses; their cost is bounded by the signature check instead. */
const WEBHOOK_PATH = "/api/polar/webhook";
/** How long a key Polar does not grant is refused before Polar is asked again. */
const GRANT_DENY_SEC = 60;
/** Written for every checkout anyone creates, so it expires; records tied to a paid order do not. */
const CHECKOUT_DEVICE_TTL_SEC = 7 * 24 * 60 * 60;

export function createMemoryStore() {
  const data = new Map();
  return {
    async get(key) {
      const row = data.get(key);
      if (!row) return null;
      if (row.exp && row.exp <= Date.now()) {
        data.delete(key);
        return null;
      }
      return row.value;
    },
    async set(key, value, ttlSec) {
      data.set(key, { value, exp: ttlSec ? Date.now() + ttlSec * 1000 : 0 });
    },
    async incr(key, ttlSec) {
      const now = Date.now();
      const row = data.get(key);
      if (!row || (row.exp && row.exp <= now)) {
        data.set(key, { value: "1", exp: now + ttlSec * 1000 });
        return 1;
      }
      const next = Number(row.value) + 1;
      data.set(key, { value: String(next), exp: row.exp });
      return next;
    },
    async del(key) {
      data.delete(key);
    },
    async replaceIf(key, expect, value) {
      const row = data.get(key);
      if (!row || (row.exp && row.exp <= Date.now())) return false;
      let current;
      try { current = JSON.parse(row.value); } catch { return false; }
      if (!sameBinding(current, expect)) return false;
      data.set(key, { value, exp: row.exp });
      return true;
    },
    async createIfAbsent(key, value) {
      const row = data.get(key);
      if (row && !(row.exp && row.exp <= Date.now())) return false;
      data.set(key, { value, exp: 0 });
      return true;
    },
    async mergeGrant(key, patch) {
      const row = data.get(key);
      let current = null;
      if (row && !(row.exp && row.exp <= Date.now())) {
        try { current = JSON.parse(row.value); } catch { current = null; }
      }
      const next = current || { key: patch.key, status: "active", device_id: null, activation_id: null };
      if (patch.polar_key_id) next.polar_key_id = patch.polar_key_id;
      if (patch.customer_id) next.customer_id = patch.customer_id;
      next.status = next.status === "revoked" || patch.revoked ? "revoked" : "active";
      data.set(key, { value: JSON.stringify(next), exp: row && !(row.exp && row.exp <= Date.now()) ? row.exp : 0 });
      return next;
    },
  };
}

function sameBinding(record, expect) {
  if (!record || record.status === "revoked") return false;
  return (record.device_id || "") === (expect.device_id || "")
    && (record.activation_id || "") === (expect.activation_id || "")
    && (record.hardware_id || "") === (expect.hardware_id || "");
}

export function apiOrigin(env = {}, host = "") {
  const configured = String(env.API_BASE_URL || "").trim().replace(/\/$/, "");
  if (configured) return configured;
  const name = String(host || "").split(",")[0].trim().replace(/:\d+$/, "");
  if (name.endsWith(".up.railway.app") || name.endsWith(".railway.app")) return `https://${name}`;
  return API_ORIGIN;
}

const stores = new Map();

export function openStore(env) {
  const url = String(env.REDIS_URL || "").trim();
  if (!url) return null;
  const existing = stores.get(url);
  if (existing) return existing;
  const redis = new Redis(url, {
    maxRetriesPerRequest: 2,
    enableReadyCheck: true,
    lazyConnect: true,
    commandTimeout: UPSTREAM_TIMEOUT_MS,
  });
  redis.on("error", () => {});
  const store = {
    async get(key) {
      const value = await redis.get(key);
      return value ?? null;
    },
    async set(key, value, ttlSec) {
      if (ttlSec) await redis.set(key, value, "EX", ttlSec);
      else await redis.set(key, value);
    },
    async incr(key, ttlSec) {
      const count = await redis.incr(key);
      if (count === 1) await redis.expire(key, ttlSec);
      return count;
    },
    async del(key) {
      await redis.del(key);
    },
    async createIfAbsent(key, value) {
      const result = await redis.set(key, value, "NX");
      return result === "OK";
    },
    async mergeGrant(key, patch) {
      const script = `
        local raw = redis.call("GET", KEYS[1])
        local current = nil
        if raw then
          local ok, decoded = pcall(cjson.decode, raw)
          if ok and type(decoded) == "table" then current = decoded end
        end
        if not current then
          current = { key = ARGV[1], status = "active" }
        end
        if ARGV[2] ~= "" then current.polar_key_id = ARGV[2] end
        if ARGV[3] ~= "" then current.customer_id = ARGV[3] end
        if current.status == "revoked" or ARGV[4] == "1" then current.status = "revoked"
        else current.status = "active" end
        local encoded = cjson.encode(current)
        redis.call("SET", KEYS[1], encoded)
        return encoded
      `;
      const raw = await redis.eval(
        script,
        1,
        key,
        patch.key || "",
        patch.polar_key_id || "",
        patch.customer_id || "",
        patch.revoked ? "1" : "0",
      );
      return JSON.parse(raw);
    },
    async ping() {
      await redis.ping();
    },
    async replaceIf(key, expect, value) {
      const script = `
        local raw = redis.call("GET", KEYS[1])
        if not raw then return 0 end
        local ok, current = pcall(cjson.decode, raw)
        if not ok or type(current) ~= "table" then return 0 end
        local function field(v)
          if v == nil or v == cjson.null then return "" end
          return tostring(v)
        end
        if field(current.status) == "revoked" then return 0 end
        if field(current.device_id) ~= ARGV[1] then return 0 end
        if field(current.activation_id) ~= ARGV[2] then return 0 end
        if field(current.hardware_id) ~= ARGV[3] then return 0 end
        redis.call("SET", KEYS[1], ARGV[4])
        return 1
      `;
      const result = await redis.eval(
        script, 1, key,
        expect.device_id || "", expect.activation_id || "", expect.hardware_id || "", value,
      );
      return Number(result) === 1;
    },
    disconnect() {
      stores.delete(url);
      redis.disconnect();
    },
  };
  stores.set(url, store);
  return store;
}

export function keyHash(key) {
  return createHash("sha256").update(String(key)).digest("hex");
}

function hmac(secret, payload) {
  return createHmac("sha256", secret).update(payload).digest("hex");
}

function safeEqual(a, b) {
  const left = Buffer.from(String(a));
  const right = Buffer.from(String(b));
  if (left.length !== right.length) return false;
  return timingSafeEqual(left, right);
}

function edPrivateKey(seedB64) {
  const seed = Buffer.from(seedB64, "base64");
  if (seed.length !== 32) throw new Error("LICENSE_TOKEN_PRIVATE_KEY must be a 32-byte base64 seed");
  const prefix = Buffer.from("302e020100300506032b657004220420", "hex");
  return createPrivateKey({ key: Buffer.concat([prefix, seed]), format: "der", type: "pkcs8" });
}

export function signLicenseToken(seedB64, { deviceId, key, validUntil }) {
  if (!singleLine(key)) return null;
  const body = tokenBody({ deviceId, keyHash: keyHash(key), validUntil });
  if (!body) return null;
  const signature = sign(null, Buffer.from(body), edPrivateKey(seedB64)).toString("base64");
  return { token: body, signature, valid_until: validUntil };
}

/**
 * Ties a grant to one Mac. The grace token's format cannot change, because app version 1.0.3
 * parses exactly five lines, so the hardware id gets its own signed statement. The engine
 * checks it against the Mac it runs on, so a copied token file is refused on other hardware.
 */
export function signHardwareBinding(seedB64, { deviceId, hardwareId, validUntil }) {
  if (!singleLine(deviceId) || !/^[a-f0-9]{64}$/.test(String(hardwareId)) || !/^\d+$/.test(String(validUntil))) return null;
  const body = `v1\n${deviceId}\n${hardwareId}\n${validUntil}\nhardware`;
  const signature = sign(null, Buffer.from(body), edPrivateKey(seedB64)).toString("base64");
  return { binding: body, binding_signature: signature };
}

export function verifyHardwareBinding(publicB64, binding, signature) {
  const raw = Buffer.from(publicB64, "base64");
  const prefix = Buffer.from("302a300506032b6570032100", "hex");
  const key = createPublicKey({ key: Buffer.concat([prefix, raw]), format: "der", type: "spki" });
  return verify(null, Buffer.from(binding), key, Buffer.from(signature, "base64"));
}

export function verifyLicenseToken(publicB64, token, signature) {
  const raw = Buffer.from(publicB64, "base64");
  const prefix = Buffer.from("302a300506032b6570032100", "hex");
  const key = createPublicKey({ key: Buffer.concat([prefix, raw]), format: "der", type: "spki" });
  return verify(null, Buffer.from(token), key, Buffer.from(signature, "base64"));
}

export function publicKeyFromSeed(seedB64) {
  const seed = Buffer.from(seedB64, "base64");
  const prefix = Buffer.from("302e020100300506032b657004220420", "hex");
  const priv = createPrivateKey({ key: Buffer.concat([prefix, seed]), format: "der", type: "pkcs8" });
  const spki = createPublicKey(priv).export({ format: "der", type: "spki" });
  return spki.subarray(-32).toString("base64");
}

function singleLine(value, max = 200) {
  const text = String(value ?? "");
  if (!text || text.length > max || /[\u0000-\u001f\u007f]/.test(text)) return null;
  return text;
}

export function tokenBody({ deviceId, keyHash: hash, validUntil }) {
  if (!singleLine(deviceId) || !/^[a-f0-9]{64}$/.test(String(hash)) || !/^\d+$/.test(String(validUntil))) return null;
  return `v1\n${deviceId}\n${hash}\n${validUntil}\ngranted`;
}

function header(headers, name) {
  const wanted = name.toLowerCase();
  for (const [k, v] of Object.entries(headers || {})) {
    if (k.toLowerCase() === wanted) return Array.isArray(v) ? v[0] : v;
  }
  return "";
}

// Railway's edge sets X-Real-IP to the caller's address. X-Forwarded-For starts with whatever the caller sent,
// so trusting it let anyone fake a US IP to get a dollar checkout (and dodge rate limits).
function clientIp(headers, fallback) {
  return header(headers, "x-real-ip").trim() || fallback || "0.0.0.0";
}

// Polar uses this to choose currency (INR + UPI for Indian buyers). Omit anything
// it might reject: empty, malformed, loopback, or private.
function customerIpAddress(raw) {
  const unwrapped = unwrapClientIp(raw);
  if (!unwrapped) return null;
  if (isIP(unwrapped) === 4) {
    const octets = unwrapped.split(".").map(Number);
    return isForwardableV4(octets) ? unwrapped : null;
  }
  if (isIP(unwrapped) !== 6) return null;
  const hextets = ipv6Hextets(unwrapped);
  if (!hextets) return null;
  const mapped = mappedV4(hextets);
  if (mapped) return isForwardableV4(mapped) ? mapped.join(".") : null;
  return isForwardableV6(hextets) ? unwrapped : null;
}

function unwrapClientIp(raw) {
  const value = String(raw ?? "").trim();
  if (!value) return null;
  const bracket = /^\[([^[\]]+)\](?::(\d{1,5}))?$/.exec(value);
  if (bracket) {
    if (bracket[2] !== undefined && Number(bracket[2]) > 65535) return null;
    return bracket[1];
  }
  const v4Port = /^(\d{1,3}(?:\.\d{1,3}){3}):(\d{1,5})$/.exec(value);
  if (v4Port) {
    if (Number(v4Port[2]) > 65535) return null;
    return v4Port[1];
  }
  const mappedPort = /^::ffff:(\d{1,3}(?:\.\d{1,3}){3}):(\d{1,5})$/i.exec(value);
  if (mappedPort) {
    if (Number(mappedPort[2]) > 65535) return null;
    return `::ffff:${mappedPort[1]}`;
  }
  return value;
}

function ipv6Hextets(ip) {
  let value = ip.toLowerCase();
  if (value.includes(".")) {
    const last = value.lastIndexOf(":");
    const octets = value.slice(last + 1).split(".");
    if (octets.length !== 4 || octets.some((part) => !/^\d{1,3}$/.test(part) || Number(part) > 255)) return null;
    const nums = octets.map(Number);
    const hi = ((nums[0] << 8) | nums[1]).toString(16);
    const lo = ((nums[2] << 8) | nums[3]).toString(16);
    value = `${value.slice(0, last)}:${hi}:${lo}`;
  }
  const halves = value.split("::");
  if (halves.length > 2) return null;
  const parseSide = (side) => {
    if (!side) return [];
    const parts = side.split(":");
    if (parts.some((part) => !/^[0-9a-f]{1,4}$/.test(part))) return null;
    return parts.map((part) => Number.parseInt(part, 16));
  };
  const left = parseSide(halves[0]);
  if (!left) return null;
  if (halves.length === 1) return left.length === 8 ? left : null;
  const right = parseSide(halves[1]);
  if (!right) return null;
  const missing = 8 - left.length - right.length;
  if (missing < 1) return null;
  return [...left, ...Array(missing).fill(0), ...right];
}

function mappedV4(hextets) {
  const mapped = hextets.slice(0, 5).every((part) => part === 0) && hextets[5] === 0xffff;
  if (!mapped) return null;
  return [(hextets[6] >> 8) & 255, hextets[6] & 255, (hextets[7] >> 8) & 255, hextets[7] & 255];
}

function isForwardableV4(octets) {
  const [a, b] = octets;
  if (a === 0 || a === 10 || a === 127) return false;
  if (a === 169 && b === 254) return false;
  if (a === 172 && b >= 16 && b <= 31) return false;
  if (a === 192 && b === 168) return false;
  return true;
}

function isForwardableV6(hextets) {
  if (hextets.every((part) => part === 0)) return false;
  if (hextets[7] === 1 && hextets.slice(0, 7).every((part) => part === 0)) return false;
  const first = hextets[0];
  if ((first & 0xfe00) === 0xfc00) return false;
  if ((first & 0xffc0) === 0xfe80) return false;
  return true;
}

export function verifyWebhook(raw, headers, secret, nowSec = Math.floor(Date.now() / 1000)) {
  const id = header(headers, "webhook-id");
  const ts = header(headers, "webhook-timestamp");
  const sigHeader = header(headers, "webhook-signature");
  if (!id || !ts || !sigHeader || !secret) return false;
  const tsNum = Number(ts);
  if (!Number.isFinite(tsNum) || Math.abs(nowSec - tsNum) > 300) return false;
  const keys = secret.startsWith("whsec_")
    ? [Buffer.from(secret.slice(6), "base64"), Buffer.from(secret)]
    : [Buffer.from(secret)];
  const parts = sigHeader.split(" ").map((p) => p.trim()).filter(Boolean);
  // Standard Webhooks allows one signature per rotation key. More than that is not a valid
  // header, and hashing the whole body once per candidate would let a caller set the cost.
  if (parts.length === 0 || parts.length > 3) return false;
  const payload = `${id}.${ts}.${raw}`;
  const expected = keys.map((key) => createHmac("sha256", key).update(payload).digest("base64"));
  return parts.some((part) => {
    const value = part.startsWith("v1,") ? part.slice(3) : part;
    return expected.some((sig) => safeEqual(value, sig));
  });
}

function polarBase(env) {
  return env.POLAR_ENVIRONMENT === "sandbox" ? "https://sandbox-api.polar.sh" : "https://api.polar.sh";
}

function upstreamTimeout(env) {
  const override = Number(env.UPSTREAM_TIMEOUT_MS);
  return Number.isFinite(override) && override > 0 ? override : UPSTREAM_TIMEOUT_MS;
}

function productId(env) {
  if (env.POLAR_PRODUCT_ID) return env.POLAR_PRODUCT_ID;
  return env.POLAR_ENVIRONMENT === "sandbox" ? SANDBOX_PRODUCT_ID : PRODUCT_ID;
}

export function createPolar(env, fetchImpl = fetch) {
  async function call(pathname, { method = "GET", body, auth = false } = {}) {
    const headers = { "Content-Type": "application/json", "Polar-Version": "2026-10" };
    if (auth) {
      if (!env.POLAR_ACCESS_TOKEN) {
        const err = new Error("POLAR_ACCESS_TOKEN is not set");
        err.status = 503;
        throw err;
      }
      headers.Authorization = `Bearer ${env.POLAR_ACCESS_TOKEN}`;
    }
    let res;
    let text;
    try {
      res = await fetchImpl(`${polarBase(env)}${pathname}`, {
        method,
        headers,
        body: body ? JSON.stringify(body) : undefined,
        signal: AbortSignal.timeout(upstreamTimeout(env)),
      });
      text = await res.text();
    } catch {
      // Polar did not answer in time. Routes treat this like any other upstream failure and fail closed.
      return { status: 504, json: null };
    }
    let json = null;
    try { json = text ? JSON.parse(text) : null; } catch { json = { raw: text }; }
    return { status: res.status, json };
  }
  const org = env.POLAR_ORG_ID || ORG_ID;
  return {
    org,
    async activate({ key, deviceId, label }) {
      return call("/v1/customer-portal/license-keys/activate", {
        method: "POST",
        body: { key, organization_id: org, label: label || "tokenmaxx", conditions: { device_id: deviceId } },
      });
    },
    async validate({ key, deviceId, activationId }) {
      return call("/v1/customer-portal/license-keys/validate", {
        method: "POST",
        body: {
          key,
          organization_id: org,
          activation_id: activationId || undefined,
          conditions: deviceId ? { device_id: deviceId } : undefined,
        },
      });
    },
    // Confirms a receipt key is still granted. Omits activation_id on purpose:
    // this benefit allows one device, and a browser download must not take that slot.
    async validateKey({ key, benefitId }) {
      const body = { key, organization_id: org };
      if (benefitId) body.benefit_id = benefitId;
      return call("/v1/license-keys/validate", { method: "POST", auth: true, body });
    },
    async deactivate({ key, activationId }) {
      return call("/v1/customer-portal/license-keys/deactivate", {
        method: "POST",
        body: { key, organization_id: org, activation_id: activationId },
      });
    },
    async createCheckout({ deviceId, successUrl, customerIp }) {
      const body = {
        products: [productId(env)],
        success_url: successUrl,
        metadata: deviceId ? { device_id: deviceId } : {},
      };
      if (customerIp) body.customer_ip_address = customerIp;
      return call("/v1/checkouts/", {
        method: "POST",
        auth: true,
        body,
      });
    },
    async getCheckout(id) {
      return call(`/v1/checkouts/${encodeURIComponent(id)}`, { auth: true });
    },
    async listKeys(customerId) {
      return call(`/v1/license-keys/?customer_id=${encodeURIComponent(customerId)}`, { auth: true });
    },
    async revokeKey(id) {
      return call(`/v1/license-keys/${id}`, { method: "PATCH", auth: true, body: { status: "revoked" } });
    },
    async getLicenseKey(id) {
      return call(`/v1/license-keys/${id}`, { auth: true });
    },
    async countSales() {
      const id = encodeURIComponent(productId(env));
      return call(`/v1/orders/?product_id=${id}&status=paid&status=partially_refunded&limit=1`, { auth: true });
    },
    async getProduct() {
      return call(`/v1/products/${productId(env)}`, { auth: true });
    },
    async setPrices(prices) {
      return call(`/v1/products/${productId(env)}`, { method: "PATCH", auth: true, body: { prices } });
    },
  };
}

export function priceForSales(sold) {
  let cents = PRICE_STEPS[0][1];
  for (const [at, step] of PRICE_STEPS) if (sold >= at) cents = step;
  return cents;
}

function livePrices(product) {
  return (product?.prices || []).filter((p) => !p.is_archived && p.amount_type === "fixed");
}

function dollars(cents) {
  return (cents / 100).toFixed(2);
}

function rupees(paise) {
  return String(Math.round(paise / 100));
}

// Other currencies keep their ratio to USD, rounded to a whole unit (₹400 at $3.99 becomes ₹426 at $4.25).
function scaled(amount, fromUsd, toUsd) {
  return Math.round((amount * toUsd) / fromUsd / 100) * 100;
}

// Public USD and INR amounts (smallest units) for the site: Polar is the source of truth, Redis only caches them.
async function currentPrices(store, polar) {
  const cached = store && (await store.get("price:live"));
  if (cached) return JSON.parse(cached);
  const res = await polar.getProduct();
  const prices = res.status < 400 ? livePrices(res.json) : [];
  const usd = prices.find((p) => p.price_currency === "usd");
  if (!usd) return null;
  const live = { usd: usd.price_amount, inr: prices.find((p) => p.price_currency === "inr")?.price_amount ?? null };
  if (store) await store.set("price:live", JSON.stringify(live), PRICE_CACHE_SEC);
  return live;
}

// Paid-order count for the site's progress bar; null when Polar can't say.
async function salesCount(store, polar) {
  const cached = store && (await store.get("sales:count"));
  if (cached) return Number(cached);
  const res = await polar.countSales();
  const sold = res.json?.pagination?.total_count;
  if (res.status >= 400 || !Number.isInteger(sold)) return null;
  if (store) await store.set("sales:count", String(sold), PRICE_CACHE_SEC);
  return sold;
}

// The next price step as the site shows it: spots left and how full this step is, never the total sold,
// so nobody can read the sales count off the API. Null once the cap is reached.
export function nextStep(sold, live) {
  const i = PRICE_STEPS.findIndex(([at]) => at > sold);
  if (i < 1) return null;
  const [from] = PRICE_STEPS[i - 1];
  const [at, cents] = PRICE_STEPS[i];
  const inr = live.inr === null ? null : rupees(scaled(live.inr, live.usd, cents));
  return { left: at - sold, progress: Math.round(((sold - from) / (at - from)) * 100) / 100, price: dollars(cents), inr };
}

// Re-derives the price from the paid-order count each time, so a failed update heals on the next sale.
// Only raises: a higher price set by hand in Polar stays.
// shortcut: two sales landing at once can both PATCH the same target; amounts end up the same.
export async function raisePrice(store, polar) {
  const counted = await polar.countSales();
  const sold = counted.json?.pagination?.total_count;
  if (counted.status >= 400 || !Number.isInteger(sold)) throw new Error(`count_failed:${counted.status}`);
  if (store) await store.set("sales:count", String(sold), PRICE_CACHE_SEC);
  const product = await polar.getProduct();
  if (product.status >= 400) throw new Error(`product_failed:${product.status}`);
  const prices = livePrices(product.json);
  const usd = prices.find((p) => p.price_currency === "usd");
  const target = priceForSales(sold);
  if (!usd || usd.price_amount >= target) return null;
  const next = prices.map((p) => ({
    amount_type: "fixed",
    price_currency: p.price_currency,
    price_amount: p === usd ? target : scaled(p.price_amount, usd.price_amount, target),
    ...(p.tax_behavior ? { tax_behavior: p.tax_behavior } : {}),
  }));
  const saved = await polar.setPrices(next);
  if (saved.status >= 400) throw new Error(`price_update_failed:${saved.status}`);
  const inr = next.find((p) => p.price_currency === "inr")?.price_amount ?? null;
  if (store) await store.set("price:live", JSON.stringify({ usd: target, inr }), PRICE_CACHE_SEC);
  return { sold, from: usd.price_amount, to: target };
}

function json(status, body, extraHeaders) {
  return { status, json: body, headers: { "cache-control": "no-store", ...(extraHeaders || {}) } };
}

function text(status, body, contentType, extraHeaders) {
  return {
    status,
    text: body,
    headers: { "content-type": contentType, "cache-control": "no-store", ...(extraHeaders || {}) },
  };
}

async function rateLimit(store, bucket, ip) {
  const rule = RATE[bucket];
  if (!rule) return null;
  const key = `rl:${bucket}:${ip}`;
  const current = await store.incr(key, rule.window);
  if (current > rule.limit) return json(429, { error: "rate_limited" }, { "retry-after": String(rule.window) });
  return null;
}

async function readRecord(store, key) {
  const raw = await store.get(`lic:${keyHash(key)}`);
  return raw ? JSON.parse(raw) : null;
}

async function writeRecord(store, key, record) {
  await store.set(`lic:${keyHash(key)}`, JSON.stringify(record));
}

async function createRecord(store, key, record) {
  const redisKey = `lic:${keyHash(key)}`;
  const payload = JSON.stringify(record);
  if (typeof store.createIfAbsent === "function") return store.createIfAbsent(redisKey, payload);
  if (await readRecord(store, key)) return false;
  await store.set(redisKey, payload);
  return true;
}

async function mergeGrantRecord(store, key, patch) {
  const redisKey = `lic:${keyHash(key)}`;
  if (typeof store.mergeGrant === "function") return store.mergeGrant(redisKey, patch);
  const current = (await readRecord(store, key)) || { key: patch.key, status: "active", device_id: null, activation_id: null };
  if (patch.polar_key_id) current.polar_key_id = patch.polar_key_id;
  if (patch.customer_id) current.customer_id = patch.customer_id;
  current.status = current.status === "revoked" || patch.revoked ? "revoked" : "active";
  await writeRecord(store, key, current);
  return current;
}

async function replaceRecord(store, key, expect, record) {
  const redisKey = `lic:${keyHash(key)}`;
  const payload = JSON.stringify(record);
  if (typeof store.replaceIf === "function") return store.replaceIf(redisKey, expect, payload);
  const current = await readRecord(store, key);
  if (!sameBinding(current, expect)) return false;
  await store.set(redisKey, payload);
  return true;
}

function licenseError(kind) {
  if (kind === "missing" || kind === "invalid") return json(401, { error: kind === "missing" ? "missing_key" : "invalid_key" });
  if (kind === "revoked") return json(403, { error: "revoked" });
  if (kind === "device") return json(403, { error: "device_mismatch" });
  return json(403, { error: kind });
}

function issueToken(env, key, deviceId, nowSec) {
  if (!env.LICENSE_TOKEN_PRIVATE_KEY) return null;
  const validUntil = nowSec + GRACE_SEC;
  return signLicenseToken(env.LICENSE_TOKEN_PRIVATE_KEY, { deviceId, key, validUntil });
}

function grantBody(env, key, deviceId, activationId, nowSec, hardwareId = null) {
  const token = issueToken(env, key, deviceId, nowSec);
  const binding = token && hardwareId
    ? signHardwareBinding(env.LICENSE_TOKEN_PRIVATE_KEY, { deviceId, hardwareId, validUntil: token.valid_until })
    : null;
  return {
    ok: true,
    activation_id: activationId || null,
    device_id: deviceId,
    status: "granted",
    grace_seconds: GRACE_SEC,
    ...(token || {}),
    ...(binding || {}),
  };
}

let manifestCache = { token: "", at: 0, manifest: null };

async function loadManifest(env, store, deps) {
  if (deps.manifest) return deps.manifest;
  if (store) {
    const raw = await store.get("release:latest");
    if (raw) return JSON.parse(raw);
  }
  if (env.RELEASE_MANIFEST_JSON) return JSON.parse(env.RELEASE_MANIFEST_JSON);
  if (typeof deps.readBlob !== "function" && !env.BLOB_READ_WRITE_TOKEN) return null;
  const cacheToken = typeof deps.readBlob === "function"
    ? (deps.manifestCacheKey ? `deps:${deps.manifestCacheKey}` : "")
    : env.BLOB_READ_WRITE_TOKEN;
  if (cacheToken && manifestCache.token === cacheToken && Date.now() - manifestCache.at < MANIFEST_TTL_MS) {
    return manifestCache.manifest;
  }
  const raw = typeof deps.readBlob === "function"
    ? await deps.readBlob("releases/latest.json")
    : await withTimeout(readPrivateBlob(env, "releases/latest.json"), upstreamTimeout(env));
  const manifest = raw ? JSON.parse(raw) : null;
  if (cacheToken) manifestCache = { token: cacheToken, at: Date.now(), manifest };
  return manifest;
}

/** Race a dependency call against a clock, because the storage client takes no timeout of its own. */
function withTimeout(promise, ms) {
  let timer;
  const limit = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error("upstream_timeout")), ms);
    timer.unref?.();
  });
  return Promise.race([promise, limit]).finally(() => clearTimeout(timer));
}

async function readPrivateBlob(env, pathname) {
  const { get } = await import("@vercel/blob");
  const result = await get(pathname, {
    access: "private",
    token: env.BLOB_READ_WRITE_TOKEN,
    useCache: false,
  });
  if (!result || result.statusCode === 404 || !result.stream) return null;
  if (result.statusCode !== 200) throw new Error(`blob read failed (${result.statusCode})`);
  return await new Response(result.stream).text();
}

function semverParts(v) {
  return String(v || "0.0.0").replace(/^v/, "").split(".").map((n) => parseInt(n, 10) || 0);
}

export function isNewer(latest, current) {
  const a = semverParts(latest);
  const b = semverParts(current);
  const n = Math.max(a.length, b.length);
  for (let i = 0; i < n; i++) {
    const d = (a[i] || 0) - (b[i] || 0);
    if (d > 0) return true;
    if (d < 0) return false;
  }
  return false;
}

function signingSecret(env) {
  return env.DOWNLOAD_SIGNING_SECRET || "";
}

/**
 * `stream` picks the delivery mode for a client that sends its licence in headers (the Sparkle
 * updater). A redirect would carry those headers to the storage host, so such clients get the
 * bytes through this API instead. The signature covers the same fields in both modes.
 */
function signDownload(env, { platform, pathname, exp, key, device, host, stream = false }) {
  const secret = signingSecret(env);
  const hash = keyHash(key);
  // device is only part of update-feed signatures. Installer downloads omit it.
  const payload = downloadPayload(platform, pathname, exp, hash, device, Boolean(stream));
  const sig = hmac(secret, payload);
  const q = new URLSearchParams({ platform, path: pathname, exp: String(exp), kh: hash, sig });
  if (device) q.set("device", device);
  if (stream) q.set("stream", "1");
  return `${apiOrigin(env, host)}/api/download/file?${q}`;
}

function downloadOk(env, query, nowSec) {
  const secret = signingSecret(env);
  if (!secret) return "unconfigured";
  const exp = Number(query.exp || 0);
  if (!exp || exp < nowSec) return "expired";
  const expected = hmac(secret, downloadPayload(query.platform, query.path, query.exp, query.kh, query.device, query.stream === "1"));
  if (!safeEqual(query.sig || "", expected)) return "bad_sig";
  return "ok";
}

/**
 * The delivery mode is part of the signature, so a redirect link cannot be turned into a proxied
 * one or back. A streamed link carries a prefix rather than a suffix: the fields are separated by
 * dots, and a device id ending in ".stream" would otherwise give a redirect link the same
 * signature as a streamed one for the shorter id.
 */
function downloadPayload(platform, pathname, exp, hash, device, stream) {
  const base = `${platform}.${pathname}.${exp}.${hash}.${device || ""}`;
  return stream ? `stream.${base}` : base;
}

async function presignOrLocal(env, pathname) {
  if (env.LOCAL_RELEASE_DIR) {
    const file = path.join(env.LOCAL_RELEASE_DIR, path.basename(pathname));
    const buf = await readFile(file);
    return { kind: "file", body: buf, filename: path.basename(pathname) };
  }
  if (!env.BLOB_READ_WRITE_TOKEN) return { kind: "missing" };
  const signed = await withTimeout((async () => {
    const { issueSignedToken, presignUrl } = await import("@vercel/blob");
    const validUntil = Date.now() + DOWNLOAD_TTL_SEC * 1000;
    const issued = await issueSignedToken({
      pathname,
      operations: ["get"],
      validUntil,
      token: env.BLOB_READ_WRITE_TOKEN,
    });
    return presignUrl(
      { clientSigningToken: issued.clientSigningToken, delegationToken: issued.delegationToken },
      { operation: "get", pathname, access: "private", validUntil, useCache: false },
    );
  })(), upstreamTimeout(env));
  return { kind: "redirect", url: signed.presignedUrl };
}

function artifact(manifest, platform) {
  if (!manifest) return null;
  // Windows buyers get tokenmaxx-<version>-windows-x64.zip once that asset is
  // on manifest.windows. Mac buyers get manifest.mac. Either can be absent.
  if (platform === "windows") return manifest.windows || null;
  return manifest.mac || null;
}

function feedAuth(record, deviceId, hardwareId = "") {
  if (!record) return "invalid";
  if (record.status === "revoked") return "revoked";
  if (!deviceId) return "device";
  if (record.device_id && record.device_id !== deviceId) return "device";
  if (!record.device_id) return "device";
  if (contradictsHardware(record, hardwareId)) return "device";
  return "ok";
}

const HARDWARE_ID_PATTERN = /^[a-f0-9]{64}$/;

// The hardware id a client sent: "" when it sent none, null when what it sent is not
// one (it must be 64 lowercase hex characters), and otherwise the id itself.
function hardwareIdFrom(body, headers) {
  const raw = body.hardware_id ?? header(headers, "x-airlock-hardware-id");
  if (raw === undefined || raw === null || raw === "") return "";
  return typeof raw === "string" && HARDWARE_ID_PATTERN.test(raw) ? raw : null;
}

// A license bound to one Mac answers only that Mac. Records written before hardware
// binding existed carry no hardware id, so they stay open until a request that has
// already proved the device (same device id, or a new activation Polar accepted)
// binds one. Activate, validate and deactivate all refuse a missing id once bound.
function otherHardware(record, hardwareId) {
  return Boolean(record?.hardware_id) && record.hardware_id !== hardwareId;
}

// Downloads and update checks may arrive without a hardware id: the receipt page
// downloads from a browser, and an app version that predates hardware binding sends
// none. For those, only an id that names another Mac is a mismatch.
function contradictsHardware(record, hardwareId) {
  return Boolean(hardwareId) && otherHardware(record, hardwareId);
}

function escapeXml(s) {
  return String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/"/g, "&quot;");
}

function appcastXml({ version, build, notes, url, signature, size, feed }) {
  const ver = build || version;
  const sig = signature ? ` sparkle:edSignature="${escapeXml(signature)}"` : "";
  const item = url
    ? `<item>
      <title>Version ${escapeXml(version)}</title>
      <sparkle:version>${escapeXml(ver)}</sparkle:version>
      <sparkle:shortVersionString>${escapeXml(version)}</sparkle:shortVersionString>
      <sparkle:minimumSystemVersion>14.0</sparkle:minimumSystemVersion>
      <description><![CDATA[${notes || ""}]]></description>
      <enclosure url="${escapeXml(url)}" length="${Number(size) || 0}" type="application/octet-stream" sparkle:os="macos"${sig}/>
    </item>`
    : "";
  return `<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
  <channel>
    <title>tokenmaxx</title>
    <link>${escapeXml(feed || `${API_ORIGIN}${APPCAST_PATH}`)}</link>
    ${item}
  </channel>
</rss>`;
}

function wantsAppcast(pathname, headers, query) {
  if (pathname.endsWith("appcast.xml") || pathname.endsWith("/appcast")) return true;
  if (query.format === "appcast") return true;
  const accept = header(headers, "accept");
  if (accept.includes("application/rss+xml") || accept.includes("application/xml")) return true;
  return header(headers, "user-agent").includes("Sparkle/");
}

export async function handle(request, deps = {}) {
  const env = { ...process.env, ...(deps.env || {}) };
  const store = Object.hasOwn(deps, "store") ? deps.store : openStore(env);
  const polar = deps.polar || createPolar(env, deps.fetchImpl);
  const nowSec = deps.now ? deps.now() : Math.floor(Date.now() / 1000);
  const method = (request.method || "GET").toUpperCase();
  const url = new URL(request.url || request.path || "/", "https://tokenmaxx.pro");
  const pathname = url.pathname.replace(/\/$/, "") || "/";
  const query = { ...Object.fromEntries(url.searchParams), ...(request.query || {}) };
  const headers = request.headers || {};
  const requestHost = header(headers, "x-forwarded-host") || header(headers, "host");
  const ip = clientIp(headers, request.ip);
  let body = request.body;
  if (typeof body === "string" && body) {
    try { body = JSON.parse(body); } catch { body = {}; }
  }
  body = body || {};
  const licenseKey = body.key || header(headers, "x-license-key") || bearer(headers);
  const deviceId = body.device_id || header(headers, "x-airlock-device-id") || query.device_id || "";
  const checkoutId = String(query.checkout_id || "");
  const hardwareRaw = hardwareIdFrom(body, headers);
  const hardwareId = hardwareRaw ?? "";

  // One ceiling per address across every public route. The readiness probe and Polar's webhooks
  // are not subject to it: the probe must answer under any load, and webhooks are authenticated
  // and arrive in bursts from a few addresses.
  if (store && pathname !== READINESS_PATH && pathname !== WEBHOOK_PATH) {
    try {
      const limited = await rateLimit(store, "global", ip);
      if (limited) return limited;
    } catch {
      // The limiter's own store is unavailable. The route decides what to do about that.
    }
  }

  if (pathname === "/api/checkout" && method === "GET" && checkoutId) {
    return checkoutLookup(polar, store, env, ip, checkoutId);
  }

  // Creating a checkout is POST-only: a plain link or an image tag must not be able to start one.
  if (pathname === "/api/checkout" && method === "GET") {
    return json(405, { error: "method_not_allowed" }, { allow: "POST" });
  }

  if (pathname === "/api/checkout" && method === "POST") {
    if (!store && deviceId) return json(503, { error: "store_unconfigured" });
    if (store) {
      const limited = await rateLimit(store, "checkout", ip);
      if (limited) return limited;
    }
    const success = `${env.SITE_URL || SITE}/success?checkout_id={CHECKOUT_ID}`;
    let created;
    try {
      created = await polar.createCheckout({
        deviceId,
        successUrl: success,
        customerIp: customerIpAddress(ip),
      });
    } catch (err) {
      return json(err.status || 503, { error: "polar_unconfigured" });
    }
    if (created.status >= 400 || !created.json?.url) return json(502, { error: "checkout_failed" });
    if (store && deviceId) {
      await store.del(`claim:${deviceId}`);
      await store.set(`checkout-device:${created.json.id}`, deviceId, CHECKOUT_DEVICE_TTL_SEC);
    }
    return json(200, { url: created.json.url, id: created.json.id });
  }

  if (pathname === "/api/checkout/session" && method === "GET") {
    return checkoutLookup(polar, store, env, ip, checkoutId);
  }

  if (pathname === "/api/license/activate" && method === "POST") {
    if (!store) return json(503, { error: "store_unconfigured" });
    const limited = await rateLimit(store, "activate", ip);
    if (limited) return limited;
    if (!licenseKey) return licenseError("missing");
    if (!singleLine(deviceId)) return json(400, { error: "bad_device" });
    if (hardwareRaw === null) return json(400, { error: "bad_hardware" });
    const record = await readRecord(store, licenseKey);
    if (record?.status === "revoked") return licenseError("revoked");
    if (record?.device_id && record.device_id !== deviceId) return licenseError("device");
    if (otherHardware(record, hardwareId)) return licenseError("device");
    if (record?.device_id === deviceId && record.activation_id) {
      const checked = await polar.validate({ key: licenseKey, deviceId, activationId: record.activation_id });
      if (checked.status === 403) return licenseError("revoked");
      if (checked.status >= 400 && checked.status !== 404) return json(502, { error: "polar_error" });
      if (checked.status !== 404) {
        const sameBenefit = await benefitAllowed(polar, env, { ...checked.json, license_key_id: checked.json?.license_key_id || record.polar_key_id });
        if (sameBenefit.error) return json(502, { error: "polar_error" });
        if (!sameBenefit.ok) return licenseError("invalid");
        const again = await readRecord(store, licenseKey);
        if (!again || again.status === "revoked") return licenseError("revoked");
        if (again.device_id !== deviceId || again.activation_id !== record.activation_id) return licenseError("device");
        if (otherHardware(again, hardwareId)) return licenseError("device");
        again.last_ok = nowSec;
        // The hardware id as just read: a request that bound another Mac in between makes this fail.
        const seenHardware = again.hardware_id || "";
        if (hardwareId) again.hardware_id = hardwareId;
        const kept = await replaceRecord(store, licenseKey, {
          device_id: deviceId,
          activation_id: record.activation_id,
          hardware_id: seenHardware,
        }, again);
        if (!kept) return licenseError("device");
        const sameDevice = grantBody(env, licenseKey, deviceId, record.activation_id, nowSec, again.hardware_id);
        if (!sameDevice.token) return json(503, { error: "license_signer_unconfigured" });
        return json(200, sameDevice);
      }
    }
    const activated = await polar.activate({ key: licenseKey, deviceId, label: body.label || "tokenmaxx" });
    if (activated.status === 404) return licenseError("invalid");
    if (activated.status === 403) return licenseError("device");
    if (activated.status >= 400) return json(502, { error: "polar_error" });
    const activationId = activated.json?.id || null;
    const polarKeyId = activated.json?.license_key_id || activated.json?.license_key?.id || record?.polar_key_id || null;
    const allowed = await benefitAllowed(polar, env, activated.json);
    if (allowed.error) return json(502, { error: "polar_error" });
    if (!allowed.ok) return licenseError("invalid");
    const duringActivate = await readRecord(store, licenseKey);
    if (duringActivate?.status === "revoked") return licenseError("revoked");
    if (duringActivate?.device_id && duringActivate.device_id !== deviceId) return licenseError("device");
    if (otherHardware(duringActivate, hardwareId)) return licenseError("device");
    const nextRecord = {
      key: licenseKey,
      device_id: deviceId,
      activation_id: activationId,
      hardware_id: hardwareId || null,
      polar_key_id: polarKeyId,
      status: "active",
      last_ok: nowSec,
    };
    // A download recovery can insert an unbound row while Polar is activating.
    // Attach this activation to that row. Leaving it unbound makes the next
    // attempt call Polar again and burn the one-device limit.
    const claimed = await claimActivation(store, licenseKey, nextRecord);
    if (claimed.error === "revoked") return licenseError("revoked");
    if (claimed.error) return licenseError("device");
    const winner = await readRecord(store, licenseKey);
    if (!winner || winner.status === "revoked" || winner.device_id !== deviceId || winner.activation_id !== activationId) {
      return licenseError(winner?.status === "revoked" ? "revoked" : "device");
    }
    const granted = grantBody(env, licenseKey, deviceId, winner.activation_id, nowSec, winner.hardware_id);
    if (!granted.token) return json(503, { error: "license_signer_unconfigured" });
    return json(200, granted);
  }

  if (pathname === "/api/license/validate" && method === "POST") {
    if (!store) return json(503, { error: "store_unconfigured" });
    const limited = await rateLimit(store, "validate", ip);
    if (limited) return limited;
    if (!licenseKey) return licenseError("missing");
    if (!singleLine(deviceId)) return json(400, { error: "bad_device" });
    if (hardwareRaw === null) return json(400, { error: "bad_hardware" });
    const record = await readRecord(store, licenseKey);
    if (!record) return licenseError("invalid");
    if (record.status === "revoked") return licenseError("revoked");
    if (!deviceId || record.device_id !== deviceId) return licenseError("device");
    if (otherHardware(record, hardwareId)) return licenseError("device");
    const checked = await polar.validate({
      key: licenseKey,
      deviceId,
      activationId: record.activation_id,
    });
    if (checked.status === 404) {
      const still = await keyStillGranted(polar, env, record);
      if (still.error) return json(502, { error: "polar_error" });
      const latest = (await readRecord(store, licenseKey)) || record;
      if (!still.ok || latest.status === "revoked") {
        await markRevoked(store, licenseKey);
        return licenseError("revoked");
      }
      // Only if the binding is still the one just read. The app may have activated again while
      // Polar was answering, and that newer activation must not be cleared.
      const seen = {
        device_id: latest.device_id,
        activation_id: latest.activation_id,
        hardware_id: latest.hardware_id || "",
      };
      latest.activation_id = null;
      const kept = await replaceRecord(store, licenseKey, seen, latest);
      // Answered as a temporary failure: app version 1.0.3 clears its stored key on any 4xx here.
      if (!kept) return json(503, { error: "conflict" });
      return json(409, { error: "activation_missing" });
    }
    if (checked.status === 403) {
      await markRevoked(store, licenseKey);
      return licenseError("revoked");
    }
    if (checked.status >= 400) return json(502, { error: "polar_error" });
    const allowed = await benefitAllowed(polar, env, { ...checked.json, license_key_id: checked.json?.license_key_id || record.polar_key_id });
    if (allowed.error) return json(502, { error: "polar_error" });
    if (!allowed.ok) return licenseError("invalid");
    const latest = await readRecord(store, licenseKey);
    if (!latest || latest.status === "revoked") return licenseError("revoked");
    if (latest.device_id !== deviceId || latest.activation_id !== record.activation_id) return licenseError("device");
    if (otherHardware(latest, hardwareId)) return licenseError("device");
    latest.last_ok = nowSec;
    // The hardware id as just read: a request that bound another Mac in between makes this fail.
    const seenHardware = latest.hardware_id || "";
    if (hardwareId) latest.hardware_id = hardwareId;
    const kept = await replaceRecord(store, licenseKey, {
      device_id: deviceId,
      activation_id: record.activation_id,
      hardware_id: seenHardware,
    }, latest);
    if (!kept) return licenseError("device");
    const granted = grantBody(env, licenseKey, deviceId, record.activation_id, nowSec, latest.hardware_id);
    if (!granted.token) return json(503, { error: "license_signer_unconfigured" });
    return json(200, granted);
  }

  if (pathname === "/api/license/deactivate" && method === "POST") {
    if (!store) return json(503, { error: "store_unconfigured" });
    const limited = await rateLimit(store, "activate", ip);
    if (limited) return limited;
    if (!licenseKey) return licenseError("missing");
    if (hardwareRaw === null) return json(400, { error: "bad_hardware" });
    const record = await readRecord(store, licenseKey);
    if (!record) return licenseError("invalid");
    if (record.status === "revoked") return licenseError("revoked");
    if (!deviceId || record.device_id !== deviceId) return licenseError("device");
    if (otherHardware(record, hardwareId)) return licenseError("device");
    const activationId = body.activation_id || record.activation_id;
    if (activationId) {
      const result = await polar.deactivate({ key: licenseKey, activationId });
      if (result.status >= 400 && result.status !== 404) return json(502, { error: "polar_error" });
    }
    const latest = await readRecord(store, licenseKey);
    if (!latest || latest.status === "revoked") return licenseError("revoked");
    if (otherHardware(latest, hardwareId)) return licenseError("device");
    const cleared = { ...latest, device_id: null, activation_id: null, hardware_id: null, status: "active" };
    const kept = await replaceRecord(store, licenseKey, {
      device_id: latest.device_id,
      activation_id: latest.activation_id,
      hardware_id: latest.hardware_id || "",
    }, cleared);
    if (!kept) {
      const after = await readRecord(store, licenseKey);
      if (after?.status === "revoked") return licenseError("revoked");
      return json(409, { error: "conflict" });
    }
    return json(200, { ok: true, status: "deactivated" });
  }

  if (pathname === "/api/license/claim" && method === "GET") {
    if (!store) return json(503, { error: "store_unconfigured" });
    const limited = await rateLimit(store, "claim", ip);
    if (limited) return limited;
    if (!deviceId) return json(401, { error: "missing_device" });
    const raw = await store.get(`claim:${deviceId}`);
    if (!raw) return json(404, { error: "pending" });
    const claim = JSON.parse(raw);
    const claimed = claim.key ? await readRecord(store, claim.key) : null;
    if (!claimed || claimed.status === "revoked") {
      await store.del(`claim:${deviceId}`);
      return json(404, { error: "pending" });
    }
    return json(200, claim);
  }

  if (pathname === "/api/polar/webhook" && method === "POST") {
    const raw = request.rawBody ?? (typeof request.body === "string" ? request.body : JSON.stringify(request.body || {}));
    if (!env.POLAR_WEBHOOK_SECRET) return json(503, { error: "webhook_unconfigured" });
    if (!verifyWebhook(raw, headers, env.POLAR_WEBHOOK_SECRET, nowSec)) return json(403, { received: false });
    if (!store) return json(503, { error: "store_unconfigured" });
    const wid = header(headers, "webhook-id");
    if (wid && (await store.get(`wh:${wid}`))) return json(202, { received: true, duplicate: true });
    let event;
    try { event = JSON.parse(raw); } catch { return json(400, { received: false }); }
    try {
      await applyWebhook(store, polar, env, event);
    } catch {
      return json(503, { received: false });
    }
    if (event.type === "order.paid") {
      // Never fail license delivery over pricing; the next sale retries.
      try {
        const raised = await raisePrice(store, polar);
        if (raised) console.log(`price raised ${raised.from} -> ${raised.to} cents at ${raised.sold} sales`);
      } catch (err) {
        console.error(`price raise failed: ${err.message}`);
      }
    }
    if (wid) await store.set(`wh:${wid}`, "1", 7 * 24 * 3600);
    return json(202, { received: true });
  }

  if (pathname === "/api/download/file" && method === "GET") {
    if (!store) return json(503, { error: "store_unconfigured" });
    const limited = await rateLimit(store, "download", ip);
    if (limited) return limited;
    const verdict = downloadOk(env, query, nowSec);
    if (verdict === "unconfigured") return json(503, { error: "signing_unconfigured" });
    if (verdict === "expired") return json(403, { error: "expired_url" });
    if (verdict !== "ok") return json(403, { error: "bad_signature" });
    const raw = await store.get(`lic:${query.kh}`);
    if (!raw) return json(401, { error: "invalid_key" });
    const record = JSON.parse(raw);
    if (record.status === "revoked") return json(403, { error: "revoked" });
    if (!(await grantStillValid(store, polar, env, record, query.kh))) return json(403, { error: "revoked" });
    let located;
    try {
      located = typeof deps.presignUrl === "function"
        ? { kind: "redirect", url: await deps.presignUrl(query.path) }
        : await presignOrLocal(env, query.path);
    } catch {
      return json(502, { error: "blob_error" });
    }
    if (located.kind === "missing") return json(503, { error: "blob_unconfigured" });
    if (located.kind === "redirect") {
      if (query.stream === "1") {
        return streamRelease(located.url, query.path, deps, Number(env.STREAM_IDLE_TIMEOUT_MS) || STREAM_IDLE_TIMEOUT_MS);
      }
      return { status: 302, redirect: located.url, headers: { location: located.url, "cache-control": "no-store" } };
    }
    return {
      status: 200,
      raw: located.body,
      headers: {
        "content-type": "application/octet-stream",
        "content-disposition": `attachment; filename="${located.filename}"`,
        "cache-control": "no-store",
      },
    };
  }

  const downloadMatch = pathname.match(/^\/api\/download\/(mac|windows)$/);
  if (downloadMatch && method === "GET") {
    if (!store) return json(503, { error: "store_unconfigured" });
    const limited = await rateLimit(store, "download", ip);
    if (limited) return limited;
    if (!licenseKey) return licenseError("missing");
    if (hardwareRaw === null) return json(400, { error: "bad_hardware" });
    let record = await readRecord(store, licenseKey);
    if (!record) {
      const recovered = await recoverDownloadGrant(polar, env, store, licenseKey);
      if (recovered.error === "invalid") return licenseError("invalid");
      if (recovered.error === "revoked") return licenseError("revoked");
      if (recovered.error === "polar_unconfigured") return json(503, { error: "polar_unconfigured" });
      if (recovered.error) return json(502, { error: "polar_error" });
      record = recovered.record;
    }
    if (!record) return licenseError("invalid");
    if (record.status === "revoked") return licenseError("revoked");
    if (!(await grantStillValid(store, polar, env, record, keyHash(licenseKey)))) return licenseError("revoked");
    // The receipt page downloads from a browser that sends no hardware id, so a missing
    // one is allowed. One that names another Mac is not.
    if (contradictsHardware(record, hardwareId)) return licenseError("device");
    const manifest = await loadManifest(env, store, deps);
    const platform = downloadMatch[1];
    const file = artifact(manifest, platform);
    if (!file?.blob_path) return json(404, { error: "no_release" });
    if (!signingSecret(env)) return json(503, { error: "signing_unconfigured" });
    const exp = nowSec + DOWNLOAD_TTL_SEC;
    // Installers are not device-gated. Any valid, non-revoked key can download,
    // including from another browser, and this does not take the activation slot.
    const urlOut = signDownload(env, { platform, pathname: file.blob_path, exp, key: licenseKey, host: requestHost });
    return json(200, {
      url: urlOut,
      expires_at: new Date(exp * 1000).toISOString(),
      sha256: file.sha256 || null,
      size: file.size || null,
      filename: file.filename || null,
      signed: Boolean(file.signed),
      notarized: Boolean(file.notarized),
    });
  }

  if (pathname === "/api/price" && method === "GET") {
    const live = await currentPrices(store, polar).catch(() => null);
    if (!live) return json(503, { error: "price_unavailable" });
    const sold = await salesCount(store, polar).catch(() => null);
    const next = sold === null ? null : nextStep(sold, live);
    const inr = live.inr === null ? null : rupees(live.inr);
    return json(200, { price: dollars(live.usd), inr, next }, { "cache-control": "public, max-age=30" });
  }

  if (pathname === "/api/release" && method === "GET") {
    if (store) {
      const limited = await rateLimit(store, "release", ip);
      if (limited) return limited;
    }
    const manifest = await loadManifest(env, store, deps);
    return json(200, {
      price: dollars((await currentPrices(store, polar).catch(() => null))?.usd ?? PRICE_CENTS),
      version: manifest?.version || null,
      macos_signed: Boolean(manifest?.mac?.signed),
      macos_notarized: Boolean(manifest?.mac?.notarized),
      windows_signed: Boolean(manifest?.windows?.signed),
      mac: Boolean(manifest?.mac?.blob_path),
      windows: Boolean(manifest?.windows?.blob_path),
      portal_url: env.POLAR_CUSTOMER_PORTAL_URL || "https://polar.sh/serein/portal",
    });
  }

  if (pathname === "/api/portal" && method === "GET") {
    const dest = env.POLAR_CUSTOMER_PORTAL_URL || "https://polar.sh/serein/portal";
    return { status: 302, redirect: dest, headers: { location: dest } };
  }

  if (pathname.startsWith("/api/update/") && method === "GET") {
    if (!store) return json(503, { error: "store_unconfigured" });
    const limited = await rateLimit(store, "download", ip);
    if (limited) return limited;
    if (!licenseKey) return json(401, { error: "missing_key" });
    if (hardwareRaw === null) return json(400, { error: "bad_hardware" });
    const record = await readRecord(store, licenseKey);
    const auth = feedAuth(record, deviceId, hardwareId);
    if (auth !== "ok") return json(401, { error: auth === "invalid" ? "invalid_key" : auth === "revoked" ? "revoked" : "device_mismatch" });
    if (!(await grantStillValid(store, polar, env, record, keyHash(licenseKey)))) return json(403, { error: "revoked" });
    const parts = pathname.split("/").filter(Boolean);
    const manifest = await loadManifest(env, store, deps);
    const appcast = wantsAppcast(pathname, headers, query);
    const platform = parts[2] === "appcast.xml" || parts[2] === "appcast" ? "mac" : parts[2];
    const current = parts[4] || query.version || "0.0.0";
    const file = artifact(manifest, platform === "windows" ? "windows" : "mac");
    const offered = platform === "windows" ? (file?.version || manifest?.version) : manifest?.version;
    const newer = file && offered && isNewer(offered, current);
    if (!file || !newer) {
      if (appcast) return text(200, appcastXml({ version: manifest?.version || current, feed: `${apiOrigin(env, requestHost)}${APPCAST_PATH}` }), "application/rss+xml");
      return json(200, { update_available: false, version: offered || null, current });
    }
    if (!signingSecret(env)) return json(503, { error: "signing_unconfigured" });
    const exp = nowSec + DOWNLOAD_TTL_SEC;
    const plat = platform === "windows" ? "windows" : "mac";
    const urlOut = signDownload(env, { platform: plat, pathname: file.blob_path, exp, key: licenseKey, device: deviceId, host: requestHost, stream: true });
    if (appcast || plat === "mac" && pathname.includes("appcast")) {
      return text(200, appcastXml({
        version: manifest.version,
        build: manifest.build || manifest.version,
        notes: manifest.notes || "",
        url: urlOut,
        signature: file.ed_signature || "",
        size: file.size || 0,
        feed: `${apiOrigin(env, requestHost)}${APPCAST_PATH}`,
      }), "application/rss+xml");
    }
    return json(200, {
      update_available: true,
      version: offered,
      notes: manifest.notes || "",
      sha256: file.sha256,
      size: file.size || 0,
      url: urlOut,
      ed_signature: file.ed_signature || null,
      filename: file.filename || null,
      signed: Boolean(file.signed),
    });
  }

  if (pathname === "/api/ready" && method === "GET") {
    const report = await healthReport(env, store);
    return json(report.status, { ok: report.json.ok });
  }

  if (pathname === "/api/health" && method === "GET") {
    if (!healthAuthorized(env, headers)) return json(404, { error: "not_found" });
    return await healthReport(env, store);
  }

  return json(404, { error: "not_found" });
}

function healthAuthorized(env, headers) {
  const expected = typeof env.HEALTH_CHECK_TOKEN === "string" ? env.HEALTH_CHECK_TOKEN.trim() : "";
  if (!expected) return false;
  const provided = bearer(headers);
  if (!provided) return false;
  return safeEqual(provided, expected);
}

async function healthReport(env, store) {
  let redisOk = Boolean(store);
  if (store && typeof store.ping === "function") {
    try {
      await store.ping();
      redisOk = true;
    } catch {
      redisOk = false;
    }
  }
  const checks = [
    { name: "POLAR_ACCESS_TOKEN", ok: nonempty(env.POLAR_ACCESS_TOKEN) },
    { name: "POLAR_WEBHOOK_SECRET", ok: nonempty(env.POLAR_WEBHOOK_SECRET) },
    { name: "DOWNLOAD_SIGNING_SECRET", ok: nonempty(env.DOWNLOAD_SIGNING_SECRET) },
    { name: "BLOB_READ_WRITE_TOKEN", ok: nonempty(env.BLOB_READ_WRITE_TOKEN) },
    { name: "REDIS_URL", ok: redisOk },
    { name: "LICENSE_TOKEN_PRIVATE_KEY", ok: licenseSeedOk(env.LICENSE_TOKEN_PRIVATE_KEY) },
  ];
  const ok = checks.every((item) => item.ok);
  return json(ok ? 200 : 503, { ok, checks });
}

function nonempty(value) {
  return typeof value === "string" && value.trim().length > 0;
}

function licenseSeedOk(value) {
  if (!nonempty(value)) return false;
  try {
    edPrivateKey(value.trim());
    return true;
  } catch {
    return false;
  }
}

function bearer(headers) {
  const value = header(headers, "authorization");
  if (value.toLowerCase().startsWith("bearer ")) return value.slice(7).trim();
  return "";
}

// A buyer who closed the tab still has the Polar key. Mirror a granted key into
// Redis without a device binding so the signed installer URL can be issued.
// Never calls activate: that would spend the one-device slot on the browser id.
async function recoverDownloadGrant(polar, env, store, licenseKey) {
  if (typeof polar.validateKey !== "function") return { error: "polar_unconfigured" };
  let checked;
  try {
    checked = await polar.validateKey({ key: licenseKey, benefitId: expectedBenefit(env) });
  } catch (err) {
    return { error: err.status === 503 ? "polar_unconfigured" : "polar_error" };
  }
  if (checked.status === 404) return { error: "invalid" };
  if (checked.status >= 400) return { error: "polar_error" };
  const body = checked.json || {};
  if (body.benefit_id !== expectedBenefit(env)) return { error: "invalid" };
  if (body.key && body.key !== licenseKey) return { error: "invalid" };
  if (body.status !== "granted") {
    return { error: body.status === "revoked" || body.status === "disabled" ? "revoked" : "invalid" };
  }
  await createRecord(store, licenseKey, {
    key: licenseKey,
    device_id: null,
    activation_id: null,
    hardware_id: null,
    polar_key_id: body.id || null,
    customer_id: body.customer_id || null,
    status: "active",
  });
  const record = await readRecord(store, licenseKey);
  if (!record) return { error: "invalid" };
  if (record.status === "revoked") return { error: "revoked" };
  return { record };
}

// Bind a Polar activation onto the license row. An unbound row (no device yet)
// is the download-recovery placeholder and must take this activation. A row
// already bound to another device is left alone.
async function claimActivation(store, licenseKey, nextRecord) {
  for (let attempt = 0; attempt < 3; attempt++) {
    const current = await readRecord(store, licenseKey);
    if (current?.status === "revoked") return { error: "revoked" };
    if (current?.device_id && current.device_id !== nextRecord.device_id) return { error: "device" };
    if (otherHardware(current, nextRecord.hardware_id || "")) return { error: "device" };
    if (current && current.device_id === nextRecord.device_id && current.activation_id === nextRecord.activation_id) {
      return { ok: true };
    }
    if (!current) {
      const created = await createRecord(store, licenseKey, nextRecord);
      if (created) return { ok: true };
      continue;
    }
    const attached = {
      ...current,
      key: licenseKey,
      device_id: nextRecord.device_id,
      activation_id: nextRecord.activation_id,
      hardware_id: nextRecord.hardware_id || current.hardware_id || null,
      polar_key_id: nextRecord.polar_key_id || current.polar_key_id || null,
      status: "active",
      last_ok: nextRecord.last_ok,
    };
    const kept = await replaceRecord(store, licenseKey, {
      device_id: current.device_id,
      activation_id: current.activation_id,
      hardware_id: current.hardware_id || "",
    }, attached);
    if (kept) return { ok: true };
  }
  const last = await readRecord(store, licenseKey);
  if (last?.status === "revoked") return { error: "revoked" };
  if (last?.device_id === nextRecord.device_id && last?.activation_id === nextRecord.activation_id) return { ok: true };
  return { error: "device" };
}

async function checkoutLookup(polar, store, env, ip, checkoutId) {
  if (store) {
    const limited = await rateLimit(store, "checkout-status", ip);
    if (limited) return limited;
  }
  if (!checkoutId) return json(400, { error: "missing_checkout" });
  // The id goes into a Polar API path; anything but a plain identifier is refused.
  if (!CHECKOUT_ID.test(checkoutId)) return json(400, { error: "bad_checkout" });
  return checkoutStatus(polar, store, env, checkoutId);
}

/**
 * Download and update routes answer from the local record. This asks Polar whether the key is
 * still granted, at most once per key per GRANT_CACHE_SEC, so a refund whose webhook never
 * arrived still loses access. When Polar cannot answer, the local record decides as before.
 *
 * A refusal here is deliberately not written to the record. Revoking is permanent, and this
 * check also refuses every key when Polar is reached with the wrong token or organisation, so
 * only the webhook and validation paths make a key revoked.
 */
async function grantStillValid(store, polar, env, record, hash) {
  try {
    if (await store.get(`grant-ok:${hash}`)) return true;
    if (await store.get(`grant-deny:${hash}`)) return false;
  } catch {
    // The cache is unavailable: ask Polar directly.
  }
  let still;
  try {
    still = await keyStillGranted(polar, env, record);
  } catch {
    return true;
  }
  if (still.error) return true;
  // Remembering the answer is best effort. A storage failure must never turn a refusal into a grant.
  await store.set(still.ok ? `grant-ok:${hash}` : `grant-deny:${hash}`, "1", still.ok ? GRANT_CACHE_SEC : GRANT_DENY_SEC).catch(() => {});
  return Boolean(still.ok);
}

/**
 * Streams one release file through this API for a client that sends its licence in headers
 * (the Sparkle updater): following a redirect would carry those headers to the storage host.
 * The signed URL was verified before this call. The download has no overall time limit, so a
 * slow connection is never cut off; it ends when nothing has moved for STREAM_IDLE_TIMEOUT_MS.
 */
async function streamRelease(url, pathname, deps, idleMs) {
  const fetchImpl = deps.blobFetch || fetch;
  const controller = new AbortController();
  let timer;
  const arm = () => {
    clearTimeout(timer);
    timer = setTimeout(() => controller.abort(new Error("release download stalled")), idleMs);
    timer.unref?.();
  };
  arm();
  let upstream;
  try {
    upstream = await fetchImpl(url, { signal: controller.signal });
  } catch {
    clearTimeout(timer);
    return json(502, { error: "blob_error" });
  }
  if (!upstream.ok || !upstream.body) {
    clearTimeout(timer);
    await upstream.body?.cancel().catch(() => {});
    return json(502, { error: "blob_error" });
  }
  const reader = upstream.body.getReader();
  const stream = new ReadableStream({
    start(pass) {
      controller.signal.addEventListener("abort", () => pass.error(controller.signal.reason), { once: true });
    },
    // One upstream chunk per pull, so a slow client applies backpressure to the storage host.
    async pull(pass) {
      try {
        const { done, value } = await reader.read();
        if (done) {
          clearTimeout(timer);
          pass.close();
        } else {
          arm();
          pass.enqueue(value);
        }
      } catch (error) {
        clearTimeout(timer);
        pass.error(error);
      }
    },
    async cancel(reason) {
      clearTimeout(timer);
      controller.abort(reason);
      await reader.cancel(reason).catch(() => {});
    },
  });
  return {
    status: 200,
    stream,
    headers: {
      "cache-control": "no-store",
      "content-type": upstream.headers.get("content-type") || "application/octet-stream",
      "content-disposition": `attachment; filename="${path.basename(pathname)}"`,
    },
  };
}

async function checkoutStatus(polar, store, env, checkoutId) {
  if (!checkoutId) return json(400, { error: "missing_checkout" });
  let session;
  try {
    session = await polar.getCheckout(checkoutId);
  } catch (err) {
    return json(err.status || 503, { error: "polar_unconfigured" });
  }
  if (session.status === 404) return json(404, { error: "unknown_checkout" });
  if (session.status >= 400) return json(502, { error: "polar_error" });
  const status = session.json?.status;
  const paid = status === "succeeded";
  if (!paid) return json(200, { status: status || "pending" });
  let key = null;
  if (store) {
    const stored = await store.get(`checkout-key:${checkoutId}`);
    if (stored) key = JSON.parse(stored).key;
  }
  if (store && (await store.get(`checkout-revoke:${checkoutId}`))) {
    return json(200, { status: "revoked", key: null, price: PRICE_USD });
  }
  if (!key && session.json?.customer_id) {
    const listed = await polar.listKeys(session.json.customer_id);
    const items = listed.json?.items || [];
    let resolved = null;
    for (const item of items) {
      if (item.status !== "granted") continue;
      const candidate = await licenseSecret(polar, env, { license_key_id: item.id, license_key: item.key, benefit_id: item.benefit_id });
      if (candidate?.key && candidate.status === "granted") {
        resolved = candidate;
        break;
      }
    }
    if (!resolved?.key || resolved.status !== "granted") {
      return json(200, { status: "pending", key: null, price: PRICE_USD });
    }
    key = resolved.key;
    if (store) {
      const existing = await readRecord(store, key);
      if (existing?.status === "revoked") return json(200, { status: "revoked", key: null, price: PRICE_USD });
      await store.set(`checkout-key:${checkoutId}`, JSON.stringify({ key, polar_key_id: resolved.id }));
      // Created only if it does not exist: the app may have activated the key in the meantime,
      // and that binding must not be replaced by an empty record.
      await createRecord(store, key, { key, device_id: null, activation_id: null, polar_key_id: resolved.id, status: "active" });
    }
  }
  if (store && key) {
    const record = await readRecord(store, key);
    if (record?.status === "revoked") return json(200, { status: "revoked", key: null, price: PRICE_USD });
  }
  return json(200, { status: key ? "succeeded" : "pending", key, price: PRICE_USD });
}

async function applyWebhook(store, polar, env, event) {
  const type = event.type;
  const data = event.data || {};
  if (type === "order.paid" || type === "order.updated") {
    const device = data.metadata?.device_id || (data.checkout_id ? await store.get(`checkout-device:${data.checkout_id}`) : null);
    await store.set(`order:${data.id}`, JSON.stringify({
      checkout_id: data.checkout_id,
      customer_id: data.customer_id,
      device_id: device,
      paid: Boolean(data.paid),
    }));
    if (device && data.checkout_id) await store.set(`checkout-device:${data.checkout_id}`, device, CHECKOUT_DEVICE_TTL_SEC);
    const saved = { checkout_id: data.checkout_id, customer_id: data.customer_id, device_id: device, paid: Boolean(data.paid) };
    const refunding = data.status === "refunded" || Number(data.refunded_amount) > 0;
    if (!refunding) await publishPendingGrant(store, data.id, saved);
  }
  if (type === "benefit_grant.created") {
    const props = data.properties || {};
    const resolved = await licenseSecret(polar, env, { ...props, benefit_id: props.benefit_id || data.benefit_id });
    if (resolved?.key) {
      const orderRaw = data.order_id ? await store.get(`order:${data.order_id}`) : null;
      const order = orderRaw ? JSON.parse(orderRaw) : {};
      const orderRevoked = data.order_id && (await store.get(`order-revoke:${data.order_id}`));
      const checkoutRevoked = order.checkout_id && (await store.get(`checkout-revoke:${order.checkout_id}`));
      const revoked = resolved.status !== "granted" || orderRevoked || checkoutRevoked;
      const saved = await mergeGrantRecord(store, resolved.key, {
        key: resolved.key,
        polar_key_id: resolved.id,
        customer_id: data.customer_id,
        revoked: Boolean(revoked),
      });
      if (data.order_id) {
        await rememberOrderKey(store, data.order_id, resolved.key);
        await store.set(`grant-pending:${data.order_id}`, JSON.stringify({
          key: resolved.key,
          polar_key_id: resolved.id,
          revoked: saved.status === "revoked",
        }));
      }
      const revokedAfter = (data.order_id && await store.get(`order-revoke:${data.order_id}`))
        || (order.checkout_id && await store.get(`checkout-revoke:${order.checkout_id}`));
      if (saved.status !== "revoked" && revokedAfter) {
        await revokeStored(store, polar, resolved.key, "refund");
        if (data.order_id) {
          await store.set(`grant-pending:${data.order_id}`, JSON.stringify({
            key: resolved.key,
            polar_key_id: resolved.id,
            revoked: true,
          }));
        }
      } else if (saved.status !== "revoked") {
        await publishGrant(store, order, resolved.key, resolved.id);
      }
    }
  }
  const refunded = type === "order.refunded"
    || (type === "benefit_grant.revoked" && (data.properties?.benefit_id || data.benefit_id) === expectedBenefit(env))
    || (type === "refund.created" && data.status === "succeeded")
    || (type === "refund.updated" && data.status === "succeeded")
    || (type === "order.updated" && (data.status === "refunded" || Number(data.refunded_amount) > 0));
  if (refunded) {
    const orderId = type === "order.refunded" || type === "order.updated" ? data.id : data.order_id;
    if (orderId) await revokeOrder(store, polar, orderId, data.checkout_id);
    if (type === "benefit_grant.revoked") {
      const resolved = await licenseSecret(polar, env, { ...(data.properties || {}), benefit_id: data.properties?.benefit_id || data.benefit_id });
      if (resolved?.key) await revokeStored(store, polar, resolved.key, "refund");
    }
  }
}

function expectedBenefit(env) {
  return env.POLAR_LICENSE_BENEFIT_ID || BENEFIT_ID;
}

async function keyStillGranted(polar, env, record) {
  if (record.polar_key_id && polar.getLicenseKey) {
    const full = await polar.getLicenseKey(record.polar_key_id);
    if (full.status === 404) return { ok: false };
    if (full.status === 408 || full.status === 429 || full.status >= 500) return { error: full.status };
    if (full.status !== 200) return { error: full.status };
    if (full.json?.benefit_id && full.json.benefit_id !== expectedBenefit(env)) return { ok: false };
    return { ok: full.json?.status === "granted" };
  }
  const again = await polar.validate({ key: record.key, deviceId: record.device_id });
  if (again.status === 404 || again.status === 403) return { ok: false };
  if (again.status >= 400) return { error: again.status };
  return { ok: true };
}

async function benefitAllowed(polar, env, payload) {
  const direct = payload?.license_key?.benefit_id || payload?.benefit_id;
  if (direct) return { ok: direct === expectedBenefit(env) };
  const id = payload?.license_key_id || payload?.license_key?.id;
  if (!id || !polar.getLicenseKey) return { ok: false };
  const full = await polar.getLicenseKey(id);
  if (full.status >= 400) return { ok: false, error: full.status };
  return { ok: full.json?.benefit_id === expectedBenefit(env) };
}

async function licenseSecret(polar, env, props) {
  if (props.benefit_id && props.benefit_id !== expectedBenefit(env)) return null;
  const id = props.license_key_id || null;
  if (id && polar.getLicenseKey) {
    const full = await polar.getLicenseKey(id);
    if (full.status === 408 || full.status === 429 || full.status >= 500) {
      throw new Error(`Polar license key lookup failed: ${full.status}`);
    }
    if (full.status === 200 && full.json?.key && full.json.benefit_id === expectedBenefit(env)) {
      return { key: full.json.key, id, status: full.json.status || "granted" };
    }
    return null;
  }
  if (props.license_key && props.benefit_id === expectedBenefit(env) && !String(props.license_key).includes("*")) {
    return { key: props.license_key, id, status: "granted" };
  }
  return null;
}

async function publishGrant(store, order, key, polarKeyId) {
  if (!order || !key) return;
  if (order.checkout_id) await store.set(`checkout-key:${order.checkout_id}`, JSON.stringify({ key, polar_key_id: polarKeyId }));
  if (order.device_id) {
    await store.set(`claim:${order.device_id}`, JSON.stringify({ key, status: "ready", checkout_id: order.checkout_id || null }));
    await store.set(`claim-device:${keyHash(key)}`, order.device_id);
  }
}

async function publishPendingGrant(store, orderId, order) {
  const raw = orderId ? await store.get(`grant-pending:${orderId}`) : null;
  if (!raw) return;
  const pending = JSON.parse(raw);
  if (pending.revoked) return;
  await publishGrant(store, order, pending.key, pending.polar_key_id);
}

async function rememberOrderKey(store, orderId, key) {
  const raw = await store.get(`order-keys:${orderId}`);
  const list = raw ? JSON.parse(raw) : [];
  if (!list.includes(key)) list.push(key);
  await store.set(`order-keys:${orderId}`, JSON.stringify(list));
}

async function revokeOrder(store, polar, orderId, checkoutId) {
  await store.set(`order-revoke:${orderId}`, "1");
  const orderRaw = await store.get(`order:${orderId}`);
  const order = orderRaw ? JSON.parse(orderRaw) : {};
  const checkout = checkoutId || order.checkout_id;
  if (checkout) await store.set(`checkout-revoke:${checkout}`, "1");
  const raw = await store.get(`order-keys:${orderId}`);
  const keys = raw ? JSON.parse(raw) : [];
  for (const key of keys) await revokeStored(store, polar, key, "refund");
}

/**
 * Marks a licence revoked while keeping whatever was written to the record meanwhile. Revoked
 * is final, so a record that is already revoked needs no write.
 */
async function markRevoked(store, key, reason) {
  for (let attempt = 0; attempt < 3; attempt += 1) {
    const latest = await readRecord(store, key);
    if (!latest) return null;
    if (latest.status === "revoked") return latest;
    latest.status = "revoked";
    latest.revoked_reason = reason;
    const kept = await replaceRecord(store, key, {
      device_id: latest.device_id,
      activation_id: latest.activation_id,
      hardware_id: latest.hardware_id || "",
    }, latest);
    if (kept) return latest;
  }
  return null;
}

async function revokeStored(store, polar, key, reason) {
  const record = (await readRecord(store, key)) || { key, status: "revoked" };
  record.status = "revoked";
  record.revoked_reason = reason;
  await writeRecord(store, key, record);
  const claimedDevice = await store.get(`claim-device:${keyHash(key)}`);
  if (claimedDevice) {
    const rawClaim = await store.get(`claim:${claimedDevice}`);
    if (rawClaim && JSON.parse(rawClaim).key === key) await store.del(`claim:${claimedDevice}`);
  }
  if (record.polar_key_id) {
    try { await polar.revokeKey(record.polar_key_id); } catch { /* Polar revoke is best-effort; local revoke still locks. */ }
  }
}

export { randomUUID };
