#!/usr/bin/env bash
# Generate the two Ed25519 keypairs tokenmaxx uses.
# Writes only public keys into the repo. Prints private keys on this terminal
# so they can be pasted into Vercel and GitHub secrets. Do not commit that output.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
if ! command -v node >/dev/null 2>&1; then
  echo "node is required to generate the keys." >&2
  exit 1
fi

export ROOT
node <<'JS'
import { generateKeyPairSync } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";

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
console.log("Paste the private keys into secrets. Do not commit them.");
console.log("Vercel LICENSE_TOKEN_PRIVATE_KEY=");
console.log(license.seed);
console.log("GitHub Actions SPARKLE_ED_PRIVATE_KEY=");
console.log(sparkle.seed);
JS
