use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Conservative share of input + cached context tokens eliminated by Airlock's
/// built-in zero-spawn search tools, head+tail spill caps, and output compaction.
/// Output tokens are never discounted (0% reduction).
const CONTEXT_SAVINGS_RATIO: f64 = 0.22;
const LICENSE_PRICE_USD: f64 = 100.0;
const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceUsageEntry {
    pub id: String,
    pub name: String,
    pub sessions: u64,
    pub total_tokens: u64,
    pub est_spend_usd: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageScanReport {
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
    pub savings_rate_pct: f64,
    pub license_price_usd: f64,
    pub payback_multiple: f64,
    pub est_days_to_payback: Option<u64>,
    pub providers: Vec<ProviderUsageEntry>,
    pub sources: Vec<SourceUsageEntry>,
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
    context_spend_usd: f64,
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
    total_tokens: u64,
    spend_usd: f64,
}

#[derive(Default)]
struct ScanAccumulator {
    providers: BTreeMap<String, AggProvider>,
    sources: BTreeMap<String, AggSource>,
    min_mtime_secs: Option<u64>,
    max_mtime_secs: Option<u64>,
}

impl ScanAccumulator {
    fn note_mtime(&mut self, path: &Path) {
        if let Ok(meta) = fs::metadata(path) {
            if let Ok(modified) = meta.modified() {
                if let Ok(dur) = modified.duration_since(UNIX_EPOCH) {
                    let secs = dur.as_secs();
                    self.min_mtime_secs = Some(self.min_mtime_secs.map_or(secs, |m| m.min(secs)));
                    self.max_mtime_secs = Some(self.max_mtime_secs.map_or(secs, |m| m.max(secs)));
                }
            }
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
        let rates = rates_for_model(&clean_model, provider_id);
        let spend = rates.spend_usd(bucket);
        let ctx_spend = rates.context_spend_usd(bucket);

        let prov = self.providers.entry(provider_id.to_string()).or_default();
        prov.tokens.add(bucket);
        prov.spend_usd += spend;
        prov.context_spend_usd += ctx_spend;

        let mdl = prov.models.entry(clean_model).or_default();
        mdl.tokens.add(bucket);
        mdl.spend_usd += spend;
        mdl.context_spend_usd += ctx_spend;

        let src = self.sources.entry(source_id.to_string()).or_insert_with(|| AggSource {
            name: source_name,
            ..Default::default()
        });
        src.total_tokens = src.total_tokens.saturating_add(bucket.total());
        src.spend_usd += spend;
    }

    fn record_session(&mut self, source_id: &str, source_name: &'static str, provider_ids: &[&str]) {
        let src = self.sources.entry(source_id.to_string()).or_insert_with(|| AggSource {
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

fn rates_for_model(model: &str, provider_id: &str) -> ModelRates {
    let m = model.to_ascii_lowercase();
    match provider_id {
        "anthropic" => {
            if m.contains("haiku") {
                ModelRates {
                    input_per_m: 0.80,
                    cached_read_per_m: 0.08,
                    cache_write_per_m: 1.00,
                    output_per_m: 4.00,
                }
            } else if m.contains("opus-3") || m.contains("opus-4-0") || m.contains("opus-4-1") {
                ModelRates {
                    input_per_m: 15.00,
                    cached_read_per_m: 1.50,
                    cache_write_per_m: 18.75,
                    output_per_m: 75.00,
                }
            } else if m.contains("opus") {
                ModelRates {
                    input_per_m: 5.00,
                    cached_read_per_m: 0.50,
                    cache_write_per_m: 6.25,
                    output_per_m: 25.00,
                }
            } else {
                ModelRates {
                    input_per_m: 3.00,
                    cached_read_per_m: 0.30,
                    cache_write_per_m: 3.75,
                    output_per_m: 15.00,
                }
            }
        }
        "google" => {
            if m.contains("flash") || m.contains("lite") {
                ModelRates {
                    input_per_m: 0.15,
                    cached_read_per_m: 0.0375,
                    cache_write_per_m: 0.15,
                    output_per_m: 0.60,
                }
            } else {
                ModelRates {
                    input_per_m: 1.25,
                    cached_read_per_m: 0.125,
                    cache_write_per_m: 1.25,
                    output_per_m: 10.00,
                }
            }
        }
        "openai" => {
            if m.contains("gpt-4o") && !m.contains("mini") {
                ModelRates {
                    input_per_m: 2.50,
                    cached_read_per_m: 1.25,
                    cache_write_per_m: 2.50,
                    output_per_m: 10.00,
                }
            } else if m.contains("mini") || m.contains("nano") {
                ModelRates {
                    input_per_m: 0.25,
                    cached_read_per_m: 0.025,
                    cache_write_per_m: 0.25,
                    output_per_m: 2.00,
                }
            } else {
                ModelRates {
                    input_per_m: 1.25,
                    cached_read_per_m: 0.125,
                    cache_write_per_m: 1.25,
                    output_per_m: 10.00,
                }
            }
        }
        _ => ModelRates {
            input_per_m: 0.60,
            cached_read_per_m: 0.10,
            cache_write_per_m: 0.60,
            output_per_m: 2.40,
        },
    }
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
            } else if ft.is_file() {
                if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                    out.push(path);
                }
            }
        }
    }
}

fn scan_claude_code_file(path: &Path, acc: &mut ScanAccumulator) {
    let Ok(file) = File::open(path) else { return };
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut line = String::new();
    // Deduplicate streaming chunks by message.id so we only count final usage per assistant turn.
    let mut per_message: HashMap<String, (String, TokenBucket)> = HashMap::new();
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

fn scan_codex_file(path: &Path, acc: &mut ScanAccumulator) {
    let Ok(file) = File::open(path) else { return };
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut line = String::new();
    let mut session_model = String::from("codex");
    let mut last_usage: Option<TokenBucket> = None;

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
                // OpenAI input_tokens includes cached_input_tokens.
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

    if let Some(bucket) = last_usage {
        acc.note_mtime(path);
        let pid = classify_provider(&session_model, Some("openai"));
        acc.record_usage("codex", "Codex", Some("openai"), &session_model, bucket);
        acc.record_session("codex", "Codex", &[pid]);
    }
}

fn scan_antigravity_file(path: &Path, acc: &mut ScanAccumulator) {
    let Ok(file) = File::open(path) else { return };
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut line = String::new();
    let mut seen_providers: Vec<&str> = Vec::new();
    let mut any_usage = false;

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

    if any_usage {
        acc.note_mtime(path);
        acc.record_session("antigravity", "Antigravity", &seen_providers);
    }
}

fn scan_opencode_db(db_path: &Path, acc: &mut ScanAccumulator) {
    if !db_path.is_file() {
        return;
    }
    let uri = format!("file:{}?mode=ro", db_path.display());
    let Ok(out) = Command::new("sqlite3")
        .arg("-readonly")
        .arg(&uri)
        .arg("SELECT session_id || char(9) || data FROM message WHERE data LIKE '%tokens%';")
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
        let Some((sid, json_str)) = row.split_once('\t') else {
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
        acc.note_mtime(db_path);
        for (_, pids) in session_providers {
            acc.record_session("opencode", "OpenCode", &pids);
        }
    }
}

pub fn scan_local_usage() -> UsageScanReport {
    let started = Instant::now();
    let mut acc = ScanAccumulator::default();

    if let Some(home) = home_dir() {
        // 1. Claude Code sessions (~/.claude/projects/*/*.jsonl)
        let mut cc_files = Vec::new();
        collect_jsonl_files(&home.join(".claude").join("projects"), 4, &mut cc_files);
        for p in &cc_files {
            scan_claude_code_file(p, &mut acc);
        }

        // 2. Codex sessions (~/.codex/sessions/**/*.jsonl)
        let mut cx_files = Vec::new();
        collect_jsonl_files(&home.join(".codex").join("sessions"), 5, &mut cx_files);
        for p in &cx_files {
            scan_codex_file(p, &mut acc);
        }

        // 3. Antigravity transcripts (~/.gemini/antigravity/brain/*/.system_generated/logs/transcript.jsonl)
        let brain_root = home.join(".gemini").join("antigravity").join("brain");
        if let Ok(entries) = fs::read_dir(&brain_root) {
            for entry in entries.flatten() {
                let transcript = entry
                    .path()
                    .join(".system_generated")
                    .join("logs")
                    .join("transcript.jsonl");
                if transcript.is_file() {
                    scan_antigravity_file(&transcript, &mut acc);
                }
            }
        }

        // 4. OpenCode SQLite DB (~/.local/share/opencode/opencode.db)
        let opencode_db = home
            .join(".local")
            .join("share")
            .join("opencode")
            .join("opencode.db");
        scan_opencode_db(&opencode_db, &mut acc);
    }

    finalize_report(acc, started.elapsed().as_millis() as u64)
}

fn finalize_report(acc: ScanAccumulator, scan_ms: u64) -> UsageScanReport {
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days_observed = match (acc.min_mtime_secs, acc.max_mtime_secs) {
        (Some(min_s), Some(max_s)) => {
            let span_secs = max_s.max(now_secs).saturating_sub(min_s);
            let days = (span_secs as f64 / 86_400.0).ceil() as u64;
            days.clamp(1, 365)
        }
        _ => 1,
    };

    let mut total_bucket = TokenBucket::default();
    let mut est_total_spend_usd = 0.0;
    let mut est_airlock_saved_tokens: u64 = 0;
    let mut est_airlock_saved_usd = 0.0;

    let mut providers: Vec<ProviderUsageEntry> = acc
        .providers
        .into_iter()
        .map(|(id, p)| {
            total_bucket.add(p.tokens);
            est_total_spend_usd += p.spend_usd;
            let saved_tokens = ((p.tokens.context_tokens() as f64) * CONTEXT_SAVINGS_RATIO).round() as u64;
            let saved_usd = p.context_spend_usd * CONTEXT_SAVINGS_RATIO;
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
            models.sort_by(|a, b| b.total_tokens.cmp(&a.total_tokens));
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
    providers.sort_by(|a, b| b.total_tokens.cmp(&a.total_tokens));

    let mut sessions_scanned: u64 = 0;
    let mut sources: Vec<SourceUsageEntry> = acc
        .sources
        .into_iter()
        .map(|(id, s)| {
            sessions_scanned = sessions_scanned.saturating_add(s.sessions);
            SourceUsageEntry {
                id,
                name: s.name.to_string(),
                sessions: s.sessions,
                total_tokens: s.total_tokens,
                est_spend_usd: round2(s.spend_usd),
            }
        })
        .collect();
    sources.sort_by(|a, b| b.total_tokens.cmp(&a.total_tokens));

    // Also include Airlock's own already-measured ledger savings.
    let ledger_events = crate::metrics::read_events_from_path(&crate::metrics::metrics_path());
    let ledger_snap = crate::metrics::aggregate(
        &ledger_events,
        crate::metrics::TimeWindow::All,
        None,
        None,
        Vec::new(),
        crate::metrics::now_unix_ms(),
    );
    let airlock_already_saved_tokens = ledger_snap.totals.est_tokens_saved;
    let airlock_already_saved_usd = round2(ledger_snap.totals.est_usd_saved);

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

    UsageScanReport {
        scan_ms,
        sessions_scanned,
        days_observed,
        total_tokens: total_bucket.total(),
        total_input_tokens: total_bucket.input,
        total_cached_read_tokens: total_bucket.cached_read,
        total_cache_write_tokens: total_bucket.cache_write,
        total_output_tokens: total_bucket.output,
        est_total_spend_usd: round2(est_total_spend_usd),
        est_airlock_saved_tokens,
        est_airlock_saved_usd: round2(est_airlock_saved_usd),
        airlock_already_saved_tokens,
        airlock_already_saved_usd,
        savings_rate_pct: CONTEXT_SAVINGS_RATIO * 100.0,
        license_price_usd: LICENSE_PRICE_USD,
        payback_multiple,
        est_days_to_payback,
        providers,
        sources,
    }
}

fn round2(val: f64) -> f64 {
    (val * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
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
        scan_claude_code_file(&file_path, &mut acc);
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
        scan_codex_file(&file_path, &mut acc);
        let _ = fs::remove_file(&file_path);

        let prov = acc.providers.get("openai").unwrap();
        assert_eq!(prov.tokens.input, 5000);
        assert_eq!(prov.tokens.cached_read, 20000);
        assert_eq!(prov.tokens.output, 500);
        assert_eq!(prov.tokens.total(), 25500);
    }

    #[test]
    fn savings_only_discounts_context_not_output() {
        let mut acc = ScanAccumulator::default();
        acc.record_usage(
            "antigravity",
            "Antigravity",
            Some("google"),
            "gemini-pro",
            TokenBucket {
                input: 1_000_000,
                cached_read: 0,
                cache_write: 0,
                output: 1_000_000,
            },
        );
        let rep = finalize_report(acc, 5);
        // Gemini Pro: $1.25/M input + $10.00/M output = $11.25 total spend
        assert!((rep.est_total_spend_usd - 11.25).abs() < 0.01);
        // 22% of 1M input = 220,000 tokens; 22% of $1.25 input spend = $0.28 (output untouched!)
        assert_eq!(rep.est_airlock_saved_tokens, 220_000);
        assert!((rep.est_airlock_saved_usd - 0.28).abs() < 0.01);
    }
}
