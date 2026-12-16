import http from "node:http";
import { pathToFileURL } from "node:url";
import { handle } from "./app.js";

const ALLOWED_ORIGINS = new Set(["https://tokenmaxx.pro", "https://www.tokenmaxx.pro"]);
export const MAX_BODY_BYTES = 1_048_576;

export async function readLimitedBody(req, limit = MAX_BODY_BYTES) {
  const chunks = [];
  let bodySize = 0;
  try {
    for await (const chunk of req) {
      bodySize += chunk.length;
      if (bodySize > limit) {
        if (typeof req.destroy === "function") req.destroy();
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

export function start(port = Number(process.env.PORT) || 8080) {
  const server = http.createServer(async (req, res) => {
    const origin = typeof req.headers.origin === "string" ? req.headers.origin : "";
    const extra = corsHeaders(origin);
    const body = await readLimitedBody(req);
    if (body.aborted) return;
    if (body.tooLarge) {
      res.writeHead(413, extra);
      res.end();
      return;
    }
    const rawBody = body.rawBody;
    if (req.method === "OPTIONS") {
      res.writeHead(204, extra);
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
      const headers = { ...(result.headers || {}), ...extra };
      if (result.redirect) headers.location = result.redirect;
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
      res.writeHead(500, { "content-type": "application/json; charset=utf-8", ...extra });
      res.end(JSON.stringify({ error: "server_error" }));
    }
  });
  server.listen(port, "0.0.0.0");
  return server;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) start();
