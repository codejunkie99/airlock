# tokenmaxx

**Local AI-agent firewall, secret vault, APFS rewind engine, universal MCP proxy, and fast 3-tool MCP runner for Apple Silicon macOS.**

tokenmaxx sits between your AI coding agents (Claude Code, Cursor, Antigravity, Codex, Claude Desktop, and OpenCode) and your Mac. It combines a native SwiftUI menu bar app (`tokenmaxx.app`) with a single compiled Rust engine (`airlock`) to inspect commands, sandbox subprocesses in the macOS kernel, scrub credentials before they reach models, rewind workspace mutations, and speed up local tool calls.

---

The macOS app is now **tokenmaxx**. Existing agent setups still use the `airlock` command, MCP server name, and local data directory. In Overview, press **⌃⌘S** to collapse or expand the sidebar. Click a workspace for its activity over the selected time range.

## Core Capabilities

- **AI-Agent Firewall & Touch ID HUD:** Classifies shell and MCP actions (`safe`, `mutating`, `high`, `critical`) across four posture modes (`active`, `strict`, `read_only`, `paused`). Risky commands trigger a live macOS approval popup over a local Unix socket (`Allow Once`, `Always Allow` for a repo, `Deny`, or `Lock Read-Only`), with optional Touch ID or Apple Watch sign-off for Critical risks.
- **macOS Kernel Seatbelt Sandbox:** Wraps external child commands in `/usr/bin/sandbox-exec` so scripts cannot read `~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.kube`, `~/.config/gh`, `~/.docker`, `~/.npmrc`, `~/.netrc`, `~/.pypirc`, `~/Library/Keychains`, or browser profiles (Chrome, Arc, Brave), and cannot write outside allowed workspace roots.
- **APFS Rewind Checkpoints:** Captures zero-copy APFS `clonefile` snapshots automatically before mutating commands (or on demand). Inspect added, modified, and deleted files, then rewind a repository atomically while saving a reversible safety checkpoint first.
- **Universal MCP Proxy & Inspector:** Wraps third-party stdio MCP servers (GitHub, Postgres, Playwright, and others) with `airlock proxy` to enforce firewall rules, gate specific tools, scrub leaked secrets, cap payloads at `16,384 B`, and log JSON-RPC `tools/call` events locally.
- **Keychain Ghost Secrets & Real-Time Secret Scrubber:** Stores credentials in macOS Keychain (`com.airlock.mac.vault`) via stdin and hands agents opaque `airlock_ghost_...` handles. tokenmaxx injects real values only at execution time and scrubs raw, base64, and percent-encoded matches alongside PEM private keys, JWTs, Bearer tokens, URL credentials, prefixed API keys, and `.env` assignments before output reaches any model or spill file.
- **Monotonic Team Policy (`airlock.toml`):** Commit an `airlock.toml` file in any repository to lock down protected branches, blocked commands, gated MCP tools, kernel sandboxing, and Touch ID rules. Repo policies can only tighten global settings and can never weaken or pause them.
- **Fast 3-Tool MCP Runner & `smart_digest`:** Exposes strictly three MCP tools (`run`, `run_batch`, `session`) with zero `anyOf`/`oneOf` schema bloat, 50+ zero-spawn POSIX built-ins (`rg`, `fd`, `awk`, `jq`, `sed`, `diff`, `outline`, `slice`, `fetch`, `websearch`, `compact`), a live-invalidated 64 MB RAM workspace cache, 150 ms orphan-pipe cleanup, and `< 8.8 KB` inline web/output distillation.

---

## Quick Start (Apple Silicon macOS)

### Build the Native App & DMG

Requires macOS 14+ on Apple Silicon, Rust (`cargo`), and Swift 5.10+:

```bash
./scripts/build-mac-app.sh
open dist/tokenmaxx.app
```

1. Open `tokenmaxx.app` (it runs in the macOS menu bar).
2. Open the **Agents** tab and toggle on any detected coding agent (tokenmaxx saves `.airlock.bak` backups before editing configs).
3. In **Settings**, click **Install CLI**. That links `~/.local/bin/tokenmaxx` and keeps `~/.local/bin/airlock` as an alias.

### Build and Configure via CLI

```bash
cargo test --locked
cargo build --release --locked
./target/release/airlock install --dry-run
./target/release/airlock install --with-rules
./target/release/airlock doctor
```

Restart your agent (or reload MCP servers) after enabling tokenmaxx. To remove tokenmaxx entries, rules, and hooks cleanly, run `airlock uninstall`.

`airlock install`, `airlock uninstall`, and the other commands that change tokenmaxx's own settings (`airlock policy set`, `airlock agent enable`/`disable`, `airlock vault set`/`delete`, `airlock checkpoint rewind`, ...) need your approval in tokenmaxx before they run, however they are written. tokenmaxx.app does not ask about the changes you make in its own window. See [docs/AGENT_SETUP.md](docs/AGENT_SETUP.md).

---

## CLI Quick Reference

| Command | Purpose |
| --- | --- |
| `airlock mcp [--root <dir>]` | Start the 3-tool stdio MCP server (`run`, `run_batch`, `session`) |
| `airlock proxy --name <name> -- <cmd...>` | Run a transparent stdio MCP firewall, scrubber, and inspector proxy |
| `airlock mcp-servers <list\|wrap\|unwrap>` | Discover and proxy-wrap third-party MCP servers across agents |
| `airlock hook <host>` | Evaluate native shell `PreToolUse` hooks (`antigravity`, `claude-code`, `cursor`, `codex`) |
| `airlock checkpoint <list\|create\|diff\|rewind>` | Manage zero-copy APFS workspace snapshots and one-click rewind |
| `airlock vault <list\|set\|delete>` | Store and manage macOS Keychain Ghost Secrets (reads values via stdin only) |
| `airlock policy <get\|set\|init-repo>` | Read or update firewall posture, guards, roots, and repo `airlock.toml` |
| `airlock agent <list\|enable\|disable>` | Inspect or toggle individual AI coding agent integrations |
| `airlock status [--window 24h\|7d\|all] --json` | Print combined firewall, metrics, agents, audit, and HUD status JSON |
| `airlock doctor [--json]` | Run a 1-second local latency, cache, and filesystem check |
| `airlock run <cmd>` / `airlock batch [cmds...]` | Execute a single command or parallel batch from Terminal |
| `airlock audit` / `airlock redact` | Inspect the local security audit ledger or test secret redaction |

---

## Context & Latency Savings

tokenmaxx's 3-tool MCP runner consolidates multi-step searches into one `run_batch` call (default `8,800 B` inline budget) and distills large HTML/JSON/Markdown pages into compact line-numbered structural maps cached locally for 1 hour in `~/Library/Caches/Airlock/web/`:

| Feature | Default Behavior | Benefit |
| --- | --- | --- |
| 50+ built-ins (`rg`, `fd`, `awk`, `jq`, `outline`, `slice`, `diff`) | Run in-process with 64 MB FSEvents RAM cache | Sub-millisecond execution with zero child spawns |
| `run_batch` parallel & DAG jobs | Combines independent checks into 1 MCP turn (`8,800 B` cap) | Cuts multi-turn prompt replay and tool wait time |
| `fetch` + `smart_digest` | Distills web docs into `< 8.8 KB` `L...` maps + 1-hour cache | Avoids inline output spills; warm drill-downs in `< 10 ms` |
| Orphan-pipe cleanup | Closes dangling background-child pipes after `150 ms` | Eliminates 25-60 s shell EOF stalls |

Run `airlock doctor` on your Mac to benchmark built-in latency, 12x parallel burst throughput, and native shell spawn overhead directly. See [`BENCHMARKS.md`](BENCHMARKS.md) for methodology and distillation metrics.

---

## Go Deeper

- [`docs/AGENT_SETUP.md`](docs/AGENT_SETUP.md): Auto-install, per-agent toggles, MCP proxy wrapping, manual configs, `airlock.toml`, and environment variables
- [`SECURITY.md`](SECURITY.md): Threat model, Seatbelt kernel sandbox, Keychain Ghost Secrets, SSRF guard, and local data cleanup
- [`BENCHMARKS.md`](BENCHMARKS.md): Local profiler guide, `smart_digest` distillation numbers, and caveats
- [`AGENTS.md`](AGENTS.md) / [`CONTRIBUTING.md`](CONTRIBUTING.md): Architecture map, invariants, and verification checks
- [`llms.txt`](llms.txt): Compact machine-readable repository index

## Local usage and tray savings on macOS

The tray shows estimated USD and input-token savings based on recorded output. Hover over
the activity graph for an interval or over the dollar amount for the latest
linked Codex request. The Agents tab lists usage separately from MCP setup.

After installing the app and its Airlock engine, run these commands from
the repository root to enable the optional per-user services. They require
macOS with Python 3 at `/usr/bin/python3`.

```sh
python3 scripts/request-meter.py --install
python3 scripts/github-pricing.py --install
python3 scripts/request-meter.py --report
```

The meter checks local logs every 30 seconds. It stores hashed identifiers,
timestamps, model names, token counts and pricing metadata in
`~/Library/Application Support/Airlock/requests.sqlite3`. It does not copy
prompts or completions to the database. The report lists the ten latest
records. Reinstall after updating either script.

Codex response records can be linked to Airlock results by turn, timing
and output size. Matched results estimate the direct removed input at the request's
current input rate. Unmatched results have no savings amount. Claude Code,
Antigravity and OpenCode readers depend on the available local logs.

The engine compares returned tool output with the recorded command output, capped
at 30,000 bytes per command to approximate the native shell's output limit.
Downloaded web content is excluded. Older raw records have only aggregate output
sizes and use one cap for the entire result. The estimate converts four bytes
to one input token and counts each removed token once. Grouped commands and
possible later context transmissions are tracked separately from token savings.

Every pricing sync, and once an hour while the app runs, the engine rescans the
last 30 days of agent logs. Direct input savings are priced using the current
fresh-input and cache-write model mix for each agent. All Tools adds each agent's
estimated dollars. Actual counterfactual API charges depend on model tokenization,
cache behavior and billing terms. The estimates are not invoice credits.

Hourly metric history survives ledger rotation. Existing history keeps its
activity totals, and savings from retained raw output records are recalculated.
Output records previously discarded cannot be reconstructed; the CLI reports
savings coverage when only part of the history has usable measurements.

The app and `airlock` keep their own model prices in sync with LiteLLM's
price map, covering chat models from every provider it lists. models.dev
fills models LiteLLM lacks and dates the per-tool rates used until there
is local usage to weight. A model the catalog cannot price triggers a
sync right away (at most every 10 minutes), and an ETag recheck every 6
hours catches price changes on known models. `airlock pricing sync
--force` syncs on demand.

The optional meter's pricing sync conditionally fetches LiteLLM from
GitHub and models.dev every 15 minutes while automatic pricing is
enabled. The local model mix refreshes hourly. Fresh input, cache reads and writes use separate rates.
The tray estimates avoided input at the observed mix using four trimmed
bytes per token. Historical events do not identify what the untrimmed
request would have cost. Subscription discounts, missing rates and
provider-specific cache behavior can change actual charges.

To stop the services and prevent them from loading at login, run

```sh
for label in com.airlock.request-meter com.airlock.github-pricing; do
  launchctl bootout "gui/$(id -u)/$label"
  rm -f "$HOME/Library/LaunchAgents/$label.plist"
done
```

This leaves local usage data in place.
