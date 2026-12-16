import { handle } from "./app.js";

export async function vercel(req, res) {
  const host = req.headers["x-forwarded-host"] || req.headers.host || "tokenmaxx.pro";
  const proto = req.headers["x-forwarded-proto"] || "https";
  const url = new URL(req.url || "/", `${proto}://${host}`);
  let rawBody;
  if (req.rawBody) rawBody = req.rawBody.toString("utf8");
  else if (typeof req.body === "string") rawBody = req.body;
  else if (Buffer.isBuffer(req.body)) rawBody = req.body.toString("utf8");
  const result = await handle({
    method: req.method,
    url: url.pathname + url.search,
    headers: req.headers,
    query: req.query,
    body: req.body,
    rawBody,
    ip: req.socket?.remoteAddress,
  });
  res.statusCode = result.status;
  for (const [key, value] of Object.entries(result.headers || {})) res.setHeader(key, value);
  if (result.redirect) {
    res.setHeader("location", result.redirect);
    res.end();
    return;
  }
  if (result.raw) {
    res.end(result.raw);
    return;
  }
  if (result.text !== undefined) {
    res.end(result.text);
    return;
  }
  res.setHeader("content-type", "application/json");
  res.end(JSON.stringify(result.json ?? {}));
}
