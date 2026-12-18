import { createHash } from "node:crypto";
import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { get, put } from "@vercel/blob";

const WINDOWS_ZIP = /^tokenmaxx-(\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?)-windows-x64\.zip$/;

// License API reads manifest.windows.blob_path. The only Windows file this
// publisher will put there is tokenmaxx-<version>-windows-x64.zip.
export function windowsZipName(version) {
  const v = String(version ?? "").trim().replace(/^v/, "");
  const name = `tokenmaxx-${v}-windows-x64.zip`;
  if (!WINDOWS_ZIP.test(name)) {
    throw new Error(`Windows zip version must be semver, got ${JSON.stringify(version)}`);
  }
  return name;
}

export function mergeWindowsRelease(previous, windows) {
  if (!previous?.mac?.blob_path) {
    throw new Error("Refusing to publish Windows without the current Mac manifest");
  }
  const next = { ...windows };
  if (!next.version) next.version = previous.version || previous.build || null;
  return { ...previous, windows: next };
}

export function withPreviousWindows(manifest, previous) {
  if (manifest.windows) {
    const windows = { ...manifest.windows };
    if (!windows.version) windows.version = manifest.version;
    return { ...manifest, windows };
  }
  if (!previous?.windows) return manifest;
  const windows = { ...previous.windows };
  if (!windows.version) windows.version = previous.version || previous.build || null;
  return { ...manifest, windows };
}

async function previousManifest(blobToken) {
  const result = await get("releases/latest.json", { access: "private", token: blobToken, useCache: false });
  if (!result || result.statusCode !== 200 || !result.stream) return null;
  return JSON.parse(await new Response(result.stream).text());
}

function distFromEnv() {
  return path.resolve(process.env.RELEASE_DIST || path.join("..", "dist"));
}

async function uploadFile(token, dist, version, filename) {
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

async function main() {
  const token = process.env.BLOB_READ_WRITE_TOKEN;
  if (!token) {
    console.error("BLOB_READ_WRITE_TOKEN is not set. Refusing to publish installers.");
    process.exit(1);
  }

  const windowsOnly = process.argv.includes("--windows-only");
  const version = (process.env.AIRLOCK_VERSION || "").replace(/^v/, "");
  if (!version) {
    console.error("Set AIRLOCK_VERSION to the release tag, without a leading v.");
    process.exit(1);
  }
  if (windowsOnly) {
    const filename = windowsZipName(version);
    const uploaded = await uploadFile(token, distFromEnv(), version, filename);
    uploaded.signed = process.env.WINDOWS_SIGNED === "1";
    uploaded.version = version;
    const previous = await previousManifest(token);
    const manifest = mergeWindowsRelease(previous, uploaded);
    await put("releases/latest.json", JSON.stringify(manifest), {
      access: "private",
      token,
      addRandomSuffix: false,
      allowOverwrite: true,
      contentType: "application/json",
    });
    console.log(`recorded windows ${filename} on ${manifest.version}`);
    return;
  }
  if (!process.env.SPARKLE_ED_SIGNATURE) {
    console.error("SPARKLE_ED_SIGNATURE is empty. Refusing to publish an update Sparkle would reject.");
    process.exit(1);
  }

  const dist = distFromEnv();
  const names = await readdir(dist);

  function pick(kind, candidates) {
    const matched = candidates.filter((name) => name.includes(version));
    if (matched.length === 1) return matched[0];
    if (matched.length > 1) {
      console.error(`More than one ${kind} for ${version}: ${matched.join(", ")}`);
      process.exit(1);
    }
    if (candidates.length > 0) {
      console.error(`No ${kind} named for ${version}. Found: ${candidates.join(", ")}`);
      process.exit(1);
    }
    return null;
  }

  const dmg = pick("disk image", names.filter((name) => name.endsWith(".dmg")));
  if (!dmg) {
    console.error(`No disk image for ${version}.`);
    process.exit(1);
  }
  const windowsName = pick("Windows installer", names.filter((name) => name.endsWith(".exe") || name.endsWith(".zip")));
  const expectedWindows = windowsZipName(version);
  if (windowsName && windowsName !== expectedWindows) {
    console.error(`Windows installer must be named ${expectedWindows}. Found ${windowsName}.`);
    process.exit(1);
  }

  const upload = (filename) => uploadFile(token, dist, version, filename);

  const mac = await upload(dmg);
  mac.signed = true;
  mac.notarized = process.env.AIRLOCK_NOTARIZED === "1";
  mac.ed_signature = process.env.SPARKLE_ED_SIGNATURE;
  const uploadedWindows = windowsName ? await upload(windowsName) : null;
  if (uploadedWindows) uploadedWindows.signed = process.env.WINDOWS_SIGNED === "1";
  const previous = uploadedWindows ? null : await previousManifest(token);
  const manifest = withPreviousWindows({
    version,
    build: version,
    notes: process.env.RELEASE_NOTES || "",
    mac,
    windows: uploadedWindows,
  }, previous);
  await put("releases/latest.json", JSON.stringify(manifest), {
    access: "private",
    token,
    addRandomSuffix: false,
    allowOverwrite: true,
    contentType: "application/json",
  });
  console.log(`uploaded ${version} (${mac.sha256.slice(0, 12)}…)`);
}

const isMain = process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href;
if (isMain) await main();
