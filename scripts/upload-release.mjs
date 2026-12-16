import { createHash } from "node:crypto";
import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";
import { put } from "@vercel/blob";

const token = process.env.BLOB_READ_WRITE_TOKEN;
if (!token) {
  console.error("BLOB_READ_WRITE_TOKEN is not set. Refusing to publish installers.");
  process.exit(1);
}

const version = (process.env.AIRLOCK_VERSION || process.argv[2] || "").replace(/^v/, "");
if (!version) {
  console.error("Set AIRLOCK_VERSION to the release tag, without a leading v.");
  process.exit(1);
}

const dist = path.resolve(process.env.RELEASE_DIST || "dist");
const names = await readdir(dist);
const dmg = names.find((name) => name.endsWith(".dmg"));
if (!dmg) {
  console.error("No .dmg in the release directory.");
  process.exit(1);
}

async function upload(filename) {
  const file = path.join(dist, filename);
  const body = await readFile(file);
  const info = await stat(file);
  const sha256 = createHash("sha256").update(body).digest("hex");
  const pathname = `releases/${version}/${filename}`;
  await put(pathname, body, {
    access: "private",
    token,
    addRandomSuffix: false,
    allowOverwrite: true,
    contentType: "application/octet-stream",
  });
  return { filename, blob_path: pathname, sha256, size: info.size };
}

const mac = await upload(dmg);
mac.signed = true;
mac.notarized = process.env.AIRLOCK_NOTARIZED === "1";
mac.ed_signature = process.env.SPARKLE_ED_SIGNATURE || "";
const windowsName = names.find((name) => name.endsWith(".exe") || name.endsWith(".zip"));
const windows = windowsName ? await upload(windowsName) : null;
if (windows) windows.signed = process.env.WINDOWS_SIGNED === "1";

const manifest = {
  version,
  build: version,
  notes: process.env.RELEASE_NOTES || "",
  mac,
  windows,
};
await put("releases/latest.json", JSON.stringify(manifest), {
  access: "private",
  token,
  addRandomSuffix: false,
  allowOverwrite: true,
  contentType: "application/json",
});
console.log(`uploaded ${version} (${mac.sha256.slice(0, 12)}…)`);
