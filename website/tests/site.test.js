import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { access, readFile } from "node:fs/promises";
import { promisify } from "node:util";
import vm from "node:vm";
import test from "node:test";
import { countryFrom } from "../api/geo.js";
import { mergeWindowsRelease, windowsZipName, withPreviousWindows } from "../scripts/upload-release.mjs";

const exec = promisify(execFile);

test("public installer files are gone and the site calls the API host", async () => {
  const vercel = JSON.parse(await readFile(new URL("../vercel.json", import.meta.url), "utf8"));
  const blob = JSON.stringify(vercel);
  assert.equal(blob.includes("tokenmaxx-1.0.0-arm64.dmg"), false);
  assert.equal(blob.includes("tokenmaxx-Windows-x64.zip"), false);
  assert.match(blob, /https:\/\/api\.tokenmaxx\.pro\/api\/:path\*/);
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

test("Indian visitors see ₹400 and other plan prices stay in dollars", async () => {
  const index = await readFile(new URL("../index.html", import.meta.url), "utf8");
  const currency = await readFile(new URL("../currency.js", import.meta.url), "utf8");
  const css = await readFile(new URL("../style.css", import.meta.url), "utf8");
  assert.match(css, /html\[data-currency="INR"\] \.price-usd\{display:none\}/);
  assert.match(currency, /Asia\/Kolkata/);
  assert.match(currency, /Asia\/Calcutta/);
  assert.match(currency, /\/api\/geo/);
  assert.equal(index.includes('src="currency.js"'), true);
  assert.equal(index.includes("<header>"), true);
  assert.ok(index.indexOf('src="currency.js"') < index.indexOf("<header>"));
  for (const price of ["$100/mo", "$200/mo", "$99.99/mo", "$199.99/mo"]) {
    assert.equal(index.includes(price), true, price);
  }
  assert.equal(index.includes('price-inr">$'), false);
  const shown = index.match(/class="price-inr">([^<]*)/g);
  assert.ok(shown.filter((part) => part.includes("₹400")).length >= 5);
  assert.equal(shown.some((part) => part.includes("$")), false);
  const kolkata = await runCurrency({ timeZone: "Asia/Kolkata", country: "US" });
  assert.equal(kolkata.currency, "INR");
  await flush();
  assert.equal(kolkata.currencyNow(), "USD");
  assert.equal(kolkata.ld.offers.priceCurrency, "USD");
  const indiaIp = await runCurrency({ timeZone: "America/New_York", country: "IN" });
  assert.equal(indiaIp.currency, "USD");
  await flush();
  assert.equal(indiaIp.currencyNow(), "INR");
  assert.equal(indiaIp.meta.content.includes("₹400"), true);
  assert.equal(indiaIp.ld.offers.price, "400");
  // A ?currency= link can't pick the price: an Indian visitor still lands on rupees.
  const dodge = await runCurrency({ search: "?currency=USD", timeZone: "Asia/Calcutta", country: "IN" });
  assert.equal(dodge.currency, "INR");
  await flush();
  assert.equal(dodge.currencyNow(), "INR");
  assert.equal(dodge.fetches, 1);
  const forced = await runCurrency({ search: "?currency=inr", timeZone: "Europe/London", country: "US" });
  await flush();
  assert.equal(forced.currencyNow(), "USD");
  const offline = await runCurrency({ timeZone: "Asia/Kolkata", reject: true });
  await flush();
  assert.equal(offline.currencyNow(), "INR");
});

test("/api/geo stays on Vercel and reports the visitor country", async () => {
  const vercel = JSON.parse(await readFile(new URL("../vercel.json", import.meta.url), "utf8"));
  const redirect = vercel.redirects.find((rule) => String(rule.destination).includes("api.tokenmaxx.pro"));
  assert.match(redirect.source, /\(\?!geo\$\)/);
  assert.equal(redirect.destination, "https://api.tokenmaxx.pro/api/:path*");
  assert.equal(countryFrom({ "x-vercel-ip-country": "IN" }), "IN");
  assert.equal(countryFrom({ "cf-ipcountry": "US" }), "US");
  assert.equal(countryFrom({ "x-vercel-ip-country": ["", "DE"] }), "DE");
  assert.equal(countryFrom({}), "");
});

test("every page is sent with a strict policy and cannot be framed", async () => {
  const vercel = JSON.parse(await readFile(new URL("../vercel.json", import.meta.url), "utf8"));
  const headers = Object.fromEntries(vercel.headers[0].headers.map(({ key, value }) => [key, value]));
  assert.match(headers["Content-Security-Policy"], /frame-ancestors 'none'/);
  assert.match(headers["Content-Security-Policy"], /connect-src 'self' https:\/\/api\.tokenmaxx\.pro/);
  assert.doesNotMatch(headers["Content-Security-Policy"], /https?:\/\/(?!api\.tokenmaxx\.pro)/);
  assert.equal(headers["Referrer-Policy"], "no-referrer");
  assert.equal(headers["X-Content-Type-Options"], "nosniff");
});

test("release upload script is not published with the marketing site", async () => {
  const ignore = await readFile(new URL("../.vercelignore", import.meta.url), "utf8");
  assert.match(ignore, /^scripts$/m);
  await access(new URL("../scripts/upload-release.mjs", import.meta.url));
});

function flush() {
  return new Promise((resolve) => setImmediate(resolve));
}

async function runCurrency({ search = "", timeZone = "UTC", country = "", reject = false } = {}) {
  const meta = {
    tagName: "META",
    attrs: { "data-price-usd": "tokenmaxx is $3.99", "data-price-inr": "tokenmaxx is ₹400", content: "tokenmaxx is $3.99" },
    getAttribute(name) { return this.attrs[name]; },
    setAttribute(name, value) { this.attrs[name] = value; },
  };
  const ld = {
    attrs: { "data-price-usd": "3.99", "data-price-inr": "400" },
    getAttribute(name) { return this.attrs[name]; },
    textContent: JSON.stringify({ offers: { price: "3.99", priceCurrency: "USD" } }),
  };
  const doc = {
    documentElement: { dataset: {} },
    querySelectorAll: () => [meta],
    querySelector: (selector) => selector.includes("ld+json") ? ld : null,
  };
  let fetches = 0;
  const fetchImpl = () => {
    fetches += 1;
    if (reject) return Promise.reject(new Error("offline"));
    return Promise.resolve({ ok: true, json: async () => ({ country }) });
  };
  const code = await readFile(new URL("../currency.js", import.meta.url), "utf8");
  vm.runInNewContext(code, {
    location: { search },
    document: doc,
    fetch: fetchImpl,
    URLSearchParams,
    Intl: { DateTimeFormat: () => ({ resolvedOptions: () => ({ timeZone }) }) },
  });
  return {
    get currency() { return doc.documentElement.dataset.currency; },
    currencyNow: () => doc.documentElement.dataset.currency,
    get fetches() { return fetches; },
    meta: meta.attrs,
    get ld() { return JSON.parse(ld.textContent); },
  };
}

test("legal pages name tokenmaxx and clean urls rewrite", async () => {
  const vercel = JSON.parse(await readFile(new URL("../vercel.json", import.meta.url), "utf8"));
  const pages = {
    "/terms": "/terms.html",
    "/privacy": "/privacy.html",
    "/refund": "/refund.html",
    "/refunds": "/refund.html",
  };
  for (const [source, destination] of Object.entries(pages)) {
    const rule = vercel.rewrites.find((item) => item.source === source);
    assert.ok(rule, source);
    assert.equal(rule.destination, destination);
  }
  const required = [
    "index.html",
    "research.html",
    "success.html",
    "download.html",
    "terms.html",
    "privacy.html",
    "refund.html",
  ];
  for (const name of required) {
    const html = await readFile(new URL(`../${name}`, import.meta.url), "utf8");
    assert.equal(html.includes("Arnav Das"), false, name);
    assert.equal(html.includes("Operated by"), false, name);
    assert.match(html, /class="foot-mail" href="mailto:adas\.bits@gmail\.com"/, name);
    assert.match(html, /mailto:adas\.bits@gmail\.com/, name);
    assert.match(html, /href="\/terms"/, name);
    assert.match(html, /href="\/privacy"/, name);
    assert.match(html, /href="\/refund"/, name);
    assert.match(html, />Contact</, name);
  }
  for (const name of ["terms.html", "privacy.html", "refund.html"]) {
    const html = await readFile(new URL(`../${name}`, import.meta.url), "utf8");
    assert.equal(html.includes("Arnav Das"), false, name);
    assert.equal(html.includes("individual operator"), false, name);
    assert.match(html, /tokenmaxx/, name);
    assert.match(html, /https:\/\/tokenmaxx\.pro/, name);
    assert.match(html, /adas\.bits@gmail\.com/, name);
    assert.match(html, /Merchant of Record/, name);
    assert.match(html, /All sales are final once the license key is issued, except where required by applicable law; for duplicate charges, billing errors, or technical issues, email/, name);
    assert.match(html, /href="style\.css"/, name);
    assert.match(html, /src="mark\.svg"/, name);
    assert.equal(html.includes("href=\"terms.html\""), false, name);
    assert.equal(html.includes("href=\"privacy.html\""), false, name);
    assert.equal(html.includes("href=\"refund.html\""), false, name);
  }
});

test("a buyer who closed the tab can find the license-key download page", async () => {
  const index = await readFile(new URL("../index.html", import.meta.url), "utf8");
  const download = await readFile(new URL("../download.html", import.meta.url), "utf8");
  const success = await readFile(new URL("../success.html", import.meta.url), "utf8");
  for (const html of [index, download, success]) {
    assert.equal(html.includes("All sales final"), false);
    assert.equal(html.includes("tokenmaxx-1.0.0-arm64.dmg"), false);
    assert.equal(html.includes("blob.vercel-storage.com"), false);
  }
  assert.equal(index.includes("$3.99"), true);
  assert.equal(index.includes("₹400"), true);
  assert.equal(index.includes("All sales final, no refunds"), false);
  assert.match(index, /href="\.\/download"/);
  assert.match(index, /Already bought\?/);
  const actionsAt = index.indexOf('<div class="actions">');
  const salesAt = index.indexOf('<div class="sales"');
  assert.ok(actionsAt >= 0 && salesAt > actionsAt);
  const between = index.slice(actionsAt, salesAt);
  const buyAt = between.indexOf("Lifetime license");
  const heroLinkAt = between.indexOf('href="./download"');
  assert.ok(buyAt >= 0 && heroLinkAt > buyAt);
  assert.match(between, /<p class="return"><a href="\.\/download">Already bought\? Download with your key<\/a><\/p>/);
  const nav = index.match(/<nav>[\s\S]*?<\/nav>/)[0];
  assert.equal(nav.includes('href="./download"'), false);
  assert.equal(nav.includes("Already bought?"), false);
  assert.match(nav, /<a href="#tray">Menu bar<\/a><a href="#savings">Savings<\/a><a href="#setup">Setup<\/a><a href="#faq">FAQ<\/a><a class="get buy"/);
  assert.match(index, /<details><summary>Already bought\?<\/summary>[\s\S]*?href="\.\/download">download page<\/a>/);
  assert.match(index, /<footer>[\s\S]*?<a href="\.\/download">Already bought\?<\/a>/);
  assert.match(index, /<footer>[\s\S]*?Buy<span class="buy-sep" aria-hidden="true">·<\/span>/);
  assert.equal(index.includes("Buy · "), false);
  assert.match(index, /class="fine"[\s\S]*?<a href="\.\/download">Already bought\?<\/a>/);
  assert.equal(index.match(/href="\.\/download"/g).length, 4);
  const css = await readFile(new URL("../style.css", import.meta.url), "utf8");
  assert.match(css, /footer \.foot-row\{[^}]*flex-wrap:wrap/);
  assert.doesNotMatch(css, /footer \.foot-links\{flex-wrap:nowrap\}/);
  assert.match(css, /\.intro \.return\{[^}]*font-size:15px/);
  assert.match(css, /\.intro \.return a\{[^}]*text-decoration:underline/);
  assert.match(download, /method="post"/);
  assert.match(download, /X-License-Key/);
  assert.match(download, /\/api\/download\//);
  assert.match(download, /api\.tokenmaxx\.pro\/api\/portal/);
  assert.match(success, /href="\.\/download"/);
  assert.match(success, /tokenmaxx\.pro\/download/);
  assert.match(success, /Buying on your phone or closed this tab/);
  assert.match(success, /id="missing-checkout"/);
  const vercel = JSON.parse(await readFile(new URL("../vercel.json", import.meta.url), "utf8"));
  const rewrite = vercel.rewrites.find((rule) => rule.source === "/download");
  assert.equal(rewrite.destination, "/download.html");
});

test("buy links open Polar hosted checkout in light theme", async () => {
  const index = await readFile(new URL("../index.html", import.meta.url), "utf8");
  const checkout = "https://buy.polar.sh/polar_cl_mp0d8xmEStHqyY2kuHPxne66hO40xNQJDKguG1DlGPQ?theme=light";
  const links = [...index.matchAll(/<a\b[^>]*href="(https:\/\/buy\.polar\.sh\/[^"]+)"[^>]*>/g)];
  assert.equal(links.length, 5);
  for (const [tag, href] of links) {
    assert.equal(href, checkout);
    assert.equal(tag.includes("data-polar-checkout"), false);
    assert.equal(tag.includes("data-polar-checkout-theme"), false);
  }
  assert.equal(index.includes("data-polar-checkout"), false);
  assert.equal(index.includes("embed.global.js"), false);
  assert.equal(index.includes("@polar-sh/checkout"), false);
  assert.equal(index.includes("$3.99"), true);
  assert.equal(index.includes("₹400"), true);
  assert.equal(index.includes("All sales final"), false);
  assert.equal(index.includes("All sales final, no refunds"), false);
  const success = await readFile(new URL("../success.html", import.meta.url), "utf8");
  assert.match(success, /\/api\/checkout\?checkout_id=/);
  assert.equal(success.includes("embed.global.js"), false);
  assert.equal(success.includes("data-polar-checkout"), false);
});

test("mac-only release keeps the Mac button and hides Windows on both download pages", async () => {
  const code = await readFile(new URL("../platforms.js", import.meta.url), "utf8");
  const root = {};
  vm.runInNewContext(code, { globalThis: root });
  const { applyButtons } = root.tokenmaxxPlatforms;
  function buttons() {
    const mac = { hidden: false, className: "primary", before() {} };
    const windows = { hidden: false, className: "dl-alt" };
    const macGuide = { hidden: false };
    const windowsGuide = { hidden: true };
    return { mac, windows, macGuide, windowsGuide };
  }
  const onlyMac = buttons();
  const prefer = applyButtons(onlyMac, { mac: true, windows: false }, true);
  assert.equal(prefer, "mac");
  assert.equal(onlyMac.mac.hidden, false);
  assert.equal(onlyMac.windows.hidden, true);
  assert.equal(onlyMac.mac.className, "primary");
  assert.equal(onlyMac.macGuide.hidden, false);
  assert.equal(onlyMac.windowsGuide.hidden, true);
  const both = buttons();
  const windowsFirst = applyButtons(both, { mac: true, windows: true }, true);
  assert.equal(windowsFirst, "windows");
  assert.equal(both.mac.hidden, false);
  assert.equal(both.windows.hidden, false);
  assert.equal(both.windows.className, "primary");
  const download = await readFile(new URL("../download.html", import.meta.url), "utf8");
  const success = await readFile(new URL("../success.html", import.meta.url), "utf8");
  for (const html of [download, success]) {
    assert.match(html, /src="platforms\.js"/);
    assert.match(html, /applyButtons/);
    assert.match(html, /That installer isn.t available yet/);
    assert.match(html, /id="dl-mac"/);
    assert.match(html, /id="dl-win"[^>]*hidden/);
    assert.equal(html.includes("X-Airlock-Device-Id"), false);
    assert.equal(html.includes("All sales final"), false);
  }
  assert.match(download, /id="downloads"/);
  assert.equal(download.includes('id="downloads" hidden'), false);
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

test("windows x64 zip uses the name the release publisher accepts", async () => {
  assert.equal(windowsZipName("v1.0.10"), "tokenmaxx-1.0.10-windows-x64.zip");
  assert.equal(windowsZipName("1.0.10"), "tokenmaxx-1.0.10-windows-x64.zip");
  assert.throws(() => windowsZipName("main"), /semver/);
  const script = new URL("../../scripts/package-windows.py", import.meta.url);
  const named = await exec("python3", [script.pathname, "--print-name", "--version", "v1.0.10"]);
  assert.equal(named.stdout.trim(), "tokenmaxx-1.0.10-windows-x64.zip");
  const tagRef = await exec("python3", [script.pathname, "--print-name", "--version", "refs/tags/v1.0.10"]);
  assert.equal(tagRef.stdout.trim(), "tokenmaxx-1.0.10-windows-x64.zip");
  const cargo = await exec("python3", [script.pathname, "--print-name"]);
  const branchRef = await exec("python3", [script.pathname, "--print-name", "--version", "refs/heads/release/windows"]);
  assert.equal(branchRef.stdout.trim(), cargo.stdout.trim());
  await exec("python3", [script.pathname, "--self-test"]);
  const success = await readFile(new URL("../success.html", import.meta.url), "utf8");
  const download = await readFile(new URL("../download.html", import.meta.url), "utf8");
  assert.match(success, /QUICKSTART\.txt/);
  assert.match(success, /Windows 10 or Windows 11/);
  assert.match(success, /\.\\airlock\.exe policy set --license-key/);
  assert.match(success, /\.\\airlock\.exe install --with-rules/);
  assert.match(success, /\.\\airlock\.exe doctor/);
  assert.equal(download.includes("airlock.exe"), false);
  assert.match(success, /Download for Windows \(\.zip\)/);
  assert.match(download, /Download for Windows \(\.zip\)/);
  assert.equal(success.includes("All sales final"), false);
  assert.equal(download.includes("tokenmaxx-Windows-x64.zip"), false);
  const merged = mergeWindowsRelease(
    { version: "1.0.9", mac: { blob_path: "releases/1.0.9/app.dmg" } },
    { blob_path: "releases/1.0.10/tokenmaxx-1.0.10-windows-x64.zip", filename: "tokenmaxx-1.0.10-windows-x64.zip", version: "1.0.10" },
  );
  assert.equal(merged.version, "1.0.9");
  assert.equal(merged.mac.blob_path, "releases/1.0.9/app.dmg");
  assert.equal(merged.windows.filename, "tokenmaxx-1.0.10-windows-x64.zip");
  assert.throws(() => mergeWindowsRelease({ version: "1.0.9" }, { filename: "tokenmaxx-1.0.10-windows-x64.zip" }));
});
