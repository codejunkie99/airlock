# tokenmaxx Benchmarks

Performance methodology, local Apple Silicon profiling, and `smart_digest` web distillation metrics for tokenmaxx.

- **Defaults:** `run` output cap `16,384 B`, `run_batch` cap `8,800 B`, proxied MCP text cap `16,384 B`.
- **Measure on your Mac:** Run `airlock doctor` (or `airlock doctor --json`) for a 1-second local report covering built-in median latency, 12x parallel burst throughput, 64 MB RAM cache behavior, native shell spawn overhead, and active filesystem (`APFS`).

---

## 1. Local Profiler & Engine Characteristics (`airlock doctor`)

tokenmaxx executes 50+ common developer commands (`rg`, `fd`, `awk`, `jq`, `sed`, `diff`, `outline`, `slice`, `fetch`, `compact`, and core POSIX tools) directly inside the long-lived Rust MCP process instead of spawning a shell for every tool call.

| Subsystem | Mechanism | Measured / Configured Target |
| --- | --- | --- |
| Built-in execution (`run`) | In-process `deno_task_shell` + Rust built-ins | Sub-millisecond median for tiny built-ins (zero fork/exec) |
| Parallel batching (`run_batch`) | Shared Tokio worker pool (up to 32 concurrent jobs) | Consolidates 6-15 checks into 1 MCP turn under `8,800 B` |
| Workspace RAM cache | 64 MB LRU cache invalidated by macOS FSEvents (`notify`) | Avoids repeated disk reads across warm searches |
| Orphan-pipe protection | Closes surviving child stdout/stderr handles after `150 ms` | Eliminates 25-60 s shell EOF hangs |
| APFS Rewind checkpoints | macOS `clonefile` copy-on-write snapshots (`SKIPPED_NAMES` pruned) | Near-instant zero-copy snapshots before mutating commands |
| Secret scrubber | Compiled Aho-Corasick + single-pass line scanner | Scrubs stdout, stderr, and MCP responses before formatting |

Run quick reproducible checks directly from Terminal:

```bash
airlock doctor
airlock doctor --json
airlock batch "rg --counts -F -e 'fn ' -e 'struct ' src" "fd -t f . src | wc -l"
airlock run "fetch --fresh https://doc.rust-lang.org/std/string/struct.String.html"
airlock checkpoint create --cwd . --cmd "benchmark snapshot" --json
```

---

## 2. Smart Web Distillation (`fetch` + `smart_digest`, `8,800 B` Cap)

The first `fetch <url>` retrieves live HTTPS using native TLS (`Security.framework` on macOS, SChannel on Windows) and caches distilled Markdown for 1 hour in `~/Library/Caches/Airlock/web/` (macOS) plus a 64-entry in-memory map. Follow-up `--query`, `--section`, `--find`, and `--lines A-B` lookups read from cache in milliseconds (`--fresh` bypasses cache).

| Target | Raw Size | Distilled Output | Compression | Cold / Warm Map | Warm `--query` | Recall |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| **4-site parallel `run_batch`** | 402.8 KB | **6,840 B** inline | **58.9x** | **488 ms** cold | **23.3 ms** | All 4 fit inline |
| **arXiv `2405.07987` (HTML)** | 132.5 KB | **8,389 B** | **15.8x** | **1.5 ms** warm | **4.6 ms** | **4/4** buried facts vs `0/4` blind head+tail |
| **Rust `std::String` docs (HTML)** | 146.8 KB | **2,488 B** | **59.0x** | **3.5 ms** warm | **9.5 ms** | Full heading map (`L5-L6058`) |
| **GitHub Releases API (JSON)** | 106.7 KB | **1,496 B** | **71.3x** | **1.5 ms** warm | n/a | Schema + indexed entries |
| **Cloudflare `llms.txt` (Markdown)** | 16.8 KB | **1,543 B** | **10.9x** | **0.7 ms** warm | n/a | Full link-hub map |

---

## 3. Reference Agent Batching Baseline

Consolidating sequential shell and web calls into one `run_batch` call cuts both tool wait time and LLM prompt replay cost. In a 22-check reference benchmark across a large Python repo (`django/django`), 60,000 log lines, an orphaned background-child pipe stall (`25 s`), and 8 live Rust doc fetches (measured on an `x86_64` workstation comparing stock per-call shells against the 3-tool MCP engine):

| Agent | Mode | Wall Time | Tool Exec | Turns / Calls | Accuracy | Notes |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| **Antigravity IDE** | Stock shell + web | 61.53 s | 38.0 s | 3 / 12 | 22/22 | Serial shell + web calls |
| **Antigravity IDE** | **tokenmaxx 3-tool MCP** | **20.90 s (`2.94x`)** | **1.0 s (`38.0x`)**\* | **2 / 1** | **22/22** | `4,120 B` inline (zero spill) |
| **Claude Code CLI** | Stock Bash + WebFetch | 39.06 s | 25.21 s | 4 / 11 | 22/22 | `$0.4292` API spend |
| **Claude Code CLI** | **tokenmaxx 3-tool MCP** | **21.32 s (`1.83x`)** | **0.75 s (`33.8x`)** | **3 / 2** | **22/22** | **`$0.2217` (`-48.3%`)** API spend |
| **Claude Desktop** | Stock shell | 31.64 s | 12.63 s | 5 / 6 | 22/22 | Multi-turn shell calls |
| **Claude Desktop** | **tokenmaxx 3-tool MCP** | **18.93 s (`1.67x`)** | **0.72 s (`17.5x`)** | **3 / 2** | **22/22** | `1` batch of `17` cmds |

*\*Antigravity logs tool durations at 1-second resolution.*

Once tool execution drops below 1 second, over 95% of remaining wall time is LLM reasoning and token streaming. Most of the API spend reduction comes from avoiding repeated prompt replay across extra turns.

---

## Caveats & Reproduction Notes

1. **Warm vs. cold cache:** Long-lived `airlock mcp` keeps a 64 MB RAM workspace cache (invalidated by FSEvents on macOS) plus the 1-hour disk web cache. One-shot `airlock run` commands start with a cold RAM cache.
2. **`xargs wc -l` batch `total` lines:** Like GNU and BSD `xargs`, tokenmaxx chunks long argument lists (`16 KB` or `4,096` args). Always filter chunk summary lines with `grep -v ' total$'` before sorting.
3. **macOS hardware profiling:** Reference end-to-end numbers above come from an `x86_64` workstation where stock shell spawning is slower than on macOS. Run `airlock doctor` in Terminal or **Vault & System > Diagnostics** in `tokenmaxx.app` for live Apple Silicon numbers.
