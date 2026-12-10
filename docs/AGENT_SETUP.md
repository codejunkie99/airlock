# AI Agent Setup Guide

Connect your AI coding agents to Airlock with one click in `Airlock.app` or from Terminal using `airlock install` and `airlock agent`. Airlock automatically saves `.airlock.bak` backups before editing any client configuration file.

---

## 1. One-Click App Setup & CLI Auto-Install

In `Airlock.app`, open the **Agents** tab to toggle any detected client on or off, choose whether to install usage rules and native shell hooks, and wrap third-party MCP servers with Airlock Proxy.

From Terminal:

```bash
# Preview detected agents and config paths without touching disk
airlock install --dry-run

# Install binary to ~/Library/Application Support/Airlock/bin/airlock,
# patch detected MCP configs (.airlock.bak backups), and add rules + hooks
airlock install --with-rules

# Optional variants: rules without hooks, or built-ins fenced to one repo
airlock install --with-rules --no-hooks
airlock install --root /path/to/repo --with-rules
```

Or manage individual agents directly:

```bash
airlock agent list --json
airlock agent enable claude-code --with-rules
airlock agent enable cursor --with-rules --root /path/to/repo
airlock agent disable cursor
```

Restart your agent (or reload MCP servers), then run `airlock doctor` or `airlock status --json` to verify.

### Clean Uninstall

```bash
airlock uninstall --dry-run
airlock uninstall
```

To also remove local data, checkpoints, and cached web pages on macOS:

```bash
rm -rf "$HOME/Library/Application Support/Airlock" "$HOME/Library/Caches/Airlock"
```

---

## 2. Wrapping Third-Party MCP Servers (`airlock proxy`)

Airlock can proxy any stdio MCP server (GitHub, Postgres, Playwright, filesystem servers, etc.) to enforce policy rules, trigger Touch ID approval prompts, scrub leaked secrets, cap payloads at `16,384 B`, and log tool calls to `mcp_events.jsonl`.

```bash
# Discover third-party stdio MCP servers across your installed agents
airlock mcp-servers list --json

# Wrap or unwrap a specific server automatically
airlock mcp-servers wrap cursor postgres
airlock mcp-servers unwrap cursor postgres
```

Or wrap any upstream MCP command manually:

```json
{
  "mcpServers": {
    "postgres": {
      "command": "/Users/you/.local/bin/airlock",
      "args": ["proxy", "--name", "postgres", "--", "npx", "-y", "@modelcontextprotocol/server-postgres", "postgres://localhost/app"]
    }
  }
}
```

---

## 3. Native Shell Enforcement Hooks (`airlock hook`)

When enabled with `--with-rules` (without `--no-hooks`), Airlock installs lightweight `PreToolUse` hooks calling `airlock hook <host>` for supported hosts (`antigravity`, `claude-code`, `cursor`, `codex`, `windsurf`, `zcode`, plus an in-process Cordis guard for DSH).

- Intercepts risky native terminal commands with live firewall and Touch ID HUD protection, and nudges routine commands toward Airlock's fast 3-tool MCP runner.
- Fails open cleanly if the binary is missing, if `AIRLOCK_DISABLE_HOOK=1` is set, or if a command contains `# allow-shell`.

---

## 4. Universal Drop-In Agent Rule

Paste into rules or instructions for any AI coding client so the model uses `run_batch` and zero-spawn built-ins immediately:

```markdown
# Use Airlock MCP for Local Commands, Parallel Batches & Web Docs

- Default to Airlock MCP (`run`, `run_batch`, `session`) for searches, file counts, log/JSON inspection, multi-step checks, and web docs.
- Batch independent commands in `run_batch` with top-level `cwd` + `cmds: [...]` (or `jobs: [{id, cmd, after: ["prev"]}]` via `$OUT_prev` / `$FILE_prev`). Keep the default `8,800 B` cap unless you need more.
- Use zero-spawn built-ins instead of `python -c`: `rg` (`--counts`, `-N -I`), `fd -H --no-ignore -t f`, `fd ... | xargs wc -l | grep -v ' total$' | sort -rn`, `outline`, `slice file:A-B`, `awk`, `jq`, `sed`, `diff`, `stat`, `du`, `compact`.
- Read web pages in 2 steps: `fetch <url>` for the `L...` map (1-hour cache), then `--query`, `--section`, `--find`, or `--lines A-B` (`< 10 ms`; `--fresh` bypasses cache).
- Run background servers and watchers via `session(action="start", cmd="...", wait_for="READY"|"port:3000")`, then `read`, `write`, `kill`.
- Reference stored credentials using Keychain Ghost Secret handles (`airlock_ghost_...`) rather than pasting raw keys.
```

---

## 5. Manual Config Locations (macOS)

Replace `<AIRLOCK_BIN>` with an absolute binary path (for example `/Users/<you>/.local/bin/airlock` or `/Users/<you>/Library/Application Support/Airlock/bin/airlock`). Most MCP clients do not expand `~` or `$HOME` inside JSON/TOML configs.

| Client | MCP Config | Rule Placement |
| --- | --- | --- |
| **Antigravity** | `~/.gemini/config/mcp_config.json` or `~/.gemini/antigravity/mcp_config.json` | `~/.gemini/config/rules/airlock.md` |
| **Claude Code** | `~/.claude.json` (`claude mcp add airlock -- "<AIRLOCK_BIN>" mcp`) | `~/.claude/rules/airlock.md` or `CLAUDE.md` |
| **Claude Desktop** | `~/Library/Application Support/Claude/claude_desktop_config.json` | Project / Custom Instructions |
| **Cursor** | `~/.cursor/mcp.json` or `.cursor/mcp.json` | `.cursor/rules/airlock.mdc` or `AGENTS.md` |
| **Windsurf** | `~/.codeium/windsurf/mcp_config.json` | `.windsurfrules` or `AGENTS.md` |
| **Codex CLI** | `~/.codex/config.toml` *(TOML below)* | `~/.codex/AGENTS.md` or `AGENTS.md` |
| **ZCode** | `~/.zcode/cli/config.json` *(ZCode JSON below)* | `~/.zcode/AGENTS.md` |
| **DSH** | `~/.dsh/profiles/web/cordis.patch.yml` *(Cordis YAML below)* | `~/.dsh/AGENTS.md` |

Standard JSON clients (add `"--root", "/path/to/repo"` to `args` to fence built-ins):

```json
{
  "mcpServers": {
    "airlock": {
      "command": "<AIRLOCK_BIN>",
      "args": ["mcp"]
    }
  }
}
```

Codex CLI (`~/.codex/config.toml`):

```toml
[mcp_servers.airlock]
command = "<AIRLOCK_BIN>"
args = ["mcp"]
```

ZCode (`~/.zcode/cli/config.json`):

```json
{
  "mcp": {
    "servers": {
      "airlock": {
        "type": "stdio",
        "command": "<AIRLOCK_BIN>",
        "args": ["mcp"],
        "enabled": true
      }
    }
  }
}
```

DSH (`~/.dsh/profiles/web/cordis.patch.yml`):

```yaml
- insert:
    - id: mcp-airlock
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        serverName: airlock
        transport: stdio
        command: '<AIRLOCK_BIN>'
        args:
          - 'mcp'
```

---

## 6. Repository Team Policy (`airlock.toml`) & Ghost Secrets

Create a committed repo policy that tightens Airlock monotonically for every contributor:

```bash
airlock policy init-repo --cwd /path/to/repo
```

Store a credential in macOS Keychain via stdin (never pass secrets in CLI arguments) to receive an opaque `airlock_ghost_...` handle:

```bash
printf '%s' "$STRIPE_API_KEY" | airlock vault set --name stripe_live --env STRIPE_API_KEY --value-stdin --json
airlock vault list --json
```

---

## 7. Environment Variable Overrides

| Env Var | Purpose | Example |
| --- | --- | --- |
| `AIRLOCK_HOME` | Override App Support directory (`policy.json`, `audit.jsonl`, `metrics.jsonl`, `approval.sock`, `checkpoints/`) | `/custom/airlock-home` |
| `AIRLOCK_ROOT` | Workspace root fence (same as `--root`) | `/Users/you/projects/app` |
| `AIRLOCK_MAX_OUTPUT_BYTES` | Override output caps (`16384` `run` / `8800` `run_batch`, `0` disables) | `12000` |
| `AIRLOCK_NO_CACHE` | Disable the 64 MB RAM workspace cache | `1` |
| `AIRLOCK_NO_METRICS` | Disable `metrics.jsonl` recording | `1` |
| `AIRLOCK_METRICS_PATH` | Override local metrics ledger path | `/path/to/metrics.jsonl` |
| `AIRLOCK_NO_REDACT` | Disable pattern-based secret redaction (injected Ghost Secrets still scrub) | `1` |
| `AIRLOCK_DISABLE_HOOK` | Bypass `airlock hook` enforcement (or include `# allow-shell`) | `1` |
| `AIRLOCK_APPROVAL_SOCK` | Override Touch ID approval HUD Unix socket path | `/tmp/airlock-approval.sock` |
| `AIRLOCK_NO_IPC` | Disable Unix socket IPC to the approval HUD | `1` |
| `AIRLOCK_CHECKPOINTS_DIR` | Override APFS checkpoints storage directory | `/path/to/checkpoints` |
| `AIRLOCK_MCP_EVENTS_PATH` | Override proxied MCP traffic ledger path | `/path/to/mcp_events.jsonl` |
| `BRAVE_API_KEY` / `TAVILY_API_KEY` / `EXA_API_KEY` / `SEARXNG_URL` | Enable `websearch` (first configured wins) | `your-api-key` |
