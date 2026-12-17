# Security Policy & Threat Model

tokenmaxx is a local AI-agent firewall, secret vault, APFS rewind engine, universal MCP proxy, and 3-tool MCP runner built for Apple Silicon macOS 14+ (`aarch64-apple-darwin`). Security fixes apply to the latest release on `main`.

---

## What tokenmaxx Protects

| Control | Scope | Source |
| --- | --- | --- |
| **Firewall & Autonomy Modes** | Classifies commands (`safe`, `mutating`, `high`, `critical`) across `active`, `strict`, `read_only`, and `paused` modes. Guards destructive deletes, force pushes, pipe-to-shell, sensitive paths, and repo-protected branches. | `src/policy.rs` |
| **Firewall Self-Protection** | A supervised command that reconfigures tokenmaxx itself (`airlock policy set`, `install`, `uninstall`, `vault set`/`delete`, `agent enable`/`disable`, `checkpoint rewind`) is classified Critical and needs approval in the HUD, whatever the allow rules say, and an engine that a supervised command starts refuses those subcommands outright. Opt-out markers written into the command text (`# airlock-allow`, `# allow-shell`) only count when a person types the command in an interactive shell, never for MCP tool calls or hooks. | `src/policy.rs`, `src/main.rs`, `src/install.rs` |
| **Touch ID Approval HUD** | Sends interactive approval prompts (`Allow Once`, `Allow Repo`, `Deny`, `Lock Read-Only`) over a local Unix domain socket (`~/Library/Application Support/Airlock/approval.sock`). Critical actions can require Touch ID or Apple Watch confirmation via `LocalAuthentication`. | `src/approval_ipc.rs`, `macos/Sources/AirlockApp/` |
| **macOS Kernel Seatbelt Sandbox** | Wraps external subprocesses (including background `session` processes) with `/usr/bin/sandbox-exec`, blocking access to `~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.kube`, `~/.config/gh`, `~/.docker`, `~/.npmrc`, `~/.netrc`, `~/.pypirc`, `~/Library/Keychains`, Chrome/Arc/Brave browser profiles, writes outside configured workspace roots, and writes to tokenmaxx's own data directory (engine binary, policy, audit trail, approval socket). | `src/sandbox.rs`, `src/runner_unix.rs` |
| **Monotonic `airlock.toml` Policy** | Repository policies committed to git can raise the minimum mode, enforce Seatbelt or Touch ID, protect branches, block command patterns, and gate MCP tools. They can never weaken or pause global tokenmaxx settings. | `src/policy.rs` |
| **Keychain Ghost Secrets** | Stores raw credentials in macOS Keychain (`com.airlock.mac.vault`) by piping values over stdin (`airlock vault set --value-stdin`). Agents receive opaque `airlock_ghost_...` handles injected only into execution environments and scrubbed (raw, base64, percent-encoded) from all outputs. | `src/vault.rs`, `src/redact.rs` |
| **Real-Time Secret Scrubber** | Strips PEM private keys, JWTs, Bearer tokens, URL credentials, prefixed API keys, and `.env` assignments from stdout, stderr, errors, and proxied MCP responses before byte capping or writing temp spill files. | `src/redact.rs`, `src/main.rs`, `src/mcp_proxy.rs` |
| **Universal MCP Proxy** | Intercepts JSON-RPC `tools/call` traffic for wrapped third-party stdio MCP servers, enforcing tool rules and Touch ID approvals, scrubbing secrets, capping text payloads at `16,384 B`, and logging metadata to `mcp_events.jsonl`. | `src/mcp_proxy.rs` |
| **APFS Rewind Checkpoints** | Takes zero-copy APFS `clonefile` workspace snapshots before mutating commands and creates a reversible safety checkpoint before every rewind. | `src/checkpoint.rs` |
| **`--root` / `AIRLOCK_ROOT` Fence** | Eagerly canonicalizes paths step-by-step across symlinks so `..` cannot escape. Blocks out-of-root `cwd`, `cd`, redirects, reads, writes, unlinks, and `fetch -o`. | `src/shell.rs` |
| **SSRF Guard** | Blocks non-HTTP(S) schemes, private/loopback/CGNAT/link-local/metadata IPs, `.local`/`.internal` hosts, and matching DNS answers on cross-origin redirects (max 5 hops) and all `websearch --fetch` calls. | `src/web.rs` |
| **Process Isolation & Cleanup** | Spawns external processes in isolated process groups on Unix (or Job Objects on Windows), closes dangling child pipe holders after `150 ms`, caps text downloads at `2 MiB` and `-o` binaries at `50 MiB`, and strips ANSI/OSC escapes. | `src/runner_unix.rs`, `src/runner_win.rs`, `src/output.rs` |
| **Zero Telemetry & Local UI** | Sends zero outbound analytics or update pings. `metrics.jsonl` records only counts, sanitized project leaf names, and command verbs (`AIRLOCK_NO_METRICS=1` disables). `airlock ui` binds strictly to `127.0.0.1` with `Host` and per-session `X-Airlock-Token` CSRF checks. | `src/metrics.rs`, `src/ui.rs` |
| **Safe Config Patching** | `airlock install` and `airlock agent enable` save `.airlock.bak` backups and preserve existing MCP servers and hooks. Native shell hooks (`airlock hook <host>`) fail open on a missing binary or `AIRLOCK_DISABLE_HOOK=1`. | `src/install.rs` |
| **Licence Enforcement in the Engine** | Release builds of the engine on macOS refuse `mcp`, `proxy`, `run` and `batch` (exit status 78) until tokenmaxx has activated the Mac: `~/Library/Application Support/Airlock/license.token` must hold an Ed25519-signed, unexpired grace token from the license server whose device id matches the file, and a signed binding of that grant to one hardware id. The engine reads this Mac's hardware id from IOKit and refuses a file bound to another Mac. The app writes that file after each successful activation or validation and removes it when the key is cleared. No environment variable or flag skips the check. | `src/license.rs`, `macos/Sources/AirlockApp/LicenseStore.swift` |

---

## Explicit Boundaries

1. **Kernel sandbox and `--root` scope:** macOS Seatbelt restricts filesystem access for external commands launched through tokenmaxx, and `--root` fences built-ins. However, processes still run under your local macOS user account, and commands executed outside tokenmaxx hooks or MCP are not intercepted. Use a VM or dedicated sandboxed account for untrusted repositories or adversarial code.
2. **SSRF exceptions and DNS rebinding:** Direct `fetch` allows `localhost` and private IPs so agents can inspect local dev servers (`websearch --fetch` always blocks them), and `SEARXNG_URL` permits user-configured local endpoints. tokenmaxx does not pin TCP destination IPs between DNS resolution and socket connect.
3. **Local data files on disk:** tokenmaxx stores policy, audit metadata, metrics, proxied MCP metadata, checkpoint snapshots, 1-hour web cache, and the engine's copy of the licence token (`license.token`: the signed token, its signature, the device id, the signed hardware binding and its signature, never the licence key) locally (never raw Keychain secret values). Delete them at any time on macOS:
   ```bash
   rm -rf "$HOME/Library/Application Support/Airlock" "$HOME/Library/Caches/Airlock"
   rm -f "${TMPDIR:-/tmp}"/airlock-out-*.txt
   ```
   To remove Keychain entries, delete secrets with `airlock vault delete <name>` (or remove `com.airlock.mac.vault` entries in Keychain Access).
4. **Search provider keys:** `BRAVE_API_KEY`, `TAVILY_API_KEY`, `EXA_API_KEY`, and `SEARXNG_URL` are sent only to the matching configured search endpoint and are never echoed back.
5. **Local builds vs. notarized releases:** `./scripts/build-mac-app.sh` ad-hoc signs `tokenmaxx.app` for local use on your Mac. Public distribution builds require an Apple Developer ID certificate and notarization via `notarytool`.
6. **What the licence check does and does not cover:** it keeps a copy of the app from running the engine for free. It is not a security boundary. Only `mcp`, `proxy`, `run` and `batch` wait for a licence; every other command always runs, including `hook`, `install`, `agent`, `checkpoint` and `vault`. Debug builds and non-macOS builds (including the Windows engine) carry no check. The token file is read only when a command starts, so a server or proxy that is already running is not stopped when the licence ends. Expiry is judged by the system clock, so setting the clock back makes an expired token look current. A token file copied to another Mac is refused there, because the engine compares its signed binding with the hardware id it reads from the Mac. The hardware id the server binds a licence to is computed by the client and sent as plain text, so a modified client can present another Mac's device and hardware ids. A patched binary skips all of it.

---

## Reporting a Vulnerability

Do **not** open a public issue for sandbox escapes, `--root` bypasses, secret redaction leaks, Keychain vault issues, SSRF flaws, or command-injection bugs. Report vulnerabilities privately via GitHub **Private Vulnerability Reporting** under the **Security** tab with `airlock --version`, macOS version, architecture, and minimal reproduction steps.
