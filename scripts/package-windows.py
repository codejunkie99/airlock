#!/usr/bin/env python3
"""Pack tokenmaxx-<version>-windows-x64.zip for the GitHub Release.

upload-release.mjs accepts only this file name for Windows. The license API
serves it from the private release manifest after that upload.
"""

from __future__ import annotations

import argparse
import re
import sys
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SEMVER = re.compile(r"^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?$")

QUICKSTART = """tokenmaxx for 64-bit Windows 10 and Windows 11
==============================================

This folder is the tokenmaxx engine (airlock.exe) and this note.

1. Keep these files together after you extract the zip.
2. If Windows shows "Windows protected your PC", click More info, then Run anyway.
   This build is not code-signed yet.
3. Open PowerShell in this folder.
4. Save the license key from your receipt. It starts with TMX-.
   One key is for one computer.

   .\\airlock.exe policy set --license-key TMX-XXXX-XXXX

5. Connect your coding agents. This does not need administrator rights.

   .\\airlock.exe install --with-rules

6. Restart the agent, then check the install.

   .\\airlock.exe doctor

Need the installer again later? Open https://tokenmaxx.pro/download and paste the same key.
Lost the key? Sign in at https://api.tokenmaxx.pro/api/portal with the email you used at checkout.
"""


def cargo_version() -> str:
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    match = re.search(r'(?m)^version = "([^"]+)"', text)
    if not match or not SEMVER.fullmatch(match.group(1)):
        raise SystemExit("Cargo.toml package version is not semver")
    return match.group(1)


def normalize_version(raw: str | None) -> str:
    text = (raw or "").strip()
    if text.startswith("refs/tags/"):
        text = text.rsplit("/", 1)[-1]
    if text.startswith("v"):
        candidate = text[1:]
        if SEMVER.fullmatch(candidate):
            return candidate
    if SEMVER.fullmatch(text):
        return text
    if text in {"", "main", "master"} or text.startswith("refs/heads/"):
        return cargo_version()
    raise SystemExit(f"Windows zip version must be semver, got {raw!r}")


def windows_zip_name(version: str) -> str:
    return f"tokenmaxx-{normalize_version(version)}-windows-x64.zip"


def build_zip(version: str, binary: Path, out_dir: Path) -> Path:
    if not binary.is_file():
        raise SystemExit(f"Missing Windows binary: {binary}")
    licenses = ROOT / "THIRD_PARTY_LICENSES.txt"
    if not licenses.is_file():
        raise SystemExit(f"Missing {licenses}")
    note = QUICKSTART
    if "All sales final" in note or "TMX-" not in note:
        raise SystemExit("QUICKSTART.txt failed its content check")
    out_dir.mkdir(parents=True, exist_ok=True)
    dest = out_dir / windows_zip_name(version)
    if dest.exists():
        dest.unlink()
    with zipfile.ZipFile(dest, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        archive.write(binary, "airlock.exe")
        archive.writestr("QUICKSTART.txt", note.replace("\n", "\r\n"))
        archive.write(licenses, "THIRD_PARTY_LICENSES.txt")
    with zipfile.ZipFile(dest) as archive:
        names = archive.namelist()
    expected = ["airlock.exe", "QUICKSTART.txt", "THIRD_PARTY_LICENSES.txt"]
    if names != expected:
        raise SystemExit(f"Unexpected zip entries: {names}")
    return dest


def self_test() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        binary = root / "airlock.exe"
        binary.write_bytes(b"MZ-fake-airlock")
        dest = build_zip("v1.2.3", binary, root / "dist")
        if dest.name != "tokenmaxx-1.2.3-windows-x64.zip":
            raise SystemExit(f"Unexpected zip name {dest.name}")
        with zipfile.ZipFile(dest) as archive:
            note = archive.read("QUICKSTART.txt").decode("utf-8")
            exe = archive.read("airlock.exe")
        if exe != b"MZ-fake-airlock":
            raise SystemExit("airlock.exe bytes were not stored")
        for required in ("TMX-", "policy set --license-key", "install --with-rules", "Windows 10"):
            if required not in note:
                raise SystemExit(f"QUICKSTART.txt missing {required}")
        if "All sales final" in note:
            raise SystemExit("QUICKSTART.txt includes a refund line")
    print("package-windows self-test ok")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", default="", help="Release version or v-tag. Branch names use Cargo.toml.")
    parser.add_argument("--binary", type=Path, default=Path("target/release/airlock.exe"))
    parser.add_argument("--out-dir", type=Path, default=Path("dist"))
    parser.add_argument("--print-name", action="store_true", help="Print the zip file name and exit.")
    parser.add_argument("--self-test", action="store_true", help="Pack a fake binary and check the zip layout.")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return
    if args.print_name:
        print(windows_zip_name(args.version or cargo_version()))
        return
    dest = build_zip(args.version, args.binary, args.out_dir)
    print(dest)


if __name__ == "__main__":
    try:
        main()
    except BrokenPipeError:
        sys.exit(0)
