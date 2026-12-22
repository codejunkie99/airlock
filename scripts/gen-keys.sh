#!/usr/bin/env bash
# Future key rotation only. Do not run this while the published public keys
# match the private keys already stored in Railway and GitHub Actions.
# A new pair will not verify tokens or Sparkle updates signed by the current secrets.
# Writes only public keys into the repo. The private keys go to files outside the repo that
# only you can read, so they never appear in a terminal transcript or an agent's output.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
if ! command -v node >/dev/null 2>&1; then
  echo "node is required to generate the keys." >&2
  exit 1
fi

export ROOT
node <<'JS'
import { generateKeyPairSync } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";

function pair() {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const spki = publicKey.export({ format: "der", type: "spki" });
  const pkcs8 = privateKey.export({ format: "der", type: "pkcs8" });
  return {
    pub: spki.subarray(-32).toString("base64"),
    seed: pkcs8.subarray(-32).toString("base64"),
  };
}

const license = pair();
const sparkle = pair();
const root = process.env.ROOT;
writeFileSync(`${root}/licensing/license-token-public.b64`, license.pub + "\n");
writeFileSync(`${root}/macos/SUPublicEDKey`, sparkle.pub + "\n");

const swiftPath = `${root}/macos/Sources/AirlockApp/LicenseStore.swift`;
const swift = readFileSync(swiftPath, "utf8");
const next = swift.replace(
  /static let tokenPublicKey = ".*"/,
  `static let tokenPublicKey = "${license.pub}"`,
);
if (next === swift) {
  console.error("Could not update LicenseStore.swift");
  process.exit(1);
}
writeFileSync(swiftPath, next);

console.log("Public keys written. Commit these files:");
console.log("  licensing/license-token-public.b64");
console.log("  macos/SUPublicEDKey");
console.log("  macos/Sources/AirlockApp/LicenseStore.swift");
console.log("");
console.log("License token public key:");
console.log(license.pub);
console.log("Sparkle public key:");
console.log(sparkle.pub);
console.log("");
const outDir = `${process.env.HOME}/.tokenmaxx-key-rotation-${new Date().toISOString().replace(/[:.]/g, "-")}`;
mkdirSync(outDir, { mode: 0o700 });
writeFileSync(`${outDir}/LICENSE_TOKEN_PRIVATE_KEY`, license.seed + "\n", { mode: 0o600 });
writeFileSync(`${outDir}/SPARKLE_ED_PRIVATE_KEY`, sparkle.seed + "\n", { mode: 0o600 });
console.log("Private keys were written outside the repository, readable only by you. Copy each");
console.log("value into its secret by hand, then delete the directory:");
console.log(`  ${outDir}/LICENSE_TOKEN_PRIVATE_KEY  -> Railway LICENSE_TOKEN_PRIVATE_KEY`);
console.log(`  ${outDir}/SPARKLE_ED_PRIVATE_KEY     -> GitHub Actions SPARKLE_ED_PRIVATE_KEY`);
JS
