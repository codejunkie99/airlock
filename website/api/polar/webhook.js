import { vercel } from "../../lib/vercel.js";
export const config = { api: { bodyParser: false } };
export default async function handler(req, res) {
  const chunks = [];
  for await (const chunk of req) chunks.push(chunk);
  req.rawBody = Buffer.concat(chunks);
  return vercel(req, res);
}
