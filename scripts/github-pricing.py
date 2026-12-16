"""Refresh local Airlock prices without uploading usage or requiring a GitHub token."""
import json
import math
import os
from pathlib import Path
import plistlib
import re
import subprocess
import sys
import sqlite3
import tempfile
import time

ROOT = Path.home() / "Library/Application Support/Airlock"
CLI = ROOT / "bin/airlock"
LIVE = ROOT / "pricing.json"
LABEL = "com.airlock.github-pricing"
GITHUB = "https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json"
DEV = "https://models.dev/api.json"


def save(path, data):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as f:
        f.write(data)
    os.replace(f.name, path)


def run(*args, **env):
    return json.loads(subprocess.check_output(
        [str(CLI), *args, "--json"], env=dict(os.environ, **env), timeout=120))


def catalog(name, url):
    path = ROOT / (name + "-prices.json")
    try:
        result = run("pricing", "sync", "--trigger", "github_poll",
                     AIRLOCK_PRICING_PATH=str(path), AIRLOCK_PRICING_SOURCE_URL=url)
        if result["source"] != name or result["status"] == "error":
            raise ValueError("unexpected source or sync failed")
    except (ValueError, OSError, subprocess.SubprocessError):
        if not path.exists():
            return None
    data = json.loads(path.read_bytes())
    if data["source"] != name or len(data["models"]) < 20:
        return None
    return data


def weights():
    # Only keep aggregate input counts locally. Never forward them to a registry.
    path = ROOT / "pricing-weights-v2.json"
    if not path.exists() or time.time() - path.stat().st_mtime >= 3600:
        try:
            report = run("usage-scan", "--window", "all")
            rows = [[p["id"], m["model"], m["input_tokens"],m["cached_read_tokens"],m["cache_write_tokens"]]
                    for p in report["providers"] for m in p["models"] if m["total_tokens"]]
            if rows:
                save(path, json.dumps(rows).encode())
        except (ValueError, OSError, subprocess.SubprocessError):
            pass
    return json.loads(path.read_bytes()) if path.exists() else []


def price(models, rows, provider, fallback):
    total = cost = matched = 0
    for group, name, fresh, reads, writes in rows:
        if provider and provider != group:
            continue
        key = name.lower()
        base = re.sub(r"-(xhigh|high|medium|low|minimal)$", "", key)
        entry = models.get(key) or models.get(base) or models.get(base.split("/")[-1],{})
        for kind,count in [("input_per_m",fresh),("cached_read_per_m",reads),("cache_write_per_m",writes)]:
            rate = entry.get(kind)
            if rate is not None and math.isfinite(rate) and rate >= 0:
                matched += count
            elif kind=="input_per_m":
                rate = fallback
            else:
                # No quoted cache rate. Never substitute the fresh input price.
                rate = 0
            cost += rate * count
            total += count
    return (round(cost / total, 6), matched / total) if total else (fallback, 0)


def sync():
    original = LIVE.read_bytes()
    current = json.loads(original)
    if not current["auto_sync"]:
        return
    git = catalog("litellm", GITHUB)
    dev = catalog("models.dev", DEV)
    if not git or not dev:
        raise RuntimeError("Missing price source, retaining previous catalog")
    models = {**dev["models"], **git["models"]}
    rows = weights()
    meter = ROOT/"requests.sqlite3"
    if meter.is_file():
        try:
            with sqlite3.connect(meter.as_uri()+"?mode=ro",uri=True) as db:
                rows.extend(db.execute("""SELECT client,model,sum(fresh_tokens),sum(coalesce(cached_input_tokens,0)),
                    sum(coalesce(cache_write_tokens,0)) FROM usage_cost
                    WHERE client IN ('opencode','openclaw','hermes','deepseek') AND fresh_tokens IS NOT NULL
                    GROUP BY client,model""").fetchall())
        except sqlite3.Error:
            pass
    tools = git["tools"]
    providers = {"all-tools": None, "codex": "openai", "antigravity": "google",
                 "claude-code": "anthropic", "claude-desktop": "anthropic"}
    for tool in tools:
        if tool["id"] in providers:
            provider = providers[tool["id"]]
            rate, coverage = price(models, rows, provider, tool["usd_per_million"])
            if any(provider is None or row[0]==provider for row in rows):
                tool.update(usd_per_million=rate,
                            derivation=f"Local input mix · {coverage:.1%} matched · unpriced cache excluded from cost")
    if LIVE.read_bytes() != original:
        return  # A settings change or manual sync won the race.
    if current["models"] != models or current["tools"] != tools:
        current["updated_at_ms"] = int(time.time() * 1000)
    current.update(models=models, tools=tools, source="LiteLLM + models.dev",
                   source_url=GITHUB, etag=None, last_modified=None,
                   checked_at_ms=min(git["checked_at_ms"], dev["checked_at_ms"]),
                   last_trigger="github_poll")
    save(LIVE, json.dumps(current, indent=2).encode())


def install():
    if not CLI.is_file():
        raise SystemExit("Install the Airlock engine before enabling pricing sync.")
    if not LIVE.exists():
        run("pricing","sync","--trigger","initial_setup")
    if not LIVE.exists():
        raise SystemExit("No pricing catalog available. Retry after connecting to the network.")
    script = ROOT / "github-pricing.py"
    save(script, Path(__file__).read_bytes())
    plist = Path.home() / "Library/LaunchAgents" / (LABEL + ".plist")
    plist.parent.mkdir(exist_ok=True)
    save(plist, plistlib.dumps(dict(Label=LABEL, RunAtLoad=True, StartInterval=900,
        ProgramArguments=["/usr/bin/python3", str(script)], ProcessType="Background")))
    domain = "gui/" + str(os.getuid())
    subprocess.run(["launchctl", "bootout", domain + "/" + LABEL], stderr=subprocess.DEVNULL)
    subprocess.run(["launchctl", "bootstrap", domain, str(plist)], check=True)


if __name__ == "__main__":
    if sys.argv[1:] == ["--install"]:
        install()
    else:
        sync()
