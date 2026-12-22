# AGENTS.md: AI Agent Guide for Airlock

Guide for coding agents using `airlock` MCP or modifying this repository.

---

## 1. Using Airlock MCP

Airlock exposes strictly **3 MCP tools** with **0** `anyOf`/`oneOf` schema unions:

| Tool | Use | Key Parameters & Defaults |
| --- | --- | --- |
| `run` | Single POSIX/bash command | `cmd`, `cwd?`, `timeout_ms?`, `compact?` (`false`), `max_output_bytes?` (`16384`) |
| `run_batch` | Parallel (`cmds`) or DAG (`jobs`: `id`, `after`, `after_any`, `$OUT_<id>`, `$FILE_<id>`) | Default budget **`8,800 B`** (`$TMPDIR/airlock-out-*.txt` spill if exceeded) |
| `session` | Background servers, watchers, REPLs | `action` (`start\|read\|write\|kill`), `id?`, `cmd?`, `cwd?`, `input?`, `wait_for?` (regex / `port:<N>`) |

- **Batch independent work in 1 call:** Send `run_batch` with top-level `cwd` + `cmds` and keep the default `8,800 B` cap unless more output is required.
- **Prefer zero-spawn built-ins over `python -c`:** Use `rg --counts`, `rg -N -I`, `fd -H --no-ignore -t f`, `fd ... | xargs wc -l | grep -v ' total$' | sort -rn`, `outline`, `slice file:A-B`, `awk`, `jq`, `sed`, `diff`, `compact`.
- **Use two-step `fetch`:** Run `fetch <url>` for the `L...` structural map (1-hour cache + `ETag` `304`), then drill down with `--query`, `--section`, `--find`, or `--lines A-B` (`< 10 ms`; `--fresh` bypasses cache).
- **Respect firewall & vault guardrails:** Never ask users to paste raw secrets into prompts when a Keychain Ghost Secret handle (`airlock_ghost_...`) is available. Use `airlock checkpoint list --json` and `airlock policy get` to inspect active guardrails.

---

## 2. Source Architecture

Airlock consists of a Rust engine (`src/`, primary target `aarch64-apple-darwin` with cross-platform Unix/Windows support) and a native macOS 14+ SwiftUI menu bar app (`macos/`).

| Path | Responsibility |
| --- | --- |
| `src/main.rs` | Clap CLI (`mcp`, `proxy`, `mcp-servers`, `hook`, `checkpoint`, `vault`, `policy`, `agent`, `status`, `run`, `batch`, `doctor`, `install`, `uninstall`, `stats`, `ui`, `audit`, `redact`, `test-approval`, `licenses`) + `rmcp` stdio MCP server (`AirlockMcp`) |
| `src/policy.rs` | Protection modes (`active`, `strict`, `read_only`, `paused`), command risk classification, allowlist rules, monotonic `airlock.toml` repo policy loader, and `audit.jsonl` ledger |
| `src/approval_ipc.rs` | Local Unix domain socket IPC (`approval.sock`) between CLI/MCP/proxy and the native macOS Touch ID approval HUD |
| `src/sandbox.rs` | macOS Kernel Seatbelt (`/usr/bin/sandbox-exec`) SBPL profile generator blocking sensitive home paths, Keychains, browser profiles, and out-of-fence writes |
| `src/checkpoint.rs` | Instant APFS `clonefile` workspace snapshots, FNV-1a manifest diffs, atomic rewind with safety checkpoints, and retention cap (`25`) |
| `src/vault.rs` | macOS Keychain Ghost Secrets (`com.airlock.mac.vault`), stdin-only storage, `airlock_ghost_...` handle resolution, and runtime env injection |
| `src/redact.rs` | Real-time secret scrubber for Ghost Vault values (raw, base64, percent-encoded), PEM keys, JWTs, Bearer tokens, URL credentials, prefixed keys, and `.env` assignments |
| `src/mcp_proxy.rs` | Transparent stdio JSON-RPC proxy (`airlock proxy`) enforcing tool rules, Touch ID gates, secret redaction, `16,384 B` response caps, and `mcp_events.jsonl` logging |
| `src/shell.rs` | `deno_task_shell` POSIX execution, `--root` / `AIRLOCK_ROOT` fence, DAG `run_batch`, and core built-ins |
| `src/builtins_text.rs`, `src/builtins_code.rs`, `src/diff.rs` | `awk`, `xargs`, `jq`, `outline`, `slice`, Myers `diff`, `fold`, `compact`, and text/code utilities |
| `src/runner_unix.rs`, `src/runner_win.rs` | Isolated subprocess execution (process groups on Unix, Job Objects on Windows), Seatbelt invocation on macOS, and 150 ms orphan-pipe close |
| `src/workspace_cache.rs` | 64 MB LRU file cache invalidated by FSEvents (`notify`) on macOS or `ReadDirectoryChangesW` on Windows (`AIRLOCK_NO_CACHE=1` disables) |
| `src/session.rs` | Background `SessionManager` and `airlock doctor` profiler |
| `src/web.rs`, `src/digest.rs`, `src/output.rs` | Native-TLS HTTPS `fetch`, `websearch`, `smart_digest`, SSRF guard, UTF-8 byte capping, and temp spills |
| `src/install.rs` | Atomic binary install, `.airlock.bak` backups, agent config updaters (JSON and Codex TOML), MCP server discovery/wrapping, usage rules, and `PreToolUse` hooks |
| `src/license.rs` | Licence gate for the agent-facing commands. Verifies the app's Ed25519-signed grace token in `license.token` against the pinned public key; release builds on macOS refuse `mcp`, `proxy`, `run`, and `batch` until it verifies, and nothing in the environment skips that |
| `src/metrics.rs`, `src/ui.rs`, `src/ui.html` | Privacy-safe `metrics.jsonl` (`AIRLOCK_NO_METRICS=1`) and local `127.0.0.1` web UI with `X-Airlock-Token` CSRF protection |
| `macos/Sources/AirlockApp/` | Native SwiftUI menu bar app, Command Center UI (`CommandCenterView.swift`), Touch ID approval HUD (`LocalAuthentication`), and CLI bridge |
| `scripts/build-mac-app.sh` | Builds release Rust binary + SwiftUI app, generates `AppIcon.icns`, signs `Airlock.app`, and packages `Airlock-<version>-arm64.dmg` |

---

## 3. Checks & Engineering Invariants

Run these checks locally before finishing changes:

```bash
cargo test --locked
cargo clippy --all-targets -- -D warnings
cargo build --release --locked
(cd macos && swift build -c release -Xswiftc -warnings-as-errors)
./target/release/airlock doctor
```

1. **Keep strictly 3 MCP tools:** `airlock mcp` must expose only `run`, `run_batch`, and `session` with `0` `anyOf`/`oneOf` fields (`mcp_schema_has_zero_anyof_and_keeps_three_tools` must pass).
2. **Enforce workspace fences everywhere:** Route all built-in file operations through `ctx.resolve_path(..., PathAccess::Read | Write | Unlink)` and keep Seatbelt `allowed_roots` aligned with `AIRLOCK_ROOT` and `policy.allowed_roots`.
3. **Scrub secrets before persistence or return:** Redact stdout, stderr, error messages, and proxied MCP payloads before capping, spilling to temp files, or returning to callers. Never accept or pass raw vault secret values in CLI argv.
4. **Keep `airlock.toml` strictly monotonic:** Repository policies may only strengthen global security posture, never weaken or pause it.
5. **Invalidate `workspace_cache::global()`** on every file-mutating built-in and never exceed UTF-8 `max_output_bytes` or split mid-character.
6. **Stay dependency-lean and privacy-safe:** Prefer native macOS frameworks, pure Rust, and zero outbound telemetry. Keep tests and docs free of personal paths, raw secrets, or unreleased model names.
