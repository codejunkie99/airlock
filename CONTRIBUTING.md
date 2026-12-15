# Contributing to tokenmaxx

tokenmaxx targets Apple Silicon macOS 14+ (`aarch64-apple-darwin`) for the native SwiftUI menu bar app (`tokenmaxx.app`), macOS Kernel Seatbelt sandbox, APFS `clonefile` rewind, Keychain Ghost Secrets, and Touch ID HUD, while keeping the Rust engine cross-platform clean.

## Prerequisites

- macOS 14+ on Apple Silicon (for SwiftUI app, Seatbelt, APFS `clonefile`, Keychain, and Touch ID verification)
- Stable Rust toolchain (`rustup`, `cargo`, `clippy`)
- Xcode / Swift 5.10+ (`swift build`)

## Development Loop

```bash
cargo test --locked
cargo clippy --all-targets -- -D warnings
cargo build --release --locked
(cd macos && swift build -c release -Xswiftc -warnings-as-errors)
./target/release/airlock doctor
```

To package the full signed local bundle (`dist/tokenmaxx.app` and `dist/tokenmaxx-<version>-arm64.dmg`):

```bash
./scripts/build-mac-app.sh
```

## Guidelines

1. **Preserve the 3-tool MCP schema:** `airlock mcp` exposes strictly `run`, `run_batch`, and `session` with `0` `anyOf` and `0` `oneOf` fields (`mcp_schema_has_zero_anyof_and_keeps_three_tools` must pass). Add new utilities as shell built-ins or CLI subcommands, not new MCP tools.
2. **Preserve security boundaries:** Route built-in file operations through `ctx.resolve_path`, invalidate `workspace_cache::global()` on file mutations, preserve `validate_url_ssrf`, scrub secrets before formatting or temp spills, and keep `airlock.toml` repo policies strictly monotonic (tightening only).
3. **Never leak secrets in argv or logs:** Keychain Ghost Secret values must enter via stdin (`--value-stdin`) and must never appear in CLI arguments, audit logs, metrics, or test fixtures.
4. **Keep dependencies minimal:** Prefer pure Rust and native macOS frameworks (`AppKit`, `SwiftUI`, `Charts`, `LocalAuthentication`) over heavy external toolchains.
5. **Test edge cases:** Cover UTF-8 boundaries, symlink and `--root` fence escapes, Seatbelt profile generation, APFS checkpoint diffs and rewinds, MCP proxy policy blocking, and strict output byte caps without personal paths or real credentials.

Before opening a PR, confirm all Rust tests, Clippy with `-D warnings`, Swift release build with `-warnings-as-errors`, and doc updates (`README.md`, `AGENTS.md`, `llms.txt`) are clean.
