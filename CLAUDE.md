# CLAUDE.md

Guidance for **Claude Code** and **Claude Desktop** when using Airlock or editing this repository.

## Using Airlock MCP

- **Batch parallel checks into one `run_batch` call:** Pass top-level `cwd` + `cmds` (default `8,800 B` cap), or `jobs` DAGs via `$OUT_<id>` and `$FILE_<id>`.
- **Use zero-spawn built-ins instead of `python -c`:** `rg --counts`, `rg -N -I`, `fd -H --no-ignore -t f`, `fd -e py . | xargs wc -l | grep -v ' total$' | sort -rn`, `outline`, `slice file:A-B`, `awk`, `jq`, `sed`, `diff`, `compact`.
- **Read web docs in 2 steps:** Run `fetch <url>` for the `L...` structural map (1-hour cache), then drill in with `--query`, `--section`, `--find`, or `--lines A-B` (`< 10 ms`; `--fresh` bypasses cache).
- **Use `session`** (`start`, `read`, `write`, `kill`) for background servers, watchers, and REPLs.
- **Work with Airlock security primitives:** Use `airlock status --json` for live state, `airlock checkpoint list --json` for APFS snapshots, `airlock policy get` for active firewall rules, and Keychain Ghost Secret handles (`airlock_ghost_...`) instead of raw credentials.

## Editing This Repository

For module architecture, engineering invariants, and security boundaries, see [`AGENTS.md`](AGENTS.md) and [`SECURITY.md`](SECURITY.md). Verify changes locally with:

```bash
cargo test --locked
cargo clippy --all-targets -- -D warnings
cargo build --release --locked
(cd macos && swift build -c release -Xswiftc -warnings-as-errors)
./target/release/airlock doctor
```
