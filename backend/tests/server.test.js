import assert from "node:assert/strict";
import test from "node:test";
import { EventEmitter } from "node:events";
import { HEADERS_TIMEOUT_MS, REQUEST_TIMEOUT_MS, pipeStream, start } from "../src/server.js";

process.env.REDIS_URL = "";
delete process.env.POLAR_WEBHOOK_SECRET;

async function withServer(fn) {
  const server = start(0);
  await new Promise((resolve) => server.once("listening", resolve));
  const base = `http://127.0.0.1:${server.address().port}`;
  try {
    return await fn(base, server);
  } finally {
    server.closeAllConnections?.();
    await new Promise((resolve) => server.close(resolve));
  }
}

test("the HTTP server bounds how long a client may take and marks responses", async () => {
  await withServer(async (base, server) => {
    assert.equal(server.requestTimeout, REQUEST_TIMEOUT_MS);
    assert.equal(server.headersTimeout, HEADERS_TIMEOUT_MS);
    assert.ok(HEADERS_TIMEOUT_MS < REQUEST_TIMEOUT_MS);
    assert.ok(server.connectionsCheckingInterval <= 5_000);
    const res = await fetch(`${base}/api/ready`);
    assert.equal(res.status, 503);
    assert.deepEqual(await res.json(), { ok: false });
    assert.equal(res.headers.get("x-content-type-options"), "nosniff");
    assert.match(res.headers.get("strict-transport-security"), /^max-age=\d+/);
    assert.equal(res.headers.get("access-control-allow-origin"), null);
  });
});

test("a body is read only for POSTs to API routes, within the limit of that route", async () => {
  await withServer(async (base) => {
    const big = "x".repeat(200_000);
    const getWithBody = await fetch(`${base}/api/release`, { method: "POST", body: "{}" });
    assert.equal(getWithBody.status, 404);
    assert.equal((await getWithBody.json()).error, "not_found");
    const unknown = await fetch(`${base}/api/unknown`, { method: "POST", body: big });
    assert.equal(unknown.status, 413);
    assert.equal((await unknown.json()).error, "body_too_large");
    const outside = await fetch(`${base}/not-an-api-route`, { method: "POST", body: big });
    assert.equal(outside.status, 404);
    const small = await fetch(`${base}/api/license/activate`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ key: "K".repeat(16_000), device_id: "dev" }),
    });
    assert.equal(small.status, 503);
    assert.equal((await small.json()).error, "store_unconfigured");
    const oversized = await fetch(`${base}/api/license/activate`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ key: "K".repeat(20_000), device_id: "dev" }),
    });
    assert.equal(oversized.status, 413);
  });
});

test("the webhook route takes events up to 64 KiB and refuses more", async () => {
  process.env.POLAR_WEBHOOK_SECRET = "whsec_" + Buffer.from("test-webhook-secret-32b-pad!!").toString("base64");
  try {
    await withServer(async (base) => {
      const headers = { "content-type": "application/json", "webhook-id": "w1", "webhook-timestamp": String(Math.floor(Date.now() / 1000)) };
      const event = JSON.stringify({ type: "order.paid", data: { note: "x".repeat(60_000) } });
      const fits = await fetch(`${base}/api/polar/webhook`, { method: "POST", headers, body: event });
      assert.equal(fits.status, 403);
      assert.deepEqual(await fits.json(), { received: false });
      const tooBig = await fetch(`${base}/api/polar/webhook`, { method: "POST", headers, body: event + "x".repeat(10_000) });
      assert.equal(tooBig.status, 413);
    });
  } finally {
    delete process.env.POLAR_WEBHOOK_SECRET;
  }
});

test("a CORS response is given only to the site's own origins", async () => {
  await withServer(async (base) => {
    const foreign = await fetch(`${base}/api/release`, { headers: { origin: "https://evil.example" } });
    assert.equal(foreign.headers.get("access-control-allow-origin"), null);
    const own = await fetch(`${base}/api/release`, { headers: { origin: "https://tokenmaxx.pro" } });
    assert.equal(own.headers.get("access-control-allow-origin"), "https://tokenmaxx.pro");
    const preflight = await fetch(`${base}/api/license/activate`, {
      method: "OPTIONS",
      headers: { origin: "https://www.tokenmaxx.pro", "access-control-request-method": "POST" },
    });
    assert.equal(preflight.status, 204);
    assert.equal(preflight.headers.get("access-control-allow-origin"), "https://www.tokenmaxx.pro");
  });
});

function fakeResponse(writesBeforeDrain = 0) {
  const res = new EventEmitter();
  res.destroyed = false;
  res.writableEnded = false;
  let pending = writesBeforeDrain;
  res.write = () => {
    if (pending === Infinity) return false;
    pending -= 1;
    if (pending < 0) {
      setImmediate(() => res.emit("drain"));
      return false;
    }
    return true;
  };
  res.end = () => {
    res.writableEnded = true;
  };
  res.destroy = () => {
    res.destroyed = true;
    res.emit("close");
  };
  return res;
}

test("a streamed response drops its waiters as it goes and finishes", async () => {
  const res = fakeResponse(2);
  const chunks = [];
  const stream = new ReadableStream({
    start(controller) {
      for (let i = 0; i < 6; i += 1) controller.enqueue(new Uint8Array([i]));
      controller.close();
    },
  });
  await pipeStream(stream, res);
  assert.equal(res.writableEnded, true);
  assert.equal(res.destroyed, false);
  assert.equal(res.listenerCount("drain"), 0);
  assert.equal(res.listenerCount("close"), 0);
  assert.deepEqual(chunks, []);
});

test("a client that stops reading without closing does not hold the download", async () => {
  const res = fakeResponse(Infinity);
  let cancelled = false;
  const stream = new ReadableStream({
    start(controller) {
      controller.enqueue(new Uint8Array([1]));
    },
    cancel() {
      cancelled = true;
    },
  });
  const keepAlive = setTimeout(() => {}, 5_000);
  try {
    await pipeStream(stream, res, 20);
  } finally {
    clearTimeout(keepAlive);
  }
  assert.equal(res.destroyed, true);
  assert.equal(cancelled, true);
  assert.equal(res.listenerCount("drain"), 0);
  assert.equal(res.listenerCount("close"), 0);
});

test("a client that disconnects while a chunk is on its way ends the download at once", async () => {
  const res = fakeResponse();
  res.write = () => {
    // The connection drops just after the first chunk is written, while the next one has not arrived.
    setImmediate(() => {
      res.destroyed = true;
      res.emit("close");
    });
    return true;
  };
  let cancelled = false;
  const stream = new ReadableStream({
    start(controller) {
      controller.enqueue(new Uint8Array([1]));
    },
    cancel() {
      cancelled = true;
    },
  });
  // The idle limit is the 60 second default: returning here quickly can only mean the close was noticed.
  const keepAlive = setTimeout(() => {}, 5_000);
  const started = Date.now();
  try {
    await pipeStream(stream, res);
  } finally {
    clearTimeout(keepAlive);
  }
  assert.ok(Date.now() - started < 2_000);
  assert.equal(cancelled, true);
  assert.equal(res.listenerCount("close"), 0);
});
