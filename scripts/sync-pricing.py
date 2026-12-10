#!/usr/bin/env python3
"""Sync Airlock's dynamic pricing.json from live provider registries using ETag conditional HTTP."""

from __future__ import annotations

import argparse
import json
import math
import os
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

MODELS_DEV_URL = "https://models.dev/api.json"
LITELLM_URL = "https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json"
NON_CODING_TOKENS = (
    "audio",
    "image",
    "video",
    "tts",
    "transcribe",
    "translate",
    "embedding",
    "healthcare",
    "realtime",
    "search",
    "research",
)


def round_nickel(val: float) -> float:
    return max(0.05, round(val * 20.0) / 20.0)


def round4(val: float) -> float:
    return round(val, 4)


def is_non_coding(model_id: str) -> bool:
    return any(tok in model_id for tok in NON_CODING_TOKENS)


def newest_matching(cands: list[tuple[str, str, float]], pred) -> float | None:
    hits = [c for c in cands if pred(c[0])]
    if not hits:
        return None
    hits.sort(key=lambda c: (c[1], c[0]), reverse=True)
    return hits[0][2]


def derive_tools(
    anthropic: list[tuple[str, str, float]],
    openai: list[tuple[str, str, float]],
    google: list[tuple[str, str, float]],
) -> list[dict[str, Any]]:
    latest_sonnet = newest_matching(anthropic, lambda i: not is_non_coding(i) and "sonnet" in i)
    latest_opus = newest_matching(anthropic, lambda i: not is_non_coding(i) and "opus" in i)
    if latest_sonnet is not None and latest_opus is not None:
        claude_rate = round_nickel((latest_sonnet + latest_opus) * 0.5)
    else:
        claude_rate = round_nickel(latest_sonnet or latest_opus or 3.00)

    latest_g_fast = newest_matching(
        google,
        lambda i: not is_non_coding(i) and "lite" not in i and ("hydrogen" in i or "flash" in i),
    )
    latest_g_flag = newest_matching(
        google,
        lambda i: not is_non_coding(i) and ("neon" in i or "carbon" in i or "pro" in i),
    )
    if latest_g_fast is not None and latest_g_flag is not None:
        antigravity_rate = round_nickel((latest_g_fast + latest_g_flag) * 0.5)
    else:
        antigravity_rate = round_nickel(latest_g_fast or latest_g_flag or 2.25)

    latest_o_code = newest_matching(
        openai,
        lambda i: not is_non_coding(i)
        and "mini" not in i
        and "nano" not in i
        and "luna" not in i
        and "-pro" not in i
        and ("-sol" in i or "codex" in i or i in ("gpt-5", "gpt-5.1", "gpt-5.2")),
    )
    codex_rate = round_nickel(latest_o_code or 2.00)
    cursor_rate = round_nickel((claude_rate + codex_rate) * 0.5)
    windsurf_rate = round_nickel(((latest_sonnet or claude_rate) + (latest_g_fast or antigravity_rate) + codex_rate) / 3.0)
    all_tools_rate = round_nickel((claude_rate + cursor_rate + antigravity_rate + codex_rate + windsurf_rate) / 5.0)

    return [
        {"id": "all-tools", "name": "All Tools", "short_name": "All Tools", "usd_per_million": all_tools_rate, "derivation": "Blended across all coding tools"},
        {"id": "claude-code", "name": "Claude Code", "short_name": "Claude Code", "usd_per_million": claude_rate, "derivation": "Anthropic flagship coding tier"},
        {"id": "cursor", "name": "Cursor", "short_name": "Cursor", "usd_per_million": cursor_rate, "derivation": "Anthropic + OpenAI coding blend"},
        {"id": "codex", "name": "Codex", "short_name": "Codex", "usd_per_million": codex_rate, "derivation": "OpenAI flagship coding tier"},
        {"id": "antigravity", "name": "Antigravity", "short_name": "Antigravity", "usd_per_million": antigravity_rate, "derivation": "Google Gemini coding tier"},
        {"id": "claude-desktop", "name": "Claude Desktop", "short_name": "Claude", "usd_per_million": claude_rate, "derivation": "Anthropic flagship tier"},
        {"id": "windsurf", "name": "Windsurf", "short_name": "Windsurf", "usd_per_million": windsurf_rate, "derivation": "Multi-provider standard blend"},
    ]


def fetch_json(url: str, etag: str | None = None) -> tuple[int, dict[str, Any] | None, str | None]:
    headers = {"User-Agent": "airlock-pricing-sync/1.0"}
    if etag:
        headers["If-None-Match"] = etag
    req = urllib.request.Request(url, headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=20) as resp:
            return resp.status, json.loads(resp.read().decode("utf-8")), resp.headers.get("ETag")
    except urllib.error.HTTPError as e:
        if e.code == 304:
            return 304, None, e.headers.get("ETag") or etag
        raise


def parse_models_dev(payload: dict[str, Any]) -> tuple[dict[str, dict[str, float]], list[dict[str, Any]]]:
    models: dict[str, dict[str, float]] = {}
    cands: dict[str, list[tuple[str, str, float]]] = {"anthropic": [], "openai": [], "google": []}

    for prov in ("anthropic", "openai", "google", "opencode", "deepseek", "xai"):
        p_models = (payload.get(prov) or {}).get("models") or {}
        for raw_id, entry in p_models.items():
            cost = entry.get("cost")
            if not isinstance(cost, dict) or "input" not in cost:
                continue
            inp = float(cost["input"])
            out = float(cost.get("output", inp * 5.0))
            if not (math.isfinite(inp) and math.isfinite(out)) or inp < 0 or out < 0:
                continue
            cached = float(cost.get("cache_read", round4(inp * 0.10)))
            cwrite = float(cost.get("cache_write", round4(inp * 1.25) if prov == "anthropic" else inp))
            norm = raw_id.strip().lower()
            rates = {
                "input_per_m": round4(inp),
                "cached_read_per_m": round4(cached),
                "cache_write_per_m": round4(cwrite),
                "output_per_m": round4(out),
            }
            if prov in ("anthropic", "openai", "google") or norm not in models:
                models[norm] = rates
            if prov in cands and inp > 0:
                cands[prov].append((norm, str(entry.get("release_date") or ""), inp))

    sorted_models = dict(sorted(models.items()))
    tools = derive_tools(cands["anthropic"], cands["openai"], cands["google"])
    return sorted_models, tools


def main() -> int:
    parser = argparse.ArgumentParser(description="Sync Airlock dynamic pricing catalog")
    parser.add_argument("--output", default="pricing.json", help="Output JSON path")
    parser.add_argument("--force", action="store_true", help="Ignore cached ETag")
    parser.add_argument("--trigger", default="github_workflow", help="Event trigger label")
    args = parser.parse_args()

    out_path = Path(args.output)
    existing: dict[str, Any] = {}
    if out_path.exists():
        try:
            existing = json.loads(out_path.read_text(encoding="utf-8"))
        except Exception:
            existing = {}

    prior_etag = None if args.force else existing.get("etag")
    status, data, new_etag = fetch_json(MODELS_DEV_URL, etag=prior_etag)
    now_ms = int(time.time() * 1000)

    if status == 304 or data is None:
        print("Airlock pricing unchanged (HTTP 304 from models.dev).")
        write_gh_output(changed=False, summary="No pricing changes (HTTP 304)")
        return 0

    models, tools = parse_models_dev(data)
    changed = existing.get("tools") != tools or existing.get("models") != models

    if not changed and out_path.exists():
        print(f"Airlock pricing unchanged ({len(models)} models verified).")
        write_gh_output(changed=False, summary=f"Verified {len(models)} models; no rate diff")
        return 0

    old_tool_map = {t["id"]: t["usd_per_million"] for t in existing.get("tools", []) if "id" in t}
    changes = []
    for t in tools:
        old_val = old_tool_map.get(t["id"])
        if old_val is not None and abs(old_val - t["usd_per_million"]) >= 0.009:
            changes.append({
                "ts_ms": now_ms,
                "trigger": args.trigger,
                "source": "models.dev",
                "tool_id": t["id"],
                "tool_name": t["name"],
                "old_usd_per_million": old_val,
                "new_usd_per_million": t["usd_per_million"],
            })

    history = (changes + existing.get("recent_changes", []))[:12]
    catalog = {
        "schema_version": 1,
        "source": "models.dev",
        "source_url": MODELS_DEV_URL,
        "etag": new_etag,
        "last_modified": None,
        "checked_at_ms": now_ms,
        "updated_at_ms": now_ms,
        "ttl_hours": 24,
        "auto_sync": True,
        "last_trigger": args.trigger,
        "tools": tools,
        "models": models,
        "recent_changes": history,
    }
    out_path.write_text(json.dumps(catalog, indent=2) + "\n", encoding="utf-8")
    diff_summary = ", ".join(
        f"{c['tool_name']} ${c['old_usd_per_million']:.2f}->${c['new_usd_per_million']:.2f}/M"
        for c in changes
    ) or f"Synced {len(models)} model rates"
    print(f"Updated {out_path}: {diff_summary}")
    write_gh_output(changed=True, summary=diff_summary)
    return 0


def write_gh_output(changed: bool, summary: str) -> None:
    gh_out = os.environ.get("GITHUB_OUTPUT")
    if not gh_out:
        return
    with open(gh_out, "a", encoding="utf-8") as fh:
        fh.write(f"changed={'true' if changed else 'false'}\n")
        fh.write(f"summary={summary}\n")


if __name__ == "__main__":
    sys.exit(main())
