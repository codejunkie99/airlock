export function countryFrom(headers = {}) {
  const country = headerValue(headers, "x-vercel-ip-country") || headerValue(headers, "cf-ipcountry");
  return country || "";
}

function headerValue(headers, name) {
  const value = headers?.[name];
  if (Array.isArray(value)) return value.find((part) => part) || "";
  return typeof value === "string" ? value : "";
}

export default function handler(req, res) {
  res.setHeader("cache-control", "private, no-store");
  res.status(200).json({ country: countryFrom(req.headers) });
}
