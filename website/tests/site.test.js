import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { withPreviousWindows } from "../scripts/upload-release.mjs";

test("public installer files are gone and the site calls the API host", async () => {
  const vercel = JSON.parse(await readFile(new URL("../vercel.json", import.meta.url), "utf8"));
  const blob = JSON.stringify(vercel);
  assert.equal(blob.includes("tokenmaxx-1.0.0-arm64.dmg"), false);
  assert.equal(blob.includes("tokenmaxx-Windows-x64.zip"), false);
  assert.match(blob, /https:\/\/api\.tokenmaxx\.pro\/api\/:path\*/);
  const { access } = await import("node:fs/promises");
  await assert.rejects(access(new URL("../tokenmaxx-1.0.0-arm64.dmg", import.meta.url)));
  await assert.rejects(access(new URL("../tokenmaxx-Windows-x64.zip", import.meta.url)));
  const success = await readFile(new URL("../success.html", import.meta.url), "utf8");
  const index = await readFile(new URL("../index.html", import.meta.url), "utf8");
  for (const html of [success, index]) {
    assert.equal(html.includes("tokenmaxx-1.0.0-arm64.dmg"), false);
    assert.equal(html.includes("tokenmaxx-Windows-x64.zip"), false);
    assert.equal(html.includes('href="tokenmaxx-'), false);
  }
  assert.match(success, /https:\/\/api\.tokenmaxx\.pro/);
});

test("section links scroll again when the hash is already set", async () => {
  const app = await readFile(new URL("../app.js", import.meta.url), "utf8");
  assert.match(app, /scrollRestoration/);
  assert.match(app, /addEventListener\('popstate',followHash\)/);
  assert.match(app, /location\.hash!==next\)history\.pushState/);
  assert.match(app, /event\.metaKey\|\|event\.ctrlKey\|\|event\.shiftKey\|\|event\.altKey/);
  assert.match(app, /try\{return decodeURIComponent\(raw\)\}/);
  assert.match(app, /catch\{return null\}/);
  assert.match(app, /scrollIntoView\(\{block:'start'/);
});

test("a Mac-only publish keeps the Windows installer already in the manifest", () => {
  const previous = { version: "1.0.0", windows: { blob_path: "releases/1.0.0/tokenmaxx.exe", sha256: "abc", size: 9 } };
  const next = withPreviousWindows({ version: "1.0.1", mac: { blob_path: "releases/1.0.1/app.dmg" }, windows: null }, previous);
  assert.equal(next.windows.blob_path, "releases/1.0.0/tokenmaxx.exe");
  assert.equal(next.windows.version, "1.0.0");
  assert.equal(next.version, "1.0.1");
  const replaced = withPreviousWindows({ version: "1.0.1", windows: { blob_path: "releases/1.0.1/new.exe" } }, previous);
  assert.equal(replaced.windows.blob_path, "releases/1.0.1/new.exe");
});
