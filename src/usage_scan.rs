use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Share of coding-agent context growth driven by shell, search, file-read, web, and MCP tool output.
const TOOL_CONTEXT_SHARE: f64 = 0.30;
/// Fallback trim ratio when no local Airlock ledger events exist yet (75% tool-output compaction).
const DEFAULT_TRIM_RATIO: f64 = 0.75;
const LICENSE_PRICE_USD: f64 = 100.0;
const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanWindow {
    H24,
    D7,
    D30,
    All,
}

impl ScanWindow {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "24h" | "1d" | "day" => Self::H24,
            "7d" | "week" => Self::D7,
            "30d" | "month" => Self::D30,
            _ => Self::All,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::H24 => "24h",
            Self::D7 => "7d",
            Self::D30 => "30d",
            Self::All => "all",
        }
    }

    fn cutoff_unix_secs(self, now_secs: u64) -> Option<u64> {
        match self {
            Self::H24 => Some(now_secs.saturating_sub(86_400)),
            Self::D7 => Some(now_secs.saturating_sub(7 * 86_400)),
            Self::D30 => Some(now_secs.saturating_sub(30 * 86_400)),
            Self::All => None,
        }
    }

    fn max_window_days(self) -> u64 {
        match self {
            Self::H24 => 1,
            Self::D7 => 7,
            Self::D30 => 30,
            Self::All => 365,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelUsageEntry {
    pub model: String,
    pub total_tokens: u64,
    pub input_tokens: u64,
    pub cached_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub output_tokens: u64,
    pub est_spend_usd: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderUsageEntry {
    pub id: String,
    pub name: String,
    pub total_tokens: u64,
    pub input_tokens: u64,
    pub cached_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub output_tokens: u64,
    pub est_spend_usd: f64,
    pub est_airlock_saved_tokens: u64,
    pub est_airlock_saved_usd: f64,
    pub sessions: u64,
    pub models: Vec<ModelUsageEntry>,
}

/// Tool-wise coding agent usage & savings summary (zero model names exposed in UI).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceUsageEntry {
    pub id: String,
    pub name: String,
    pub sessions: u64,
    pub total_tokens: u64,
    pub input_tokens: u64,
    pub cached_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub output_tokens: u64,
    pub usage_share_pct: f64,
    pub est_spend_usd: f64,
    pub est_airlock_saved_tokens: u64,
    pub est_airlock_saved_usd: f64,
    pub usage_saved_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageScanReport {
    pub window: String,
    pub scan_ms: u64,
    pub sessions_scanned: u64,
    pub days_observed: u64,
    pub total_tokens: u64,
    pub total_input_tokens: u64,
    pub total_cached_read_tokens: u64,
    pub total_cache_write_tokens: u64,
    pub total_output_tokens: u64,
    pub est_total_spend_usd: f64,
    pub est_airlock_saved_tokens: u64,
    pub est_airlock_saved_usd: f64,
    pub airlock_already_saved_tokens: u64,
    pub airlock_already_saved_usd: f64,
    /// Percentage of total tokens that are prompt/cache context (input + cached reads + cache writes).
    pub context_share_pct: f64,
    /// Airlock's measured output compression percentage from local ledger (or conservative 75% default).
    pub measured_compression_pct: f64,
    /// Effective reduction applied to context tokens (`TOOL_CONTEXT_SHARE * measured_compression_pct`).
    pub savings_rate_pct: f64,
    /// Percentage of ALL tokens (input + cache + output) eliminated by Airlock.
    pub total_usage_saved_pct: f64,
    /// Extra coding quota / rate-limit runway unlocked (`1 / (1 - s) - 1`, in percent).
    pub quota_runway_gain_pct: f64,
    pub license_price_usd: f64,
    pub payback_multiple: f64,
    pub est_days_to_payback: Option<u64>,
    pub pricing_source: String,
    pub pricing_updated_at_ms: u64,
    #[serde(default)]
    pub unknown_models_seen: Vec<String>,
    pub providers: Vec<ProviderUsageEntry>,
    pub sources: Vec<SourceUsageEntry>,
    /// Every model's (provider, model, fresh, cache-read, cache-write) tokens. `providers` keeps
    /// only each provider's top models for display; pricing the mix needs all of them.
    #[serde(skip)]
    pub model_mix: Vec<(String, String, u64, u64, u64)>,
    /// Re-send count, context size and parallel share measured from these logs.
    #[serde(default)]
    pub savings_model: SavingsModel,
}

#[derive(Debug, Clone, Copy, Default)]
struct TokenBucket {
    input: u64,
    cached_read: u64,
    cache_write: u64,
    output: u64,
}

impl TokenBucket {
    fn total(self) -> u64 {
        self.input
            .saturating_add(self.cached_read)
            .saturating_add(self.cache_write)
            .saturating_add(self.output)
    }

    fn context_tokens(self) -> u64 {
        self.input
            .saturating_add(self.cached_read)
            .saturating_add(self.cache_write)
    }

    fn add(&mut self, other: TokenBucket) {
        self.input = self.input.saturating_add(other.input);
        self.cached_read = self.cached_read.saturating_add(other.cached_read);
        self.cache_write = self.cache_write.saturating_add(other.cache_write);
        self.output = self.output.saturating_add(other.output);
    }
}

#[derive(Debug, Clone, Copy)]
struct ModelRates {
    input_per_m: f64,
    cached_read_per_m: f64,
    cache_write_per_m: f64,
    output_per_m: f64,
}

impl ModelRates {
    fn spend_usd(self, b: TokenBucket) -> f64 {
        (b.input as f64 / 1_000_000.0) * self.input_per_m
            + (b.cached_read as f64 / 1_000_000.0) * self.cached_read_per_m
            + (b.cache_write as f64 / 1_000_000.0) * self.cache_write_per_m
            + (b.output as f64 / 1_000_000.0) * self.output_per_m
    }

    fn context_spend_usd(self, b: TokenBucket) -> f64 {
        (b.input as f64 / 1_000_000.0) * self.input_per_m
            + (b.cached_read as f64 / 1_000_000.0) * self.cached_read_per_m
            + (b.cache_write as f64 / 1_000_000.0) * self.cache_write_per_m
    }
}

#[derive(Default)]
struct AggModel {
    tokens: TokenBucket,
    spend_usd: f64,
}

#[derive(Default)]
struct AggProvider {
    tokens: TokenBucket,
    spend_usd: f64,
    context_spend_usd: f64,
    sessions: u64,
    models: BTreeMap<String, AggModel>,
}

#[derive(Default)]
struct AggSource {
    name: &'static str,
    sessions: u64,
    tokens: TokenBucket,
    spend_usd: f64,
    context_spend_usd: f64,
}

/// What the ledger needs to turn trimmed bytes and avoided requests into tokens,
/// measured from the agents' local logs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SavingsModel {
    /// Average later requests that re-send a tool result before a compaction drops it.
    pub carry: f64,
    /// Average input-side tokens (fresh + cache reads + cache writes) per request.
    pub avg_context_tokens: f64,
    /// Share of tool-calling requests that already make two or more calls at once
    /// (Claude Code logs). Batching only saves the requests the agent wouldn't have merged.
    #[serde(default)]
    pub parallel_share: f64,
    /// Requests measured.
    pub requests: u64,
}

/// A request whose context is below this share of the previous one follows a compaction:
/// what came before is no longer re-sent in full.
const COMPACTION_DROP: f64 = 0.7;

#[derive(Default)]
struct ScanAccumulator {
    providers: BTreeMap<String, AggProvider>,
    sources: BTreeMap<String, AggSource>,
    min_mtime_secs: Option<u64>,
    max_mtime_secs: Option<u64>,
    unknown_models: BTreeSet<String>,
    seq_requests: u64,
    seq_context_tokens: f64,
    carry_weighted: f64,
    tool_requests: u64,
    multi_tool_requests: u64,
    /// tokenmaxx's own tool results: how many, the later requests that re-sent them,
    /// and the context of the request that called them.
    own_results: u64,
    own_carry: f64,
    own_context: f64,
}

/// For each request, the index one past the last request before the next compaction.
fn stretch_ends(contexts: &[u64]) -> Vec<usize> {
    let mut ends = vec![contexts.len(); contexts.len()];
    let mut start = 0;
    for i in 1..contexts.len() {
        if (contexts[i] as f64) < COMPACTION_DROP * contexts[i - 1] as f64 {
            ends[start..i].fill(i);
            start = i;
        }
    }
    ends
}

/// tokenmaxx registers its MCP server as `airlock`.
fn is_own_tool(name: &str) -> bool {
    name.starts_with("mcp__airlock__")
}

impl ScanAccumulator {
    /// Adds one session's input-side context size per request, in order.
    fn record_request_sequence(&mut self, contexts: &[u64]) {
        let mut seg = 0u64;
        let flush = |len: u64, acc: &mut f64| *acc += (len * len.saturating_sub(1)) as f64 / 2.0;
        for (i, &c) in contexts.iter().enumerate() {
            if i > 0 && (c as f64) < COMPACTION_DROP * contexts[i - 1] as f64 {
                flush(seg, &mut self.carry_weighted);
                seg = 0;
            }
            seg += 1;
            self.seq_context_tokens += c as f64;
        }
        flush(seg, &mut self.carry_weighted);
        self.seq_requests += contexts.len() as u64;
    }

    fn savings_model(&self) -> SavingsModel {
        if self.seq_requests == 0 {
            return SavingsModel::default();
        }
        let n = self.seq_requests as f64;
        SavingsModel {
            // Results land uniformly through a stretch of L requests and are re-sent
            // (L - 1) / 2 more times on average; longer stretches hold more results.
            // Prefer what tokenmaxx's own results actually did: a fixed share of
            // requests re-sends far less than the average request position implies.
            carry: if self.own_results > 0 {
                round1(self.own_carry / self.own_results as f64)
            } else {
                round1(self.carry_weighted / n)
            },
            avg_context_tokens: if self.own_results > 0 {
                (self.own_context / self.own_results as f64).round()
            } else {
                (self.seq_context_tokens / n).round()
            },
            parallel_share: if self.tool_requests > 0 {
                round4(self.multi_tool_requests as f64 / self.tool_requests as f64)
            } else {
                0.0
            },
            requests: self.seq_requests,
        }
    }

    fn note_timestamp_secs(&mut self, secs: u64) {
        if secs == 0 {
            return;
        }
        self.min_mtime_secs = Some(self.min_mtime_secs.map_or(secs, |m| m.min(secs)));
        self.max_mtime_secs = Some(self.max_mtime_secs.map_or(secs, |m| m.max(secs)));
    }

    fn note_mtime(&mut self, path: &Path) {
        if let Some(secs) = file_mtime_secs(path) {
            self.note_timestamp_secs(secs);
        }
    }

    fn record_usage(
        &mut self,
        source_id: &str,
        source_name: &'static str,
        provider_hint: Option<&str>,
        raw_model: &str,
        bucket: TokenBucket,
    ) {
        if bucket.total() == 0 {
            return;
        }
        let clean_model = normalize_model_name(raw_model);
        if clean_model == "<synthetic>" {
            return;
        }
        let provider_id = classify_provider(&clean_model, provider_hint);
        let (rates, matched_catalog) = rates_for_model(&clean_model, provider_id);
        if !matched_catalog && clean_model != "unknown" {
            self.unknown_models.insert(clean_model.clone());
        }
        let spend = rates.spend_usd(bucket);
        let ctx_spend = rates.context_spend_usd(bucket);

        let prov = self.providers.entry(provider_id.to_string()).or_default();
        prov.tokens.add(bucket);
        prov.spend_usd += spend;
        prov.context_spend_usd += ctx_spend;

        let mdl = prov.models.entry(clean_model).or_default();
        mdl.tokens.add(bucket);
        mdl.spend_usd += spend;

        let src = self
            .sources
            .entry(source_id.to_string())
            .or_insert_with(|| AggSource {
                name: source_name,
                ..Default::default()
            });
        src.tokens.add(bucket);
        src.spend_usd += spend;
        src.context_spend_usd += ctx_spend;
    }

    fn record_session(&mut self, source_id: &str, source_name: &'static str, provider_ids: &[&str]) {
        let src = self
            .sources
            .entry(source_id.to_string())
            .or_insert_with(|| AggSource {
                name: source_name,
                ..Default::default()
            });
        src.sessions = src.sessions.saturating_add(1);
        for pid in provider_ids {
            let prov = self.providers.entry((*pid).to_string()).or_default();
            prov.sessions = prov.sessions.saturating_add(1);
        }
    }
}

fn file_mtime_secs(path: &Path) -> Option<u64> {
    fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

fn file_passes_cutoff(path: &Path, cutoff_secs: Option<u64>) -> bool {
    let Some(cutoff) = cutoff_secs else {
        return true;
    };
    file_mtime_secs(path).is_some_and(|m| m >= cutoff)
}

fn normalize_model_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "unknown".to_string();
    }
    trimmed.to_string()
}

fn classify_provider(model: &str, hint: Option<&str>) -> &'static str {
    let m = model.to_ascii_lowercase();
    if m.contains("claude")
        || m.contains("sonnet")
        || m.contains("opus")
        || m.contains("haiku")
        || m.contains("fable")
        || m.contains("mythos")
    {
        return "anthropic";
    }
    if m.contains("gemini") || m.contains("gemma") {
        return "google";
    }
    if m.contains("gpt")
        || m.contains("codex")
        || m.starts_with("o1")
        || m.starts_with("o3")
        || m.starts_with("o4")
        || m.contains("chatgpt")
    {
        return "openai";
    }
    if let Some(h) = hint {
        let hl = h.to_ascii_lowercase();
        if hl.contains("anthropic") || hl.contains("claude") {
            return "anthropic";
        }
        if hl.contains("google") || hl.contains("gemini") || hl.contains("antigravity") {
            return "google";
        }
        if hl.contains("openai") || hl.contains("codex") {
            return "openai";
        }
    }
    "other"
}

fn provider_display_name(id: &str) -> &'static str {
    match id {
        "anthropic" => "Anthropic",
        "google" => "Google",
        "openai" => "OpenAI",
        _ => "Open-Weight",
    }
}

fn rates_for_model(model: &str, provider_id: &str) -> (ModelRates, bool) {
    let (dyn_rates, matched) = crate::pricing::lookup_model_rates(model, provider_id);
    (
        ModelRates {
            input_per_m: dyn_rates.input_per_m,
            cached_read_per_m: dyn_rates.cached_read_per_m,
            cache_write_per_m: dyn_rates.cache_write_per_m,
            output_per_m: dyn_rates.output_per_m,
        },
        matched,
    )
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn collect_jsonl_files(root: &Path, max_depth: usize, out: &mut Vec<PathBuf>) {
    if max_depth == 0 || !root.exists() {
        return;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if let Ok(ft) = entry.file_type() {
            if ft.is_dir() {
                collect_jsonl_files(&path, max_depth - 1, out);
            } else if ft.is_file() && path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                out.push(path);
            }
        }
    }
}

fn scan_claude_code_file(path: &Path, cutoff_secs: Option<u64>, acc: &mut ScanAccumulator) {
    if !file_passes_cutoff(path, cutoff_secs) {
        return;
    }
    let Ok(file) = File::open(path) else { return };
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut line = String::new();
    let mut per_message: HashMap<String, (String, TokenBucket)> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut tool_calls: HashMap<String, u32> = HashMap::new();
    let mut own_calls: HashMap<String, u32> = HashMap::new();
    let mut anon_counter: u64 = 0;

    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(n) if n > MAX_LINE_BYTES => continue,
            Ok(_) => {}
            Err(_) => break,
        }
        if memchr::memmem::find(line.as_bytes(), b"\"usage\"").is_none() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(msg) = v.get("message").and_then(Value::as_object) else {
            continue;
        };
        let Some(u) = msg.get("usage").and_then(Value::as_object) else {
            continue;
        };
        let model = msg
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or("claude-sonnet")
            .to_string();
        if model == "<synthetic>" {
            continue;
        }
        let bucket = TokenBucket {
            input: u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0),
            cached_read: u
                .get("cache_read_input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            cache_write: u
                .get("cache_creation_input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            output: u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
        };
        if bucket.total() == 0 {
            continue;
        }
        let key = match msg.get("id").and_then(Value::as_str) {
            Some(id) if !id.is_empty() => id.to_string(),
            _ => {
                anon_counter += 1;
                format!("anon_{anon_counter}")
            }
        };
        let tool_names: Vec<&str> = msg
            .get("content")
            .and_then(Value::as_array)
            .map(|c| {
                c.iter()
                    .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"))
                    .map(|b| b.get("name").and_then(Value::as_str).unwrap_or(""))
                    .collect()
            })
            .unwrap_or_default();
        if !tool_names.is_empty() {
            *tool_calls.entry(key.clone()).or_default() += tool_names.len() as u32;
            let own = tool_names.iter().filter(|n| is_own_tool(n)).count() as u32;
            if own > 0 {
                *own_calls.entry(key.clone()).or_default() += own;
            }
        }
        if !per_message.contains_key(&key) {
            order.push(key.clone());
        }
        per_message
            .entry(key)
            .and_modify(|existing| {
                if bucket.total() >= existing.1.total() {
                    *existing = (model.clone(), bucket);
                }
            })
            .or_insert((model, bucket));
    }

    if !per_message.is_empty() {
        acc.note_mtime(path);
        let contexts: Vec<u64> = order
            .iter()
            .filter_map(|k| per_message.get(k))
            .map(|(_, b)| b.input + b.cached_read + b.cache_write)
            .collect();
        acc.record_request_sequence(&contexts);
        let ends = stretch_ends(&contexts);
        for (i, k) in order.iter().enumerate() {
            if let Some(&n) = own_calls.get(k) {
                // Its result goes out with request i + 1 and every later one in the stretch.
                acc.own_results += u64::from(n);
                acc.own_carry += f64::from(n) * ends[i].saturating_sub(i + 1) as f64;
                acc.own_context += f64::from(n) * contexts[i] as f64;
            }
        }
        acc.tool_requests += tool_calls.len() as u64;
        acc.multi_tool_requests += tool_calls.values().filter(|&&n| n > 1).count() as u64;
        let mut seen_providers: Vec<&str> = Vec::new();
        for (_, (model, bucket)) in per_message {
            let pid = classify_provider(&model, Some("anthropic"));
            if !seen_providers.contains(&pid) {
                seen_providers.push(pid);
            }
            acc.record_usage("claude-code", "Claude Code", Some("anthropic"), &model, bucket);
        }
        acc.record_session("claude-code", "Claude Code", &seen_providers);
    }
}

fn scan_codex_file(path: &Path, cutoff_secs: Option<u64>, acc: &mut ScanAccumulator) {
    if !file_passes_cutoff(path, cutoff_secs) {
        return;
    }
    let Ok(file) = File::open(path) else { return };
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut line = String::new();
    let mut session_model = String::from("codex");
    let mut last_usage: Option<TokenBucket> = None;
    let mut contexts: Vec<u64> = Vec::new();

    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(n) if n > MAX_LINE_BYTES => continue,
            Ok(_) => {}
            Err(_) => break,
        }
        let bytes = line.as_bytes();
        let has_usage = memchr::memmem::find(bytes, b"total_token_usage").is_some();
        let has_model = session_model == "codex" && memchr::memmem::find(bytes, b"\"model\"").is_some();
        if !has_usage && !has_model {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if has_model {
            if let Some(m) = v
                .get("payload")
                .and_then(|p| p.get("model"))
                .and_then(Value::as_str)
            {
                if !m.trim().is_empty() {
                    session_model = m.trim().to_string();
                }
            }
        }
        if has_usage {
            if let Some(input) = v
                .get("payload")
                .and_then(|p| p.get("info"))
                .and_then(|i| i.get("last_token_usage"))
                .and_then(|u| u.get("input_tokens"))
                .and_then(Value::as_u64)
                .filter(|&n| n > 0)
            {
                contexts.push(input);
            }
            if let Some(u) = v
                .get("payload")
                .and_then(|p| p.get("info"))
                .and_then(|i| i.get("total_token_usage"))
                .and_then(Value::as_object)
            {
                let raw_input = u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
                let cached = u
                    .get("cached_input_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let cache_write = u
                    .get("cache_write_input_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let output = u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
                let uncached_input = raw_input.saturating_sub(cached);
                let bucket = TokenBucket {
                    input: uncached_input,
                    cached_read: cached,
                    cache_write,
                    output,
                };
                if bucket.total() > 0 {
                    last_usage = Some(bucket);
                }
            }
        }
    }

    acc.record_request_sequence(&contexts);
    if let Some(bucket) = last_usage {
        acc.note_mtime(path);
        let pid = classify_provider(&session_model, Some("openai"));
        acc.record_usage("codex", "Codex", Some("openai"), &session_model, bucket);
        acc.record_session("codex", "Codex", &[pid]);
    }
}

fn scan_antigravity_file(path: &Path, cutoff_secs: Option<u64>, acc: &mut ScanAccumulator) {
    if !file_passes_cutoff(path, cutoff_secs) {
        return;
    }
    let Ok(file) = File::open(path) else { return };
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut line = String::new();
    let mut seen_providers: Vec<&str> = Vec::new();
    let mut any_usage = false;
    let mut contexts: Vec<u64> = Vec::new();

    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(n) if n > MAX_LINE_BYTES => continue,
            Ok(_) => {}
            Err(_) => break,
        }
        if memchr::memmem::find(line.as_bytes(), b"\"input_tokens\"").is_none() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let input = v.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
        let cache_read = v
            .get("cache_read_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let output = v.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
        let bucket = TokenBucket {
            input,
            cached_read: cache_read,
            cache_write: 0,
            output,
        };
        if bucket.total() == 0 {
            continue;
        }
        contexts.push(input + cache_read);
        let model = v
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or("gemini-pro");
        let pid = classify_provider(model, Some("google"));
        if !seen_providers.contains(&pid) {
            seen_providers.push(pid);
        }
        acc.record_usage("antigravity", "Antigravity", Some("google"), model, bucket);
        any_usage = true;
    }

    acc.record_request_sequence(&contexts);
    if any_usage {
        acc.note_mtime(path);
        acc.record_session("antigravity", "Antigravity", &seen_providers);
    }
}

fn scan_opencode_db(db_path: &Path, cutoff_secs: Option<u64>, acc: &mut ScanAccumulator) {
    if !db_path.is_file() {
        return;
    }
    let uri = format!("file:{}?mode=ro", db_path.display());
    let query = match cutoff_secs {
        Some(secs) => {
            let cutoff_ms = secs.saturating_mul(1000);
            format!(
                "SELECT session_id || char(9) || time_created || char(9) || data FROM message WHERE time_created >= {cutoff_ms} AND data LIKE '%tokens%';"
            )
        }
        None => "SELECT session_id || char(9) || time_created || char(9) || data FROM message WHERE data LIKE '%tokens%';".to_string(),
    };
    let Ok(out) = Command::new("sqlite3")
        .arg("-readonly")
        .arg(&uri)
        .arg(&query)
        .output()
    else {
        return;
    };
    if !out.status.success() || out.stdout.is_empty() {
        return;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut session_providers: HashMap<String, Vec<&str>> = HashMap::new();
    let mut any_usage = false;

    for row in text.lines() {
        let mut parts = row.splitn(3, '\t');
        let (Some(sid), Some(ts_str), Some(json_str)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(json_str) else {
            continue;
        };
        let Some(t) = v.get("tokens").and_then(Value::as_object) else {
            continue;
        };
        let input = t.get("input").and_then(Value::as_u64).unwrap_or(0);
        let output = t
            .get("output")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .saturating_add(t.get("reasoning").and_then(Value::as_u64).unwrap_or(0));
        let cache = t.get("cache").and_then(Value::as_object);
        let cache_read = cache
            .and_then(|c| c.get("read"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let cache_write = cache
            .and_then(|c| c.get("write"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let bucket = TokenBucket {
            input,
            cached_read: cache_read,
            cache_write,
            output,
        };
        if bucket.total() == 0 {
            continue;
        }
        if let Ok(ts_ms) = ts_str.trim().parse::<u64>() {
            acc.note_timestamp_secs(ts_ms / 1000);
        }
        let model = v.get("modelID").and_then(Value::as_str).unwrap_or("opencode");
        let prov_hint = v.get("providerID").and_then(Value::as_str);
        let pid = classify_provider(model, prov_hint);
        acc.record_usage("opencode", "OpenCode", prov_hint, model, bucket);
        let entry = session_providers.entry(sid.to_string()).or_default();
        if !entry.contains(&pid) {
            entry.push(pid);
        }
        any_usage = true;
    }

    if any_usage {
        for (_, pids) in session_providers {
            acc.record_session("opencode", "OpenCode", &pids);
        }
    }
}

pub fn scan_local_usage(window_raw: &str) -> UsageScanReport {
    let started = Instant::now();
    let window = ScanWindow::parse(window_raw);
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let cutoff_secs = window.cutoff_unix_secs(now_secs);
    let mut acc = ScanAccumulator::default();

    if let Some(home) = home_dir() {
        let mut cc_files = Vec::new();
        collect_jsonl_files(&home.join(".claude").join("projects"), 4, &mut cc_files);
        for p in &cc_files {
            scan_claude_code_file(p, cutoff_secs, &mut acc);
        }

        let mut cx_files = Vec::new();
        collect_jsonl_files(&home.join(".codex").join("sessions"), 5, &mut cx_files);
        for p in &cx_files {
            scan_codex_file(p, cutoff_secs, &mut acc);
        }

        let brain_root = home.join(".gemini").join("antigravity").join("brain");
        if let Ok(entries) = fs::read_dir(&brain_root) {
            for entry in entries.flatten() {
                let transcript = entry
                    .path()
                    .join(".system_generated")
                    .join("logs")
                    .join("transcript.jsonl");
                if transcript.is_file() {
                    scan_antigravity_file(&transcript, cutoff_secs, &mut acc);
                }
            }
        }

        let opencode_db = home
            .join(".local")
            .join("share")
            .join("opencode")
            .join("opencode.db");
        scan_opencode_db(&opencode_db, cutoff_secs, &mut acc);
    }

    finalize_report(acc, window, started.elapsed().as_millis() as u64)
}

fn finalize_report(acc: ScanAccumulator, window: ScanWindow, scan_ms: u64) -> UsageScanReport {
    let savings_model = acc.savings_model();
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    // Measure Airlock's real observed compression ratio from the local ledger when available.
    let ledger_window = match window {
        ScanWindow::H24 => crate::metrics::TimeWindow::H24,
        ScanWindow::D7 => crate::metrics::TimeWindow::D7,
        ScanWindow::D30 | ScanWindow::All => crate::metrics::TimeWindow::All,
    };
    let ledger_events = crate::metrics::read_events_from_path(&crate::metrics::metrics_path());
    let ledger_snap = crate::metrics::aggregate(
        &ledger_events,
        ledger_window,
        None,
        None,
        Vec::new(),
        crate::metrics::now_unix_ms(),
    );
    let airlock_already_saved_tokens = ledger_snap.totals.est_tokens_saved;
    let airlock_already_saved_usd = round2(ledger_snap.totals.est_usd_saved);

    let ledger_total_b = ledger_snap
        .totals
        .bytes_saved
        .saturating_add(ledger_snap.totals.sent_b);
    let measured_trim_ratio = if ledger_total_b >= 64 * 1024 {
        // bytes_saved is already capped at what the agent's own shell would have passed on.
        (ledger_snap.totals.bytes_saved as f64 / ledger_total_b as f64).clamp(0.0, 1.0)
    } else {
        DEFAULT_TRIM_RATIO
    };
    // No floor or ceiling: the projection follows what the ledger measured.
    let context_savings_ratio = (TOOL_CONTEXT_SHARE * measured_trim_ratio).clamp(0.0, 0.9);

    let days_observed = match (acc.min_mtime_secs, acc.max_mtime_secs) {
        (Some(min_s), Some(max_s)) => {
            let span_secs = max_s.max(now_secs).saturating_sub(min_s);
            let days = (span_secs as f64 / 86_400.0).ceil() as u64;
            days.clamp(1, window.max_window_days())
        }
        _ => window.max_window_days().min(1),
    };

    let mut total_bucket = TokenBucket::default();
    let mut est_total_spend_usd = 0.0;
    let mut est_airlock_saved_tokens: u64 = 0;
    let mut est_airlock_saved_usd = 0.0;

    let mut model_mix = Vec::new();
    let mut providers: Vec<ProviderUsageEntry> = acc
        .providers
        .into_iter()
        .map(|(id, p)| {
            total_bucket.add(p.tokens);
            est_total_spend_usd += p.spend_usd;
            let saved_tokens =
                ((p.tokens.context_tokens() as f64) * context_savings_ratio).round() as u64;
            let saved_usd = p.context_spend_usd * context_savings_ratio;
            est_airlock_saved_tokens = est_airlock_saved_tokens.saturating_add(saved_tokens);
            est_airlock_saved_usd += saved_usd;

            let mut models: Vec<ModelUsageEntry> = p
                .models
                .into_iter()
                .map(|(m, am)| ModelUsageEntry {
                    model: m,
                    total_tokens: am.tokens.total(),
                    input_tokens: am.tokens.input,
                    cached_read_tokens: am.tokens.cached_read,
                    cache_write_tokens: am.tokens.cache_write,
                    output_tokens: am.tokens.output,
                    est_spend_usd: round2(am.spend_usd),
                })
                .collect();
            models.sort_by_key(|item| std::cmp::Reverse(item.total_tokens));
            model_mix.extend(models.iter().map(|m| {
                (id.clone(), m.model.clone(), m.input_tokens, m.cached_read_tokens, m.cache_write_tokens)
            }));
            models.truncate(4);

            ProviderUsageEntry {
                name: provider_display_name(&id).to_string(),
                id,
                total_tokens: p.tokens.total(),
                input_tokens: p.tokens.input,
                cached_read_tokens: p.tokens.cached_read,
                cache_write_tokens: p.tokens.cache_write,
                output_tokens: p.tokens.output,
                est_spend_usd: round2(p.spend_usd),
                est_airlock_saved_tokens: saved_tokens,
                est_airlock_saved_usd: round2(saved_usd),
                sessions: p.sessions,
                models,
            }
        })
        .collect();
    providers.sort_by_key(|item| std::cmp::Reverse(item.total_tokens));

    let grand_total_tokens = total_bucket.total();
    let mut sessions_scanned: u64 = 0;
    let mut sources: Vec<SourceUsageEntry> = acc
        .sources
        .into_iter()
        .map(|(id, s)| {
            sessions_scanned = sessions_scanned.saturating_add(s.sessions);
            let s_total = s.tokens.total();
            let s_saved_tokens =
                ((s.tokens.context_tokens() as f64) * context_savings_ratio).round() as u64;
            let s_saved_usd = s.context_spend_usd * context_savings_ratio;
            let usage_share_pct = if grand_total_tokens > 0 {
                round1((s_total as f64 / grand_total_tokens as f64) * 100.0)
            } else {
                0.0
            };
            let usage_saved_pct = if s_total > 0 {
                round1((s_saved_tokens as f64 / s_total as f64) * 100.0)
            } else {
                0.0
            };
            SourceUsageEntry {
                id,
                name: s.name.to_string(),
                sessions: s.sessions,
                total_tokens: s_total,
                input_tokens: s.tokens.input,
                cached_read_tokens: s.tokens.cached_read,
                cache_write_tokens: s.tokens.cache_write,
                output_tokens: s.tokens.output,
                usage_share_pct,
                est_spend_usd: round2(s.spend_usd),
                est_airlock_saved_tokens: s_saved_tokens,
                est_airlock_saved_usd: round2(s_saved_usd),
                usage_saved_pct,
            }
        })
        .collect();
    sources.sort_by_key(|item| std::cmp::Reverse(item.total_tokens));

    let context_share_pct = if grand_total_tokens > 0 {
        round1((total_bucket.context_tokens() as f64 / grand_total_tokens as f64) * 100.0)
    } else {
        0.0
    };
    let total_usage_saved_ratio = if grand_total_tokens > 0 {
        (est_airlock_saved_tokens as f64 / grand_total_tokens as f64).clamp(0.0, 0.95)
    } else {
        0.0
    };
    let total_usage_saved_pct = round1(total_usage_saved_ratio * 100.0);
    let quota_runway_gain_pct = if total_usage_saved_ratio > 0.0 {
        round1(((1.0 / (1.0 - total_usage_saved_ratio)) - 1.0) * 100.0)
    } else {
        0.0
    };

    let payback_multiple = round2(est_airlock_saved_usd / LICENSE_PRICE_USD);
    let est_days_to_payback = if est_airlock_saved_usd >= 0.50 {
        let daily_saved = est_airlock_saved_usd / (days_observed.max(1) as f64);
        if daily_saved > 0.01 {
            Some(((LICENSE_PRICE_USD / daily_saved).ceil() as u64).clamp(1, 365))
        } else {
            None
        }
    } else {
        None
    };

    let pricing_meta = crate::pricing::load_catalog();
    let unknown_models_seen: Vec<String> = acc.unknown_models.into_iter().take(12).collect();

    UsageScanReport {
        window: window.as_str().to_string(),
        scan_ms,
        sessions_scanned,
        days_observed,
        total_tokens: grand_total_tokens,
        total_input_tokens: total_bucket.input,
        total_cached_read_tokens: total_bucket.cached_read,
        total_cache_write_tokens: total_bucket.cache_write,
        total_output_tokens: total_bucket.output,
        est_total_spend_usd: round2(est_total_spend_usd),
        est_airlock_saved_tokens,
        est_airlock_saved_usd: round2(est_airlock_saved_usd),
        airlock_already_saved_tokens,
        airlock_already_saved_usd,
        context_share_pct,
        measured_compression_pct: round1(measured_trim_ratio * 100.0),
        savings_rate_pct: round1(context_savings_ratio * 100.0),
        total_usage_saved_pct,
        quota_runway_gain_pct,
        license_price_usd: LICENSE_PRICE_USD,
        payback_multiple,
        est_days_to_payback,
        pricing_source: pricing_meta.source,
        pricing_updated_at_ms: pricing_meta.updated_at_ms,
        unknown_models_seen,
        providers,
        model_mix,
        sources,
        savings_model,
    }
}

fn round4(val: f64) -> f64 {
    (val * 10_000.0).round() / 10_000.0
}

fn round1(val: f64) -> f64 {
    (val * 10.0).round() / 10.0
}

fn round2(val: f64) -> f64 {
    (val * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_sequences_measure_resends_up_to_each_compaction() {
        let mut acc = ScanAccumulator::default();
        // 5 requests, a compaction (100k -> 30k), then 3 more: stretches of 5 and 3.
        acc.record_request_sequence(&[20_000, 40_000, 60_000, 80_000, 100_000, 30_000, 50_000, 70_000]);
        let m = acc.savings_model();
        assert_eq!(m.requests, 8);
        // (5*4/2 + 3*2/2) / 8 = 13 / 8
        assert_eq!(m.carry, 1.6);
        assert_eq!(m.avg_context_tokens, 56_250.0);
        assert_eq!(SavingsModel::default(), ScanAccumulator::default().savings_model());
        assert_eq!(stretch_ends(&[20_000, 40_000, 60_000, 80_000, 100_000, 30_000, 50_000, 70_000]), vec![5, 5, 5, 5, 5, 8, 8, 8]);
    }

    #[test]
    fn own_results_set_the_carry_from_where_they_actually_landed() {
        let dir = std::env::temp_dir().join(format!("airlock-carry-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.jsonl");
        let line = |id: &str, ctx: u64, tool: Option<&str>| {
            let content = tool.map_or(String::from("[]"), |t| format!(r#"[{{"type":"tool_use","id":"t{id}","name":"{t}"}}]"#));
            format!(r#"{{"type":"assistant","message":{{"id":"{id}","model":"claude-opus-5-5","content":{content},"usage":{{"input_tokens":{ctx},"output_tokens":5}}}}}}"#)
        };
        // A tokenmaxx call at request 2 of 6, then 3 more requests re-send it; a compaction
        // at request 5 drops it, so it rides along 3 times. Bash calls don't count.
        let lines = [
            line("a", 10_000, Some("Bash")),
            line("b", 20_000, Some("mcp__airlock__run")),
            line("c", 30_000, None),
            line("d", 40_000, Some("Bash")),
            line("e", 50_000, None),
            line("f", 5_000, None),
        ];
        std::fs::write(&path, lines.join("\n")).unwrap();
        let mut acc = ScanAccumulator::default();
        scan_claude_code_file(&path, None, &mut acc);
        let m = acc.savings_model();
        assert_eq!(m.carry, 3.0);
        assert_eq!(m.avg_context_tokens, 20_000.0);
        assert_eq!(m.requests, 6);
        let _ = std::fs::remove_dir_all(&dir);
    }
    use std::io::Write;

    #[test]
    fn claude_code_deduplicates_streaming_chunks_and_skips_synthetic() {
        let dir = std::env::temp_dir().join("airlock_usage_scan_cc_test");
        let _ = fs::create_dir_all(&dir);
        let file_path = dir.join("sess.jsonl");
        let mut f = File::create(&file_path).unwrap();
        writeln!(
            f,
            r#"{{"message":{{"id":"msg_1","model":"claude-sonnet-4","usage":{{"input_tokens":100,"cache_read_input_tokens":1000,"cache_creation_input_tokens":500,"output_tokens":50}}}}}}"#
        )
        .unwrap();
        writeln!(
            f,
            r#"{{"message":{{"id":"msg_1","model":"claude-sonnet-4","usage":{{"input_tokens":100,"cache_read_input_tokens":1000,"cache_creation_input_tokens":500,"output_tokens":200}}}}}}"#
        )
        .unwrap();
        writeln!(
            f,
            r#"{{"message":{{"id":"msg_2","model":"<synthetic>","usage":{{"input_tokens":999999,"output_tokens":999}}}}}}"#
        )
        .unwrap();
        writeln!(f, "not valid json").unwrap();

        let mut acc = ScanAccumulator::default();
        scan_claude_code_file(&file_path, None, &mut acc);
        let _ = fs::remove_file(&file_path);

        let prov = acc.providers.get("anthropic").unwrap();
        assert_eq!(prov.tokens.input, 100);
        assert_eq!(prov.tokens.cached_read, 1000);
        assert_eq!(prov.tokens.cache_write, 500);
        assert_eq!(prov.tokens.output, 200);
        assert_eq!(prov.sessions, 1);
    }

    #[test]
    fn codex_takes_last_cumulative_total_and_subtracts_cached_input() {
        let dir = std::env::temp_dir().join("airlock_usage_scan_cx_test");
        let _ = fs::create_dir_all(&dir);
        let file_path = dir.join("cx.jsonl");
        let mut f = File::create(&file_path).unwrap();
        writeln!(f, r#"{{"payload":{{"model":"gpt-5-codex"}}}}"#).unwrap();
        writeln!(
            f,
            r#"{{"type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":10000,"cached_input_tokens":6000,"output_tokens":100}}}}}}}}"#
        )
        .unwrap();
        writeln!(
            f,
            r#"{{"type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":25000,"cached_input_tokens":20000,"output_tokens":500}}}}}}}}"#
        )
        .unwrap();

        let mut acc = ScanAccumulator::default();
        scan_codex_file(&file_path, None, &mut acc);
        let _ = fs::remove_file(&file_path);

        let prov = acc.providers.get("openai").unwrap();
        assert_eq!(prov.tokens.input, 5000);
        assert_eq!(prov.tokens.cached_read, 20000);
        assert_eq!(prov.tokens.output, 500);
        assert_eq!(prov.tokens.total(), 25500);
    }

    #[test]
    fn usage_share_and_quota_runway_math_are_consistent() {
        let mut acc = ScanAccumulator::default();
        acc.record_usage(
            "claude-code",
            "Claude Code",
            Some("anthropic"),
            "claude-sonnet",
            TokenBucket {
                input: 750_000,
                cached_read: 0,
                cache_write: 0,
                output: 50_000,
            },
        );
        acc.record_usage(
            "codex",
            "Codex",
            Some("openai"),
            "codex",
            TokenBucket {
                input: 200_000,
                cached_read: 0,
                cache_write: 0,
                output: 0,
            },
        );
        let rep = finalize_report(acc, ScanWindow::D7, 5);
        assert_eq!(rep.window, "7d");
        assert_eq!(rep.sources.len(), 2);
        assert!((rep.sources[0].usage_share_pct - 80.0).abs() < 0.2);
        assert!((rep.sources[1].usage_share_pct - 20.0).abs() < 0.2);
        assert!((rep.context_share_pct - 95.0).abs() < 0.2);
        // quota_runway_gain_pct must satisfy 1/(1 - s) - 1
        let s = rep.total_usage_saved_pct / 100.0;
        let expected_runway = ((1.0 / (1.0 - s)) - 1.0) * 100.0;
        assert!((rep.quota_runway_gain_pct - expected_runway).abs() < 0.5);
    }

    #[test]
    fn model_mix_keeps_every_model_the_display_list_drops() {
        let mut acc = ScanAccumulator::default();
        for i in 0..6u64 {
            let model = format!("claude-model-{i}");
            acc.record_usage(
                "claude-code",
                "Claude Code",
                Some("anthropic"),
                &model,
                TokenBucket { input: 1_000 * (i + 1), cached_read: 10, cache_write: 1, output: 5 },
            );
        }
        let rep = finalize_report(acc, ScanWindow::D30, 1);
        assert_eq!(rep.providers[0].models.len(), 4);
        assert_eq!(rep.model_mix.len(), 6);
        let fresh: u64 = rep.model_mix.iter().map(|r| r.2).sum();
        assert_eq!(fresh, rep.providers[0].input_tokens);
    }
}
