import http from "node:http";
import { pathToFileURL } from "node:url";
import { handle } from "./app.js";

const ALLOWED_ORIGINS = new Set(["https://tokenmaxx.pro", "https://www.tokenmaxx.pro"]);
/** Largest body any route accepts. Polar's webhook events are a few kilobytes; license requests are smaller. */
export const WEBHOOK_BODY_BYTES = 65_536;
export const JSON_BODY_BYTES = 16_384;
/** Kept for callers that read a body without naming a route. */
export const MAX_BODY_BYTES = JSON_BODY_BYTES;
/** A request's headers and body must arrive within this window, so a slow client cannot hold memory. */
export const REQUEST_TIMEOUT_MS = 20_000;
export const HEADERS_TIMEOUT_MS = 15_000;
const SECURITY_HEADERS = {
  "strict-transport-security": "max-age=63072000",
  "x-content-type-options": "nosniff",
};

/**
 * Bytes to buffer for one request, or 0 when the body is never used. Only POSTs to API routes
 * carry a body; everything else (GET, OPTIONS, unknown paths) is answered without reading one,
 * so an unauthenticated caller cannot make the process buffer data it will not use.
 */
export function bodyLimitFor(method, url) {
  if (String(method || "").toUpperCase() !== "POST") return 0;
  let pathname;
  try {
    pathname = new URL(url || "/", "https://tokenmaxx.pro").pathname;
  } catch {
    return 0;
  }
  const normalized = pathname.replace(/\/$/, "") || "/";
  if (normalized === "/api/polar/webhook") return WEBHOOK_BODY_BYTES;
  return normalized.startsWith("/api/") ? JSON_BODY_BYTES : 0;
}

export async function readLimitedBody(req, limit = MAX_BODY_BYTES, { destroy = true } = {}) {
  const chunks = [];
  let bodySize = 0;
  try {
    // Leaving the loop early must not destroy the request: the caller still answers it with a 413.
    const source = typeof req.iterator === "function" ? req.iterator({ destroyOnReturn: false }) : req;
    for await (const chunk of source) {
      bodySize += chunk.length;
      if (bodySize > limit) {
        if (destroy && typeof req.destroy === "function") req.destroy();
        return { tooLarge: true };
      }
      chunks.push(chunk);
    }
  } catch {
    return { aborted: true };
  }
  return { rawBody: Buffer.concat(chunks).toString("utf8") };
}

export function corsHeaders(origin) {
  if (!origin || !ALLOWED_ORIGINS.has(origin)) return {};
  return {
    "access-control-allow-origin": origin,
    vary: "Origin",
    "access-control-allow-methods": "GET, POST, OPTIONS",
    "access-control-allow-headers": "Content-Type, X-License-Key, X-Airlock-Device-Id, Authorization",
    "access-control-max-age": "600",
  };
}

/** Limits on what an oversized request may still send before it is cut off without an answer. */
const BODY_DRAIN_MS = 5_000;
const BODY_DRAIN_BYTES = 1_048_576;

function discardRest(req) {
  return new Promise((resolve) => {
    let discarded = 0;
    const finish = () => {
      clearTimeout(timer);
      req.off("data", onData);
      req.off("end", finish);
      req.off("close", finish);
      req.off("error", finish);
      resolve();
    };
    const onData = (chunk) => {
      discarded += chunk.length;
      if (discarded > BODY_DRAIN_BYTES) {
        req.destroy();
        finish();
      }
    };
    const timer = setTimeout(() => {
      req.destroy();
      finish();
    }, BODY_DRAIN_MS);
    timer.unref?.();
    req.on("data", onData);
    req.on("end", finish);
    req.on("close", finish);
    req.on("error", finish);
    req.resume();
  });
}

export const WRITE_IDLE_TIMEOUT_MS = 60_000;

/**
 * Waits until the client has read enough for the response to continue. It also ends when the
 * response closes, or when the client keeps the connection open but stops reading.
 */
function waitForDrain(res, idleMs) {
  return new Promise((resolve) => {
    const finish = (outcome) => {
      clearTimeout(timer);
      res.off("drain", onDrain);
      res.off("close", onClose);
      resolve(outcome);
    };
    const onDrain = () => finish("drained");
    const onClose = () => finish("closed");
    const timer = setTimeout(() => finish("stalled"), idleMs);
    timer.unref?.();
    res.once("drain", onDrain);
    res.once("close", onClose);
  });
}

export async function pipeStream(stream, res, idleMs = WRITE_IDLE_TIMEOUT_MS) {
  res.on("error", () => {});
  const reader = stream.getReader();
  // A client that goes away ends the transfer at once, wherever the loop below is waiting.
  const onClose = () => reader.cancel().catch(() => {});
  res.once("close", onClose);
  try {
    if (res.destroyed) return;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      if (res.destroyed || res.writableEnded) break;
      if (!res.write(Buffer.from(value))) {
        const outcome = await waitForDrain(res, idleMs);
        // A client that stops reading without closing must not hold the download open.
        if (outcome === "stalled") res.destroy();
        if (res.destroyed || res.writableEnded) break;
      }
    }
    if (!res.destroyed) res.end();
  } catch {
    res.destroy();
  } finally {
    res.off("close", onClose);
    reader.cancel().catch(() => {});
  }
}

export function start(port = Number(process.env.PORT) || 8080) {
  const server = http.createServer(async (req, res) => {
    const origin = typeof req.headers.origin === "string" ? req.headers.origin : "";
    const extra = corsHeaders(origin);
    const base = { ...SECURITY_HEADERS, ...extra };
    const limit = bodyLimitFor(req.method, req.url);
    if (!limit) req.resume();
    const body = limit ? await readLimitedBody(req, limit, { destroy: false }) : {};
    if (body.aborted) return;
    if (body.tooLarge) {
      // Discard what is still in flight, then answer. Ending the response while the client is
      // still sending would reset the connection and the client would never read the 413.
      await discardRest(req);
      // The request stream reports destroyed once it has ended normally; only a closed socket means nobody is listening.
      if (res.destroyed || req.socket?.destroyed) return;
      res.writeHead(413, { ...base, "content-type": "application/json; charset=utf-8", connection: "close" });
      res.end(JSON.stringify({ error: "body_too_large" }));
      return;
    }
    const rawBody = body.rawBody || "";
    if (req.method === "OPTIONS") {
      res.writeHead(204, base);
      res.end();
      return;
    }
    try {
      const result = await handle({
        method: req.method,
        url: req.url,
        headers: req.headers,
        rawBody,
        body: rawBody,
        ip: req.socket?.remoteAddress,
      });
      const headers = { ...SECURITY_HEADERS, ...(result.headers || {}), ...extra };
      if (result.redirect) headers.location = result.redirect;
      if (result.stream) {
        res.writeHead(result.status || 200, headers);
        await pipeStream(result.stream, res);
        return;
      }
      if (result.raw) {
        if (!headers["content-type"]) headers["content-type"] = "application/octet-stream";
        res.writeHead(result.status || 200, headers);
        res.end(result.raw);
        return;
      }
      if (result.text !== undefined) {
        res.writeHead(result.status || 200, headers);
        res.end(result.text);
        return;
      }
      if (!headers["content-type"]) headers["content-type"] = "application/json; charset=utf-8";
      res.writeHead(result.status || 200, headers);
      res.end(JSON.stringify(result.json ?? {}));
    } catch {
      if (!res.headersSent) {
        res.writeHead(500, { ...base, "content-type": "application/json; charset=utf-8" });
        res.end(JSON.stringify({ error: "server_error" }));
      } else {
        res.destroy();
      }
    }
  });
  server.requestTimeout = REQUEST_TIMEOUT_MS;
  server.headersTimeout = HEADERS_TIMEOUT_MS;
  server.keepAliveTimeout = 5_000;
  // Node looks for timed-out connections on an interval; the default of 30 s would delay both limits.
  server.connectionsCheckingInterval = 5_000;
  server.listen(port, "0.0.0.0");
  return server;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) start();
