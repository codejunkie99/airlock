use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::metrics;

pub const DEFAULT_MODELS_DEV_URL: &str = "https://models.dev/api.json";
pub const DEFAULT_LITELLM_URL: &str =
    "https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json";
/// Safety net for price changes on models we already know. Those create no event to hook,
/// so we re-ask; with an ETag an unchanged catalog costs one empty 304 response.
/// New models do not wait for this: an unknown model triggers a sync right away.
pub const DEFAULT_TTL_HOURS: u64 = 6;
const MIN_UNKNOWN_MODEL_COOLDOWN_MS: u64 = 10 * 60 * 1000; // 10 minutes
const MAX_RECENT_CHANGES: usize = 12;

static WRITE_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DynamicModelRates {
    pub input_per_m: f64,
    pub cached_read_per_m: f64,
    pub cache_write_per_m: f64,
    pub output_per_m: f64,
    /// False when the price source listed no cache-read price and the rate above is a guess.
    #[serde(default = "quoted_by_default")]
    pub cache_read_quoted: bool,
    /// False when the price source listed no cache-write price and the rate above is a guess.
    #[serde(default = "quoted_by_default")]
    pub cache_write_quoted: bool,
}

/// Pricing files written before these flags existed can't say which cache prices were guessed,
/// so they count as unlisted until the next full sync (see `load_catalog_from`).
fn quoted_by_default() -> bool {
    false
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolPricingEntry {
    pub id: String,
    pub name: String,
    pub short_name: String,
    pub usd_per_million: f64,
    pub derivation: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PricingChangeRecord {
    pub ts_ms: u64,
    pub trigger: String,
    pub source: String,
    pub tool_id: String,
    pub tool_name: String,
    pub old_usd_per_million: f64,
    pub new_usd_per_million: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PricingCatalog {
    pub schema_version: u32,
    pub source: String,
    pub source_url: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub checked_at_ms: u64,
    pub updated_at_ms: u64,
    pub ttl_hours: u64,
    pub auto_sync: bool,
    pub last_trigger: String,
    pub tools: Vec<ToolPricingEntry>,
    pub models: BTreeMap<String, DynamicModelRates>,
    pub recent_changes: Vec<PricingChangeRecord>,
}

/// Lightweight status summary sent in `airlock status --json` to tokenmaxx.app (zero model names).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PricingCatalogSummary {
    pub source: String,
    pub source_url: String,
    pub etag: Option<String>,
    pub checked_at_ms: u64,
    pub updated_at_ms: u64,
    pub ttl_hours: u64,
    pub auto_sync: bool,
    pub stale: bool,
    pub last_trigger: String,
    pub tracked_models: usize,
    pub tools: Vec<ToolPricingEntry>,
    pub recent_changes: Vec<PricingChangeRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PricingSyncResult {
    /// "updated" | "not_modified" | "fresh" | "cooldown" | "disabled" | "error"
    pub status: String,
    pub changed: bool,
    pub trigger: String,
    pub source: String,
    pub checked_at_ms: u64,
    pub updated_at_ms: u64,
    pub tracked_models: usize,
    pub changes: Vec<PricingChangeRecord>,
    pub message: String,
    pub summary: PricingCatalogSummary,
}

impl Default for PricingCatalog {
    fn default() -> Self {
        embedded_baseline_catalog()
    }
}

impl PricingCatalog {
    pub fn is_stale(&self, now_ms: u64) -> bool {
        if self.checked_at_ms == 0 {
            return true;
        }
        let ttl_ms = self.ttl_hours.max(1).saturating_mul(3_600_000);
        now_ms.saturating_sub(self.checked_at_ms) >= ttl_ms
    }

    pub fn summary(&self, now_ms: u64) -> PricingCatalogSummary {
        PricingCatalogSummary {
            source: self.source.clone(),
            source_url: self.source_url.clone(),
            etag: self.etag.clone(),
            checked_at_ms: self.checked_at_ms,
            updated_at_ms: self.updated_at_ms,
            ttl_hours: self.ttl_hours,
            auto_sync: self.auto_sync,
            stale: self.is_stale(now_ms),
            last_trigger: self.last_trigger.clone(),
            tracked_models: self.models.len(),
            tools: self.tools.clone(),
            recent_changes: self.recent_changes.clone(),
        }
    }

    pub fn tool_rate(&self, preset: &str) -> f64 {
        let key = preset.trim().to_ascii_lowercase();
        let canonical = match key.as_str() {
            "all-tools" | "blended" | "auto" => "all-tools",
            "claude-code" | "claude-sonnet" | "sonnet" => "claude-code",
            "claude-desktop" => "claude-desktop",
            "cursor" => "cursor",
            "codex" | "gpt-5" | "gpt5" | "gpt-4o" => "codex",
            "antigravity" | "gemini-pro" | "gemini" => "antigravity",
            "opencode" => "opencode",
            "claude-opus" | "opus" => {
                // Preserve exact legacy Opus pricing if an older policy explicitly selected it
                if let Some(m) = self
                    .models
                    .get("claude-opus-5-5")
                    .or_else(|| self.models.get("claude-opus-4-6"))
                {
                    return round2(m.input_per_m);
                }
                return 4.00;
            }
            _ => "all-tools",
        };
        if let Some(entry) = self.tools.iter().find(|t| t.id == canonical) {
            return entry.usd_per_million;
        }
        self.tools
            .first()
            .map(|t| t.usd_per_million)
            .unwrap_or(2.45)
    }

    pub fn lookup_model_rates(
        &self,
        raw_model: &str,
        provider_id: &str,
    ) -> (DynamicModelRates, bool) {
        let key = normalize_key(raw_model);
        if let Some(&r) = self.models.get(&key) {
            return (r, true);
        }

        // Strip provider prefix (e.g. "anthropic/claude-opus-5-5")
        if let Some((_, suffix)) = key.split_once('/') {
            if let Some(&r) = self.models.get(suffix) {
                return (r, true);
            }
        }
        if let Some((_, last)) = key.rsplit_once('/') {
            if let Some(&r) = self.models.get(last) {
                return (r, true);
            }
        }

        // Strip trailing date stamp (e.g. "-20260922") or effort/size qualifiers ("-medium", "-xhigh", "-high", "-low", "-fast", "-preview")
        let stripped = strip_model_qualifiers(&key);
        if stripped != key {
            if let Some(&r) = self.models.get(&stripped) {
                return (r, true);
            }
        }

        // Prefix match against longest matching catalog key (e.g. "gemini-4-hydrogen-medium" -> "gemini-4-hydrogen")
        let mut best: Option<(&str, DynamicModelRates)> = None;
        for (k, &rates) in &self.models {
            if k.len() >= 5 && (key.starts_with(k.as_str()) || stripped.starts_with(k.as_str())) {
                let next_char = key.as_bytes().get(k.len()).copied();
                if (next_char.is_none() || matches!(next_char, Some(b'-' | b'_' | b'@' | b':')))
                    && best.is_none_or(|(bk, _)| k.len() > bk.len())
                {
                    best = Some((k.as_str(), rates));
                }
            }
        }
        if let Some((_, r)) = best {
            return (r, true);
        }

        // Fallback heuristic when an unseen model appears (marks matched = false to fire event trigger)
        (heuristic_fallback_rates(&key, provider_id), false)
    }
}

pub fn pricing_path() -> PathBuf {
    if let Ok(p) = std::env::var("AIRLOCK_PRICING_PATH") {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    metrics::app_support_dir().join("pricing.json")
}

struct CachedCatalog {
    path: PathBuf,
    mtime_nanos: Option<u128>,
    catalog: PricingCatalog,
}

static CATALOG_CACHE: OnceLock<RwLock<Option<CachedCatalog>>> = OnceLock::new();

fn cache_lock() -> &'static RwLock<Option<CachedCatalog>> {
    CATALOG_CACHE.get_or_init(|| RwLock::new(None))
}

fn file_mtime_nanos(path: &Path) -> Option<u128> {
    fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_nanos())
}

pub fn load_catalog() -> PricingCatalog {
    let path = pricing_path();
    let mtime = file_mtime_nanos(&path);

    if let Ok(guard) = cache_lock().read() {
        if let Some(cached) = guard.as_ref() {
            if cached.path == path && cached.mtime_nanos == mtime {
                return cached.catalog.clone();
            }
        }
    }

    let catalog = load_catalog_from(&path);
    if let Ok(mut guard) = cache_lock().write() {
        *guard = Some(CachedCatalog {
            path,
            mtime_nanos: mtime,
            catalog: catalog.clone(),
        });
    }
    catalog
}

pub fn load_catalog_from(path: &Path) -> PricingCatalog {
    let Ok(raw) = fs::read_to_string(path) else {
        return embedded_baseline_catalog();
    };
    let mut cat: PricingCatalog = serde_json::from_str(&raw).unwrap_or_default();
    if !cat.models.is_empty() && !raw.contains("\"cache_read_quoted\"") {
        // Written before cache prices were flagged: drop the validators so the next sync
        // downloads full prices instead of keeping these on an HTTP 304.
        cat.etag = None;
        cat.last_modified = None;
        cat.checked_at_ms = 0;
    }
    if cat.tools.is_empty() {
        cat.tools = embedded_baseline_catalog().tools;
    }
    normalize_tools(&mut cat.tools);
    if cat.models.is_empty() {
        cat.models = embedded_baseline_catalog().models;
    }
    // Catalogs saved by older builds carry a 24-hour TTL; pull them down to the current one.
    if cat.ttl_hours == 0 || cat.ttl_hours > DEFAULT_TTL_HOURS {
        cat.ttl_hours = DEFAULT_TTL_HOURS;
    }
    cat
}

pub fn save_catalog_to(path: &Path, catalog: &PricingCatalog) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(catalog)
        .map_err(|e| format!("failed to serialize pricing catalog: {e}"))?;
    let pid = std::process::id();
    let seq = WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!("pricing.tmp.{pid}.{seq}.json"));
    fs::write(&tmp, format!("{json}\n"))
        .map_err(|e| format!("failed to write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("failed to replace {}: {e}", path.display())
    })?;

    let mtime = file_mtime_nanos(path);
    if let Ok(mut guard) = cache_lock().write() {
        *guard = Some(CachedCatalog {
            path: path.to_path_buf(),
            mtime_nanos: mtime,
            catalog: catalog.clone(),
        });
    }
    Ok(())
}

pub fn load_summary() -> PricingCatalogSummary {
    live_catalog().summary(metrics::now_unix_ms())
}

fn with_catalog<R>(f: impl FnOnce(&PricingCatalog) -> R) -> R {
    let path = pricing_path();
    let mtime = file_mtime_nanos(&path);
    if let Ok(guard) = cache_lock().read() {
        if let Some(cached) = guard.as_ref() {
            if cached.path == path && cached.mtime_nanos == mtime {
                return f(&cached.catalog);
            }
        }
    }
    f(&load_catalog())
}

/// The synced catalog with each agent's rate replaced by the local model mix, when one exists.
pub fn live_catalog() -> PricingCatalog {
    load_catalog().with_usage_mix(&load_usage_mix_from(&usage_mix_path()))
}

/// The live catalog and the same agents at their cache-read rates (see `with_cache_read_mix`).
pub fn live_catalog_and_cache_reads() -> (PricingCatalog, PricingCatalog) {
    let rows = load_usage_mix_from(&usage_mix_path());
    let live = load_catalog().with_usage_mix(&rows);
    let reads = live.with_cache_read_mix(&rows);
    (live, reads)
}

pub fn lookup_model_rates(raw_model: &str, provider_id: &str) -> (DynamicModelRates, bool) {
    with_catalog(|c| c.lookup_model_rates(raw_model, provider_id))
}

pub fn set_auto_sync(enabled: bool) -> Result<PricingCatalogSummary, String> {
    let path = pricing_path();
    let mut cat = load_catalog_from(&path);
    cat.auto_sync = enabled;
    save_catalog_to(&path, &cat)?;
    Ok(cat.summary(metrics::now_unix_ms()))
}

/// Event-driven sync entrypoint invoked by:
/// - `airlock pricing sync` (CLI / GitHub / launchd / manual button)
/// - `app_launch`, `mac_wake`, `network_online`, or `unknown_model` event triggers
pub async fn sync_pricing_catalog(
    force: bool,
    if_stale: bool,
    trigger: &str,
) -> PricingSyncResult {
    // The model mix is local and cheap to keep current, so refresh it even when prices are fresh.
    let _ = tokio::task::spawn_blocking(refresh_usage_mix_if_stale).await;
    let path = pricing_path();
    sync_pricing_catalog_at(&path, force, if_stale, trigger, None).await
}

pub async fn sync_pricing_catalog_at(
    path: &Path,
    force: bool,
    if_stale: bool,
    trigger: &str,
    source_override: Option<&str>,
) -> PricingSyncResult {
    let now_ms = metrics::now_unix_ms();
    let mut current = load_catalog_from(path);
    let trigger_clean = if trigger.trim().is_empty() {
        "manual"
    } else {
        trigger.trim()
    };

    if !force && if_stale && !current.auto_sync {
        return PricingSyncResult {
            status: "disabled".to_string(),
            changed: false,
            trigger: trigger_clean.to_string(),
            source: current.source.clone(),
            checked_at_ms: current.checked_at_ms,
            updated_at_ms: current.updated_at_ms,
            tracked_models: current.models.len(),
            changes: Vec::new(),
            message: "Auto-sync is disabled in Settings.".to_string(),
            summary: current.summary(now_ms),
        };
    }

    if !force && if_stale && !current.is_stale(now_ms) {
        return PricingSyncResult {
            status: "fresh".to_string(),
            changed: false,
            trigger: trigger_clean.to_string(),
            source: current.source.clone(),
            checked_at_ms: current.checked_at_ms,
            updated_at_ms: current.updated_at_ms,
            tracked_models: current.models.len(),
            changes: Vec::new(),
            message: "Cached pricing is fresh.".to_string(),
            summary: current.summary(now_ms),
        };
    }

    if !force
        && trigger_clean.starts_with("unknown_model")
        && current.checked_at_ms > 0
        && now_ms.saturating_sub(current.checked_at_ms) < MIN_UNKNOWN_MODEL_COOLDOWN_MS
    {
        return PricingSyncResult {
            status: "cooldown".to_string(),
            changed: false,
            trigger: trigger_clean.to_string(),
            source: current.source.clone(),
            checked_at_ms: current.checked_at_ms,
            updated_at_ms: current.updated_at_ms,
            tracked_models: current.models.len(),
            changes: Vec::new(),
            message: "Pricing check skipped (recent sync cooldown).".to_string(),
            summary: current.summary(now_ms),
        };
    }

    let primary_url = source_override
        .map(str::to_string)
        .or_else(|| std::env::var("AIRLOCK_PRICING_SOURCE_URL").ok().filter(|s| !s.trim().is_empty()))
        .unwrap_or_else(|| DEFAULT_LITELLM_URL.to_string());
    // Only the default setup blends sources; an explicit source URL is used alone.
    let blend = source_override.is_none() && primary_url == DEFAULT_LITELLM_URL;

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(18))
        .user_agent(format!("airlock/{} (+https://github.com/codejunkie99/airlock)", env!("CARGO_PKG_VERSION")))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return error_result(current, trigger_clean, now_ms, format!("HTTP client init failed: {e}"));
        }
    };

    // Primary source is LiteLLM's price map (or an override), fetched with ETag / If-Modified-Since
    let primary_attempt = fetch_source(
        &client,
        &primary_url,
        if !force && current.source_url == primary_url {
            current.etag.as_deref()
        } else {
            None
        },
        if !force && current.source_url == primary_url {
            current.last_modified.as_deref()
        } else {
            None
        },
    )
    .await;

    let (source_name, source_url, new_etag, new_last_mod, parsed) = match primary_attempt {
        Ok(FetchOutcome::NotModified { etag, last_modified }) => {
            current.checked_at_ms = now_ms;
            current.last_trigger = trigger_clean.to_string();
            if etag.is_some() {
                current.etag = etag;
            }
            if last_modified.is_some() {
                current.last_modified = last_modified;
            }
            let _ = save_catalog_to(path, &current);
            return PricingSyncResult {
                status: "not_modified".to_string(),
                changed: false,
                trigger: trigger_clean.to_string(),
                source: current.source.clone(),
                checked_at_ms: current.checked_at_ms,
                updated_at_ms: current.updated_at_ms,
                tracked_models: current.models.len(),
                changes: Vec::new(),
                message: format!("Prices unchanged (HTTP 304 from {}).", current.source),
                summary: current.summary(now_ms),
            };
        }
        Ok(FetchOutcome::Body {
            body,
            etag,
            last_modified,
        }) => match parse_litellm_payload(&body).or_else(|_| parse_models_dev_payload(&body)) {
            Ok((name, parsed)) => (name, primary_url, etag, last_modified, parsed),
            Err(parse_err) => {
                if !blend {
                    return error_result(
                        current,
                        trigger_clean,
                        now_ms,
                        format!("Failed to parse pricing payload: {parse_err}"),
                    );
                }
                match fetch_and_parse_models_dev(&client).await {
                    Ok(res) => res,
                    Err(fb_err) => {
                        return error_result(
                            current,
                            trigger_clean,
                            now_ms,
                            format!("LiteLLM parse failed ({parse_err}); models.dev fallback failed ({fb_err})"),
                        );
                    }
                }
            }
        },
        Err(primary_err) => {
            if !blend {
                return error_result(
                    current,
                    trigger_clean,
                    now_ms,
                    format!("Pricing sync failed: {primary_err}"),
                );
            }
            match fetch_and_parse_models_dev(&client).await {
                Ok(res) => res,
                Err(fb_err) => {
                    return error_result(
                        current,
                        trigger_clean,
                        now_ms,
                        format!("LiteLLM fetch failed ({primary_err}); models.dev fallback failed ({fb_err})"),
                    );
                }
            }
        }
    };

    let (source_name, parsed) = if blend && source_name == "litellm" {
        // models.dev lists release dates, which pick the newest flagship for each tool's headline
        // rate, and sometimes lists a model before LiteLLM does. LiteLLM's model prices win.
        match fetch_and_parse_models_dev(&client).await {
            Ok((_, _, _, _, extra)) => ("litellm+models.dev".to_string(), blend_catalogs(parsed, extra)),
            Err(_) => (source_name, parsed),
        }
    } else {
        (source_name, parsed)
    };

    let (changes, any_change) = apply_parsed_update(
        &mut current,
        &source_name,
        &source_url,
        new_etag,
        new_last_mod,
        parsed,
        trigger_clean,
        now_ms,
    );

    if let Err(e) = save_catalog_to(path, &current) {
        return error_result(current, trigger_clean, now_ms, e);
    }

    let status = if any_change { "updated" } else { "not_modified" };
    let message = if !changes.is_empty() {
        let summary_bits: Vec<String> = changes
            .iter()
            .take(3)
            .map(|c| {
                format!(
                    "{} ${:.2} -> ${:.2}/M",
                    c.tool_name, c.old_usd_per_million, c.new_usd_per_million
                )
            })
            .collect();
        format!("Updated from {}: {}", source_name, summary_bits.join(", "))
    } else if any_change {
        format!(
            "Synced {} model rates from {} (tool rates unchanged).",
            current.models.len(),
            source_name
        )
    } else {
        format!("All {} model and tool rates up to date ({}).", current.models.len(), source_name)
    };

    PricingSyncResult {
        status: status.to_string(),
        changed: any_change,
        trigger: trigger_clean.to_string(),
        source: current.source.clone(),
        checked_at_ms: current.checked_at_ms,
        updated_at_ms: current.updated_at_ms,
        tracked_models: current.models.len(),
        changes,
        message,
        summary: current.summary(now_ms),
    }
}

fn error_result(
    current: PricingCatalog,
    trigger: &str,
    now_ms: u64,
    message: String,
) -> PricingSyncResult {
    PricingSyncResult {
        status: "error".to_string(),
        changed: false,
        trigger: trigger.to_string(),
        source: current.source.clone(),
        checked_at_ms: current.checked_at_ms,
        updated_at_ms: current.updated_at_ms,
        tracked_models: current.models.len(),
        changes: Vec::new(),
        message,
        summary: current.summary(now_ms),
    }
}

enum FetchOutcome {
    NotModified {
        etag: Option<String>,
        last_modified: Option<String>,
    },
    Body {
        body: String,
        etag: Option<String>,
        last_modified: Option<String>,
    },
}

async fn fetch_source(
    client: &reqwest::Client,
    url: &str,
    etag: Option<&str>,
    last_modified: Option<&str>,
) -> Result<FetchOutcome, String> {
    let mut req = client.get(url);
    if let Some(tag) = etag {
        req = req.header("If-None-Match", tag);
    }
    if let Some(lm) = last_modified {
        req = req.header("If-Modified-Since", lm);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("request to {url} failed: {e}"))?;
    let resp_etag = resp
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let resp_lm = resp
        .headers()
        .get("last-modified")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    if resp.status() == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(FetchOutcome::NotModified {
            etag: resp_etag,
            last_modified: resp_lm,
        });
    }
    if !resp.status().is_success() {
        return Err(format!("HTTP {} from {url}", resp.status()));
    }
    let body = resp
        .text()
        .await
        .map_err(|e| format!("failed reading response body: {e}"))?;
    Ok(FetchOutcome::Body {
        body,
        etag: resp_etag,
        last_modified: resp_lm,
    })
}

struct ParsedProviderCatalog {
    models: BTreeMap<String, DynamicModelRates>,
    tools: Vec<ToolPricingEntry>,
}

async fn fetch_and_parse_models_dev(
    client: &reqwest::Client,
) -> Result<(String, String, Option<String>, Option<String>, ParsedProviderCatalog), String> {
    match fetch_source(client, DEFAULT_MODELS_DEV_URL, None, None).await? {
        FetchOutcome::Body { body, .. } => {
            let (name, parsed) = parse_models_dev_payload(&body)?;
            // The stored ETag belongs to the primary (LiteLLM) URL, so none is kept here.
            Ok((name, DEFAULT_MODELS_DEV_URL.to_string(), None, None, parsed))
        }
        FetchOutcome::NotModified { .. } => Err("unexpected 304 without conditional headers".into()),
    }
}

/// LiteLLM model prices win; models.dev adds models LiteLLM lacks and supplies the
/// release-dated tool rates.
fn blend_catalogs(mut litellm: ParsedProviderCatalog, models_dev: ParsedProviderCatalog) -> ParsedProviderCatalog {
    for (key, rates) in models_dev.models {
        litellm.models.entry(key).or_insert(rates);
    }
    litellm.tools = models_dev.tools;
    litellm
}

#[derive(Debug, Clone)]
struct CandidateModel {
    id: String,
    release_date: String,
    input_per_m: f64,
}

fn parse_models_dev_payload(body: &str) -> Result<(String, ParsedProviderCatalog), String> {
    let root: Value = serde_json::from_str(body).map_err(|e| format!("invalid json: {e}"))?;
    let Some(obj) = root.as_object() else {
        return Err("models.dev root is not an object".into());
    };
    // Verify this is models.dev shape (has anthropic/openai/google with nested "models" object)
    if !obj
        .get("anthropic")
        .and_then(|v| v.get("models"))
        .and_then(Value::as_object)
        .is_some()
    {
        return Err("not a models.dev provider payload".into());
    }

    let mut models = BTreeMap::new();
    let mut anthropic_cands = Vec::new();
    let mut openai_cands = Vec::new();
    let mut google_cands = Vec::new();

    for provider_key in ["anthropic", "openai", "google", "opencode", "deepseek", "xai"] {
        let Some(p_models) = obj
            .get(provider_key)
            .and_then(|v| v.get("models"))
            .and_then(Value::as_object)
        else {
            continue;
        };

        for (raw_id, entry) in p_models {
            let Some(cost) = entry.get("cost").and_then(Value::as_object) else {
                continue;
            };
            let Some(input) = cost.get("input").and_then(Value::as_f64) else {
                continue;
            };
            let output = cost
                .get("output")
                .and_then(Value::as_f64)
                .unwrap_or(input * 5.0);
            if !input.is_finite() || !output.is_finite() || input < 0.0 || output < 0.0 {
                continue;
            }
            let cache_read_quoted = cost.get("cache_read").and_then(Value::as_f64).is_some();
            let cache_write_quoted = cost.get("cache_write").and_then(Value::as_f64).is_some();
            let cached_read = cost
                .get("cache_read")
                .and_then(Value::as_f64)
                .unwrap_or_else(|| round4(input * 0.10));
            let cache_write = cost
                .get("cache_write")
                .and_then(Value::as_f64)
                .unwrap_or_else(|| {
                    if provider_key == "anthropic" {
                        round4(input * 1.25)
                    } else {
                        input
                    }
                });

            let norm_id = normalize_key(raw_id);
            let rates = DynamicModelRates {
                input_per_m: round4(input),
                cached_read_per_m: round4(cached_read),
                cache_write_per_m: round4(cache_write),
                output_per_m: round4(output),
                cache_read_quoted,
                cache_write_quoted,
            };
            // Primary providers take precedence over aggregator entries (e.g. opencode re-listing models)
            if matches!(provider_key, "anthropic" | "openai" | "google")
                || !models.contains_key(&norm_id)
            {
                models.insert(norm_id.clone(), rates);
            }

            if input > 0.0 {
                let release_date = entry
                    .get("release_date")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let cand = CandidateModel {
                    id: norm_id,
                    release_date,
                    input_per_m: input,
                };
                match provider_key {
                    "anthropic" => anthropic_cands.push(cand),
                    "openai" => openai_cands.push(cand),
                    "google" => google_cands.push(cand),
                    _ => {}
                }
            }
        }
    }

    if models.is_empty() {
        return Err("no priced models extracted from models.dev".into());
    }

    let tools = derive_tool_rates(&anthropic_cands, &openai_cands, &google_cands);
    Ok((
        "models.dev".to_string(),
        ParsedProviderCatalog { models, tools },
    ))
}

fn parse_litellm_payload(body: &str) -> Result<(String, ParsedProviderCatalog), String> {
    let root: Value = serde_json::from_str(body).map_err(|e| format!("invalid json: {e}"))?;
    let Some(obj) = root.as_object() else {
        return Err("litellm root is not an object".into());
    };

    let mut models = BTreeMap::new();
    let mut aliases: Vec<(usize, String, String, DynamicModelRates)> = Vec::new();
    let mut anthropic_cands = Vec::new();
    let mut openai_cands = Vec::new();
    let mut google_cands = Vec::new();

    for (raw_id, entry) in obj {
        if raw_id == "sample_spec" {
            continue;
        }
        let Some(eobj) = entry.as_object() else {
            continue;
        };
        // Coding agents only send chat-style requests; skip embeddings, images, audio and rerankers.
        let mode = eobj.get("mode").and_then(Value::as_str).unwrap_or("chat");
        if !matches!(mode, "chat" | "responses" | "completion") {
            continue;
        }
        let provider = eobj
            .get("litellm_provider")
            .and_then(Value::as_str)
            .unwrap_or("");
        let Some(in_tok) = eobj.get("input_cost_per_token").and_then(Value::as_f64) else {
            continue;
        };
        let out_tok = eobj
            .get("output_cost_per_token")
            .and_then(Value::as_f64)
            .unwrap_or(in_tok * 5.0);
        if !in_tok.is_finite() || !out_tok.is_finite() || in_tok < 0.0 || out_tok < 0.0 {
            continue;
        }
        let norm_id = normalize_key(raw_id);
        let bare = norm_id.rsplit('/').next().unwrap_or(&norm_id).to_string();
        let is_anthropic = provider == "anthropic" || bare.starts_with("claude-") || bare.contains("anthropic.claude");
        let input = round4(in_tok * 1_000_000.0);
        let output = round4(out_tok * 1_000_000.0);
        let cache_read_quoted = eobj.get("cache_read_input_token_cost").and_then(Value::as_f64).is_some();
        let cache_write_quoted = eobj.get("cache_creation_input_token_cost").and_then(Value::as_f64).is_some();
        let cached_read = eobj
            .get("cache_read_input_token_cost")
            .and_then(Value::as_f64)
            .map(|v| round4(v * 1_000_000.0))
            .unwrap_or_else(|| round4(input * 0.10));
        let cache_write = eobj
            .get("cache_creation_input_token_cost")
            .and_then(Value::as_f64)
            .map(|v| round4(v * 1_000_000.0))
            .unwrap_or_else(|| if is_anthropic { round4(input * 1.25) } else { input });
        let rates = DynamicModelRates {
            input_per_m: input,
            cached_read_per_m: cached_read,
            cache_write_per_m: cache_write,
            output_per_m: output,
            cache_read_quoted,
            cache_write_quoted,
        };

        if norm_id.contains('/') {
            // "deepseek/deepseek-v4" or "openrouter/x-ai/grok-5": keep the full id, and offer the
            // bare name as an alias. The fewest path segments win, so the vendor's own listing
            // beats a reseller's.
            models.insert(norm_id.clone(), rates);
            aliases.push((norm_id.matches('/').count(), norm_id, bare, rates));
            continue;
        }
        models.insert(norm_id.clone(), rates);

        if input > 0.0 {
            let cand = CandidateModel {
                id: norm_id,
                release_date: String::new(),
                input_per_m: input,
            };
            if is_anthropic {
                anthropic_cands.push(cand);
            } else if provider == "openai" || bare.starts_with("gpt-") {
                openai_cands.push(cand);
            } else if provider == "gemini" || provider == "google" || bare.starts_with("gemini-") {
                google_cands.push(cand);
            }
        }
    }

    aliases.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, _, bare, rates) in aliases {
        models.entry(bare).or_insert(rates);
    }

    if models.is_empty() {
        return Err("no priced models extracted from litellm".into());
    }

    let tools = derive_tool_rates(&anthropic_cands, &openai_cands, &google_cands);
    Ok((
        "litellm".to_string(),
        ParsedProviderCatalog { models, tools },
    ))
}

fn newest_matching(cands: &[CandidateModel], predicate: impl Fn(&str) -> bool) -> Option<f64> {
    cands
        .iter()
        .filter(|c| predicate(&c.id))
        .max_by(|a, b| {
            a.release_date
                .cmp(&b.release_date)
                .then_with(|| a.id.cmp(&b.id))
        })
        .map(|c| c.input_per_m)
}

fn is_non_coding_variant(id: &str) -> bool {
    id.contains("audio")
        || id.contains("image")
        || id.contains("video")
        || id.contains("tts")
        || id.contains("transcribe")
        || id.contains("translate")
        || id.contains("embedding")
        || id.contains("healthcare")
        || id.contains("realtime")
        || id.contains("search")
        || id.contains("research")
}

/// Computes dynamic tool-wise $/M input rates strictly from live provider flagship tiers.
/// Zero model names are exposed to the user UI.
fn derive_tool_rates(
    anthropic: &[CandidateModel],
    openai: &[CandidateModel],
    google: &[CandidateModel],
) -> Vec<ToolPricingEntry> {
    // Anthropic: blend newest Sonnet + newest Opus (e.g. ($2 + $4)/2 = $3.00/M)
    let latest_sonnet = newest_matching(anthropic, |id| {
        !is_non_coding_variant(id) && id.contains("sonnet")
    });
    let latest_opus = newest_matching(anthropic, |id| {
        !is_non_coding_variant(id) && id.contains("opus")
    });
    let claude_rate = round_nickel(match (latest_sonnet, latest_opus) {
        (Some(s), Some(o)) => (s + o) * 0.5,
        (Some(s), None) => s,
        (None, Some(o)) => o,
        (None, None) => 3.00,
    });

    // Google (Antigravity): blend newest fast/hydrogen tier + newest flagship neon/pro tier (e.g. ($1.50 + $3.00)/2 = $2.25/M)
    let latest_google_fast = newest_matching(google, |id| {
        !is_non_coding_variant(id)
            && !id.contains("lite")
            && (id.contains("hydrogen") || id.contains("flash"))
    });
    let latest_google_flagship = newest_matching(google, |id| {
        !is_non_coding_variant(id)
            && (id.contains("neon") || id.contains("carbon") || id.contains("pro"))
    });
    let antigravity_rate = round_nickel(match (latest_google_fast, latest_google_flagship) {
        (Some(f), Some(p)) => (f + p) * 0.5,
        (Some(f), None) => f,
        (None, Some(p)) => p,
        (None, None) => 2.25,
    });

    // OpenAI (Codex): newest primary coding tier (sol / codex / gpt-5 standard, excluding mini/nano/luna/pro)
    let latest_openai_coding = newest_matching(openai, |id| {
        !is_non_coding_variant(id)
            && !id.contains("mini")
            && !id.contains("nano")
            && !id.contains("luna")
            && !id.contains("-pro")
            && (id.contains("-sol") || id.contains("codex") || id == "gpt-5" || id == "gpt-5.1" || id == "gpt-5.2")
    });
    let codex_rate = round_nickel(latest_openai_coding.unwrap_or(2.00));

    // Cursor: 50/50 Anthropic + OpenAI coding blend
    let cursor_rate = round_nickel((claude_rate + codex_rate) * 0.5);

    // All Tools: cross-tool average
    let all_tools_rate =
        round_nickel((claude_rate + cursor_rate + antigravity_rate + codex_rate) / 4.0);

    let mut tools = vec![
        ToolPricingEntry {
            id: "all-tools".to_string(),
            name: "All Tools".to_string(),
            short_name: "All Tools".to_string(),
            usd_per_million: all_tools_rate,
            derivation: "Blended across all coding tools".to_string(),
        },
        ToolPricingEntry {
            id: "claude-code".to_string(),
            name: "Claude Code".to_string(),
            short_name: "Claude Code".to_string(),
            usd_per_million: claude_rate,
            derivation: "Anthropic flagship coding tier".to_string(),
        },
        ToolPricingEntry {
            id: "cursor".to_string(),
            name: "Cursor".to_string(),
            short_name: "Cursor".to_string(),
            usd_per_million: cursor_rate,
            derivation: "Anthropic + OpenAI coding blend".to_string(),
        },
        ToolPricingEntry {
            id: "codex".to_string(),
            name: "Codex".to_string(),
            short_name: "Codex".to_string(),
            usd_per_million: codex_rate,
            derivation: "OpenAI flagship coding tier".to_string(),
        },
        ToolPricingEntry {
            id: "antigravity".to_string(),
            name: "Antigravity".to_string(),
            short_name: "Antigravity".to_string(),
            usd_per_million: antigravity_rate,
            derivation: "Google Gemini coding tier".to_string(),
        },
        ToolPricingEntry {
            id: "claude-desktop".to_string(),
            name: "Claude Desktop".to_string(),
            short_name: "Claude".to_string(),
            usd_per_million: claude_rate,
            derivation: "Anthropic flagship tier".to_string(),
        },
    ];
    normalize_tools(&mut tools);
    tools
}

/// The pricing picker's order: All Tools, then the agents in the order the Agents tab lists them.
const TOOL_ORDER: [&str; 7] = ["all-tools", "antigravity", "claude-code", "claude-desktop", "cursor", "codex", "opencode"];

/// Keeps the tools to the agents tokenmaxx connects, in the Agents tab's order. Catalogs
/// saved by older builds still list Windsurf and have no OpenCode, which runs any provider.
fn normalize_tools(tools: &mut Vec<ToolPricingEntry>) {
    tools.retain(|t| TOOL_ORDER.contains(&t.id.as_str()));
    if !tools.iter().any(|t| t.id == "opencode") {
        let blend = tools.iter().find(|t| t.id == "all-tools").map_or(2.45, |t| t.usd_per_million);
        tools.push(ToolPricingEntry {
            id: "opencode".to_string(),
            name: "OpenCode".to_string(),
            short_name: "OpenCode".to_string(),
            usd_per_million: blend,
            derivation: "Blended across all coding tools".to_string(),
        });
    }
    tools.sort_by_key(|t| TOOL_ORDER.iter().position(|id| *id == t.id));
}

/// The agent whose activity a pricing preset shows; `None` for All Tools. Older saved
/// presets named a model rather than an agent.
pub fn preset_agent(preset: &str) -> Option<&'static str> {
    match preset.trim().to_ascii_lowercase().as_str() {
        "claude-code" | "claude-sonnet" | "sonnet" | "claude-opus" | "opus" => Some("claude-code"),
        "claude-desktop" => Some("claude-desktop"),
        "cursor" => Some("cursor"),
        "codex" | "gpt-5" | "gpt5" | "gpt-4o" => Some("codex"),
        "antigravity" | "gemini-pro" | "gemini" => Some("antigravity"),
        "opencode" => Some("opencode"),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_parsed_update(
    current: &mut PricingCatalog,
    source_name: &str,
    source_url: &str,
    etag: Option<String>,
    last_modified: Option<String>,
    parsed: ParsedProviderCatalog,
    trigger: &str,
    now_ms: u64,
) -> (Vec<PricingChangeRecord>, bool) {
    let old_tools: BTreeMap<String, f64> = current
        .tools
        .iter()
        .map(|t| (t.id.clone(), t.usd_per_million))
        .collect();

    let mut changes = Vec::new();
    for t in &parsed.tools {
        if let Some(&old_rate) = old_tools.get(&t.id) {
            if (old_rate - t.usd_per_million).abs() >= 0.009 {
                changes.push(PricingChangeRecord {
                    ts_ms: now_ms,
                    trigger: trigger.to_string(),
                    source: source_name.to_string(),
                    tool_id: t.id.clone(),
                    tool_name: t.name.clone(),
                    old_usd_per_million: old_rate,
                    new_usd_per_million: t.usd_per_million,
                });
            }
        }
    }

    let models_changed = current.models != parsed.models;
    let tools_changed = !changes.is_empty() || current.tools != parsed.tools;
    let any_change = models_changed || tools_changed || current.source != source_name;

    current.source = source_name.to_string();
    current.source_url = source_url.to_string();
    current.etag = etag;
    current.last_modified = last_modified;
    current.checked_at_ms = now_ms;
    current.last_trigger = trigger.to_string();
    current.tools = parsed.tools;
    current.models = parsed.models;

    if any_change {
        current.updated_at_ms = now_ms;
    }

    if !changes.is_empty() {
        let mut history = changes.clone();
        history.extend(current.recent_changes.iter().cloned());
        history.truncate(MAX_RECENT_CHANGES);
        current.recent_changes = history;
    }

    (changes, any_change)
}

fn normalize_key(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

fn strip_model_qualifiers(key: &str) -> String {
    let mut s = key.to_string();
    // Strip trailing 8-digit date stamp like -20251101
    if s.len() > 9 {
        let tail = &s[s.len() - 9..];
        if tail.starts_with('-') && tail[1..].bytes().all(|b| b.is_ascii_digit()) {
            s.truncate(s.len() - 9);
        }
    }
    for suffix in [
        "-xhigh", "-high", "-medium", "-low", "-minimal", "-preview", "-latest", "-thinking",
    ] {
        if let Some(base) = s.strip_suffix(suffix) {
            if !base.is_empty() {
                s = base.to_string();
            }
        }
    }
    s
}

fn heuristic_fallback_rates(m: &str, provider_id: &str) -> DynamicModelRates {
    match provider_id {
        "anthropic" => {
            if m.contains("haiku") {
                DynamicModelRates {
                    input_per_m: 0.10,
                    cached_read_per_m: 0.01,
                    cache_write_per_m: 0.125,
                    output_per_m: 0.50,
                    cache_read_quoted: true,
                    cache_write_quoted: true,
                }
            } else if m.contains("fable") {
                DynamicModelRates {
                    input_per_m: 8.00,
                    cached_read_per_m: 0.20,
                    cache_write_per_m: 10.00,
                    output_per_m: 40.00,
                    cache_read_quoted: true,
                    cache_write_quoted: true,
                }
            } else if m.contains("opus-3") || m.contains("opus-4-0") || m.contains("opus-4-1") {
                DynamicModelRates {
                    input_per_m: 15.00,
                    cached_read_per_m: 1.50,
                    cache_write_per_m: 18.75,
                    output_per_m: 75.00,
                    cache_read_quoted: true,
                    cache_write_quoted: true,
                }
            } else if m.contains("opus") {
                DynamicModelRates {
                    input_per_m: 4.00,
                    cached_read_per_m: 0.20,
                    cache_write_per_m: 5.00,
                    output_per_m: 20.00,
                    cache_read_quoted: true,
                    cache_write_quoted: true,
                }
            } else {
                DynamicModelRates {
                    input_per_m: 2.00,
                    cached_read_per_m: 0.10,
                    cache_write_per_m: 2.50,
                    output_per_m: 10.00,
                    cache_read_quoted: true,
                    cache_write_quoted: true,
                }
            }
        }
        "google" => {
            if m.contains("lite") {
                DynamicModelRates {
                    input_per_m: 0.30,
                    cached_read_per_m: 0.03,
                    cache_write_per_m: 0.30,
                    output_per_m: 2.50,
                    cache_read_quoted: true,
                    cache_write_quoted: true,
                }
            } else if m.contains("flash") || m.contains("hydrogen") {
                DynamicModelRates {
                    input_per_m: 1.50,
                    cached_read_per_m: 0.075,
                    cache_write_per_m: 1.50,
                    output_per_m: 7.50,
                    cache_read_quoted: true,
                    cache_write_quoted: true,
                }
            } else if m.contains("carbon") || m.contains("argon") {
                DynamicModelRates {
                    input_per_m: 4.00,
                    cached_read_per_m: 0.20,
                    cache_write_per_m: 4.00,
                    output_per_m: 20.00,
                    cache_read_quoted: true,
                    cache_write_quoted: true,
                }
            } else {
                DynamicModelRates {
                    input_per_m: 3.00,
                    cached_read_per_m: 0.15,
                    cache_write_per_m: 3.00,
                    output_per_m: 15.00,
                    cache_read_quoted: true,
                    cache_write_quoted: true,
                }
            }
        }
        "openai" => {
            if m.contains("astra") {
                DynamicModelRates {
                    input_per_m: 8.00,
                    cached_read_per_m: 0.40,
                    cache_write_per_m: 10.00,
                    output_per_m: 40.00,
                    cache_read_quoted: true,
                    cache_write_quoted: true,
                }
            } else if m.contains("mini") || m.contains("nano") || m.contains("luna") {
                DynamicModelRates {
                    input_per_m: 0.20,
                    cached_read_per_m: 0.02,
                    cache_write_per_m: 0.25,
                    output_per_m: 1.20,
                    cache_read_quoted: true,
                    cache_write_quoted: true,
                }
            } else if m.contains("gpt-6") || m.contains("sol") {
                DynamicModelRates {
                    input_per_m: 2.00,
                    cached_read_per_m: 0.10,
                    cache_write_per_m: 2.50,
                    output_per_m: 10.00,
                    cache_read_quoted: true,
                    cache_write_quoted: true,
                }
            } else {
                DynamicModelRates {
                    input_per_m: 1.25,
                    cached_read_per_m: 0.125,
                    cache_write_per_m: 1.25,
                    output_per_m: 10.00,
                    cache_read_quoted: true,
                    cache_write_quoted: true,
                }
            }
        }
        _ => DynamicModelRates {
            input_per_m: 0.60,
            cached_read_per_m: 0.06,
            cache_write_per_m: 0.60,
            output_per_m: 2.40,
            cache_read_quoted: true,
            cache_write_quoted: true,
        },
    }
}

/// Embedded baseline synced against official docs & models.dev on 2026-12-10.
/// Used offline until the first automatic event-triggered live sync completes.
pub fn embedded_baseline_catalog() -> PricingCatalog {
    let mut models = BTreeMap::new();
    let seed: &[(&str, f64, f64, f64, f64)] = &[
        // Anthropic
        ("claude-fable-5-2", 8.00, 0.20, 10.00, 40.00),
        ("claude-fable-5-1", 10.00, 0.25, 12.50, 50.00),
        ("claude-fable-5", 10.00, 1.00, 12.50, 50.00),
        ("claude-opus-5-5", 4.00, 0.20, 5.00, 20.00),
        ("claude-opus-5", 5.00, 0.50, 6.25, 25.00),
        ("claude-opus-4-6", 5.00, 0.50, 6.25, 25.00),
        ("claude-opus-4-5", 5.00, 0.50, 6.25, 25.00),
        ("claude-sonnet-5-5", 2.00, 0.10, 2.50, 10.00),
        ("claude-sonnet-5", 2.00, 0.20, 2.50, 10.00),
        ("claude-sonnet-4-5", 3.00, 0.30, 3.75, 15.00),
        ("claude-haiku-5-5", 0.10, 0.01, 0.125, 0.50),
        // Google Gemini
        ("gemini-4-carbon", 4.00, 0.20, 4.00, 20.00),
        ("gemini-4-argon", 4.00, 0.20, 4.00, 20.00),
        ("gemini-4-neon", 3.00, 0.15, 3.00, 15.00),
        ("gemini-4-hydrogen", 1.50, 0.075, 1.50, 7.50),
        ("gemini-3.8-flash", 0.75, 0.075, 0.75, 3.75),
        ("gemini-3.5-flash-lite", 0.30, 0.03, 0.30, 2.50),
        ("gemini-2.5-pro", 1.25, 0.125, 1.25, 10.00),
        // OpenAI
        ("gpt-6.2-astra", 8.00, 0.40, 10.00, 40.00),
        ("gpt-6.2-sol", 2.00, 0.10, 2.50, 10.00),
        ("gpt-6.1-sol", 2.00, 0.10, 2.50, 10.00),
        ("gpt-6.1-terra", 1.00, 0.05, 1.25, 5.00),
        ("gpt-6-astra", 10.00, 1.00, 12.50, 50.00),
        ("gpt-6-sol", 2.00, 0.20, 2.50, 10.00),
        ("gpt-6-luna", 0.10, 0.01, 0.125, 0.50),
        ("gpt-5", 1.25, 0.125, 1.25, 10.00),
        ("gpt-5-codex", 1.25, 0.125, 1.25, 10.00),
        ("gpt-5-mini", 0.25, 0.025, 0.25, 2.00),
        ("gpt-5-nano", 0.05, 0.005, 0.05, 0.40),
    ];
    for &(id, inp, cr, cw, out) in seed {
        models.insert(
            id.to_string(),
            DynamicModelRates {
                input_per_m: inp,
                cached_read_per_m: cr,
                cache_write_per_m: cw,
                output_per_m: out,
                cache_read_quoted: true,
                cache_write_quoted: true,
            },
        );
    }

    let mut tools = vec![
        ToolPricingEntry {
            id: "all-tools".to_string(),
            name: "All Tools".to_string(),
            short_name: "All Tools".to_string(),
            usd_per_million: 2.45,
            derivation: "Blended across all coding tools".to_string(),
        },
        ToolPricingEntry {
            id: "claude-code".to_string(),
            name: "Claude Code".to_string(),
            short_name: "Claude Code".to_string(),
            usd_per_million: 3.00,
            derivation: "Anthropic flagship coding tier".to_string(),
        },
        ToolPricingEntry {
            id: "cursor".to_string(),
            name: "Cursor".to_string(),
            short_name: "Cursor".to_string(),
            usd_per_million: 2.50,
            derivation: "Anthropic + OpenAI coding blend".to_string(),
        },
        ToolPricingEntry {
            id: "codex".to_string(),
            name: "Codex".to_string(),
            short_name: "Codex".to_string(),
            usd_per_million: 2.00,
            derivation: "OpenAI flagship coding tier".to_string(),
        },
        ToolPricingEntry {
            id: "antigravity".to_string(),
            name: "Antigravity".to_string(),
            short_name: "Antigravity".to_string(),
            usd_per_million: 2.25,
            derivation: "Google Gemini coding tier".to_string(),
        },
        ToolPricingEntry {
            id: "claude-desktop".to_string(),
            name: "Claude Desktop".to_string(),
            short_name: "Claude".to_string(),
            usd_per_million: 3.00,
            derivation: "Anthropic flagship tier".to_string(),
        },
    ];
    normalize_tools(&mut tools);

    PricingCatalog {
        schema_version: 1,
        source: "embedded-baseline".to_string(),
        source_url: DEFAULT_MODELS_DEV_URL.to_string(),
        etag: None,
        last_modified: None,
        checked_at_ms: 0,
        updated_at_ms: 0,
        ttl_hours: DEFAULT_TTL_HOURS,
        auto_sync: true,
        last_trigger: "embedded".to_string(),
        tools,
        models,
        recent_changes: Vec::new(),
    }
}

fn round_nickel(val: f64) -> f64 {
    ((val * 20.0).round() / 20.0).max(0.05)
}

fn round2(val: f64) -> f64 {
    (val * 100.0).round() / 100.0
}

fn round4(val: f64) -> f64 {
    (val * 10_000.0).round() / 10_000.0
}

/// Provider, model, fresh input tokens, cache-read tokens and cache-write tokens, as
/// `[[provider, model, fresh, reads, writes], ...]`. Only aggregate counts are kept.
pub type UsageMixRow = (String, String, u64, u64, u64);

const USAGE_MIX_MAX_AGE: Duration = Duration::from_secs(3600);
/// Recent enough to follow model switches, long enough to smooth out one odd day.
const USAGE_MIX_WINDOW: &str = "30d";

pub fn usage_mix_path() -> PathBuf {
    pricing_path().with_file_name("pricing-weights-v2.json")
}

/// Re-send count, context size and parallel share from the same scan as the mix.
pub fn savings_model_path() -> PathBuf {
    pricing_path().with_file_name("savings-model.json")
}

pub fn load_savings_model() -> crate::usage_scan::SavingsModel {
    load_savings_model_from(&savings_model_path())
}

pub fn load_savings_model_from(path: &Path) -> crate::usage_scan::SavingsModel {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn write_atomic(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
        if fs::create_dir_all(parent).is_ok() && fs::write(&tmp, contents).is_ok() && fs::rename(&tmp, path).is_err() {
            let _ = fs::remove_file(&tmp);
        }
    }
}

pub fn load_usage_mix_from(path: &Path) -> Vec<UsageMixRow> {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// Rescans the agents' local logs when the saved mix is over an hour old. Returns true if it scanned.
pub fn refresh_usage_mix_if_stale() -> bool {
    let path = usage_mix_path();
    // Both files come from one scan; a missing savings model (first run after an
    // update) rescans now rather than waiting out the hour.
    let fresh = savings_model_path().is_file()
        && fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < USAGE_MIX_MAX_AGE);
    if fresh {
        return false;
    }
    let report = crate::usage_scan::scan_local_usage(USAGE_MIX_WINDOW);
    if let Ok(json) = serde_json::to_string(&report.savings_model) {
        write_atomic(&savings_model_path(), &json);
    }
    let rows: Vec<UsageMixRow> = report
        .model_mix
        .into_iter()
        .filter(|(_, _, fresh, reads, writes)| fresh + reads + writes > 0)
        .collect();
    // Written even when empty, so a machine with no agent logs doesn't rescan on every sync.
    // On a first run the folder may not exist yet: the catalog is saved after this.
    if let Ok(json) = serde_json::to_string(&rows) {
        write_atomic(&path, &json);
    }
    true
}

/// Cost per million input tokens across one provider's models (or all of them), weighted by
/// how many fresh, cache-read and cache-write tokens were actually used, at live rates.
/// Tokens without a real price are left out rather than priced at a guess: models the catalog
/// doesn't know, and cache tokens whose price the source didn't list.
/// Returns the rate and the share of tokens that had a real price.
fn usage_mix_rate(catalog: &PricingCatalog, rows: &[UsageMixRow], provider: Option<&str>) -> Option<(f64, f64)> {
    let (mut cost, mut priced, mut total) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (group, model, fresh, reads, writes) in rows {
        if provider.is_some_and(|want| want != group) {
            continue;
        }
        let (fresh, reads, writes) = (*fresh as f64, *reads as f64, *writes as f64);
        total += fresh + reads + writes;
        let (rates, matched) = catalog.lookup_model_rates(model, group);
        if !matched {
            continue;
        }
        cost += fresh * rates.input_per_m;
        priced += fresh;
        if rates.cache_read_quoted {
            cost += reads * rates.cached_read_per_m;
            priced += reads;
        }
        if rates.cache_write_quoted {
            cost += writes * rates.cache_write_per_m;
            priced += writes;
        }
    }
    (priced > 0.0).then(|| (cost / priced, priced / total))
}

/// Cost per million cache-read tokens across one provider's models (or all of them), weighted
/// by how many cache reads each model served. Only listed cache-read prices count.
/// Returns the rate and the share of cache reads that had a real price.
fn cache_read_mix_rate(catalog: &PricingCatalog, rows: &[UsageMixRow], provider: Option<&str>) -> Option<(f64, f64)> {
    let (mut cost, mut priced, mut total) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (group, model, _, reads, _) in rows {
        if provider.is_some_and(|want| want != group) {
            continue;
        }
        let reads = *reads as f64;
        total += reads;
        let (rates, matched) = catalog.lookup_model_rates(model, group);
        if matched && rates.cache_read_quoted {
            cost += reads * rates.cached_read_per_m;
            priced += reads;
        }
    }
    (priced > 0.0).then(|| (cost / priced, priced / total))
}

type MixRate = fn(&PricingCatalog, &[UsageMixRow], Option<&str>) -> Option<(f64, f64)>;

impl PricingCatalog {
    /// Replaces each agent's list-price rate with the rate from the local model mix.
    /// Agents not tied to one provider (Cursor, OpenCode) use the mix across all agents.
    pub fn with_usage_mix(&self, rows: &[UsageMixRow]) -> PricingCatalog {
        self.with_mix(rows, usage_mix_rate, "live fresh and cache rates", true)
    }

    /// Replaces each agent's rate with its cache-read rate across the local model mix: what the
    /// agent pays to re-read context it already sent. An agent tied to one provider never takes
    /// another provider's cache price: with none priced for its own, it keeps its rate.
    pub fn with_cache_read_mix(&self, rows: &[UsageMixRow]) -> PricingCatalog {
        self.with_mix(rows, cache_read_mix_rate, "live cache-read rates", false)
    }

    /// `borrow_across_providers`: whether an agent tied to one provider falls back to the mix
    /// across all agents when its own provider has nothing priced.
    fn with_mix(&self, rows: &[UsageMixRow], mix_rate: MixRate, priced_at: &str, borrow_across_providers: bool) -> PricingCatalog {
        let mut out = self.clone();
        let everything = mix_rate(self, rows, None).map(|r| (r, "Your model mix across all agents".to_string()));
        for tool in &mut out.tools {
            let own = match tool.id.as_str() {
                "claude-code" | "claude-desktop" => Some(("Anthropic", "anthropic")),
                "codex" => Some(("OpenAI", "openai")),
                "antigravity" => Some(("Google", "google")),
                _ => None,
            };
            let picked = match own {
                Some((name, id)) => mix_rate(self, rows, Some(id))
                    .map(|r| (r, format!("Your {name} model mix")))
                    .or_else(|| everything.clone().filter(|_| borrow_across_providers)),
                None => everything.clone(),
            };
            if let Some(((rate, coverage), label)) = picked {
                tool.usd_per_million = (rate * 10_000.0).round() / 10_000.0;
                tool.derivation = format!("{label} · {priced_at} · {:.1}% of tokens priced", coverage * 100.0);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_models_dev_payload_and_derives_dynamic_tool_rates() {
        let sample = r#"{
          "anthropic": {
            "models": {
              "claude-sonnet-5-5": { "release_date": "2026-09-28", "cost": { "input": 2.0, "output": 10.0, "cache_read": 0.1, "cache_write": 2.5 } },
              "claude-opus-5-5": { "release_date": "2026-09-22", "cost": { "input": 4.0, "output": 20.0, "cache_read": 0.2, "cache_write": 5.0 } }
            }
          },
          "openai": {
            "models": {
              "gpt-6.2-sol": { "release_date": "2026-11-17", "cost": { "input": 2.0, "output": 10.0, "cache_read": 0.1, "cache_write": 2.5 } },
              "gpt-6.2-sol-healthcare": { "release_date": "2026-11-24", "cost": { "input": 99.0, "output": 99.0 } }
            }
          },
          "google": {
            "models": {
              "gemini-4-neon": { "release_date": "2026-11-18", "cost": { "input": 3.0, "output": 15.0, "cache_read": 0.15 } },
              "gemini-4-hydrogen": { "release_date": "2026-11-12", "cost": { "input": 1.5, "output": 7.5, "cache_read": 0.075 } }
            }
          }
        }"#;

        let (source, parsed) = parse_models_dev_payload(sample).unwrap();
        assert_eq!(source, "models.dev");
        assert_eq!(parsed.models.get("claude-opus-5-5").unwrap().input_per_m, 4.0);
        assert_eq!(parsed.models.get("gemini-4-neon").unwrap().cached_read_per_m, 0.15);

        let by_id: BTreeMap<_, _> = parsed
            .tools
            .iter()
            .map(|t| (t.id.as_str(), t.usd_per_million))
            .collect();
        assert_eq!(by_id["claude-code"], 3.00);
        assert_eq!(by_id["codex"], 2.00);
        assert_eq!(by_id["antigravity"], 2.25);
        assert_eq!(by_id["cursor"], 2.50);
        assert_eq!(by_id["all-tools"], 2.45);
        assert_eq!(by_id["opencode"], 2.45);
        let ids: Vec<&str> = parsed.tools.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, TOOL_ORDER);
    }

    #[test]
    fn saved_catalog_from_older_build_drops_windsurf_and_gains_opencode() {
        let dir = std::env::temp_dir().join(format!("airlock_tools_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("pricing.json");
        let mut old = embedded_baseline_catalog();
        old.tools.retain(|t| t.id != "opencode");
        old.tools.reverse();
        old.tools.push(ToolPricingEntry {
            id: "windsurf".to_string(),
            name: "Windsurf".to_string(),
            short_name: "Windsurf".to_string(),
            usd_per_million: 1.85,
            derivation: "Multi-provider standard blend".to_string(),
        });
        fs::write(&path, serde_json::to_string(&old).unwrap()).unwrap();

        let cat = load_catalog_from(&path);
        let ids: Vec<&str> = cat.tools.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, TOOL_ORDER);
        assert_eq!(cat.tool_rate("opencode"), cat.tool_rate("all-tools"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn presets_name_the_agent_they_show() {
        assert_eq!(preset_agent("all-tools"), None);
        assert_eq!(preset_agent("windsurf"), None);
        assert_eq!(preset_agent("Claude-Code"), Some("claude-code"));
        assert_eq!(preset_agent("opus"), Some("claude-code"));
        assert_eq!(preset_agent("gemini-pro"), Some("antigravity"));
        assert_eq!(preset_agent("opencode"), Some("opencode"));
    }

    #[test]
    fn records_diff_only_when_rates_actually_change() {
        let mut cat = embedded_baseline_catalog();
        let updated_payload = r#"{
          "anthropic": { "models": { "claude-sonnet-6": { "release_date": "2027-01-01", "cost": { "input": 1.5, "output": 7.5, "cache_read": 0.08, "cache_write": 1.9 } }, "claude-opus-6": { "release_date": "2027-01-01", "cost": { "input": 3.5, "output": 17.5, "cache_read": 0.18, "cache_write": 4.4 } } } },
          "openai": { "models": { "gpt-6.2-sol": { "release_date": "2026-11-17", "cost": { "input": 2.0, "output": 10.0, "cache_read": 0.1, "cache_write": 2.5 } } } },
          "google": { "models": { "gemini-4-neon": { "release_date": "2026-11-18", "cost": { "input": 3.0, "output": 15.0, "cache_read": 0.15 } }, "gemini-4-hydrogen": { "release_date": "2026-11-12", "cost": { "input": 1.5, "output": 7.5, "cache_read": 0.075 } } } }
        }"#;
        let (src, parsed) = parse_models_dev_payload(updated_payload).unwrap();
        let (changes, changed) = apply_parsed_update(
            &mut cat,
            &src,
            DEFAULT_MODELS_DEV_URL,
            Some("\"etag-1\"".into()),
            None,
            parsed,
            "unknown_model:claude-sonnet-6",
            1_700_000_000_000,
        );
        assert!(changed);
        assert!(changes.iter().any(|c| c.tool_id == "claude-code" && c.old_usd_per_million == 3.0 && c.new_usd_per_million == 2.5));
        assert_eq!(cat.tool_rate("claude-code"), 2.50);
    }

    #[test]
    fn matches_variant_and_date_suffixed_models_and_flags_unknown() {
        let cat = embedded_baseline_catalog();
        let (rates, matched) = cat.lookup_model_rates("gemini-4-hydrogen-medium", "google");
        assert!(matched);
        assert_eq!(rates.input_per_m, 1.50);

        let (rates2, matched2) = cat.lookup_model_rates("claude-opus-4-5-20251101", "anthropic");
        assert!(matched2);
        assert_eq!(rates2.input_per_m, 5.00);

        let (_rates3, matched3) = cat.lookup_model_rates("claude-omega-99", "anthropic");
        assert!(!matched3);
    }

    fn rates(input: f64, read: f64, write: f64, read_quoted: bool) -> DynamicModelRates {
        DynamicModelRates {
            input_per_m: input,
            cached_read_per_m: read,
            cache_write_per_m: write,
            output_per_m: input * 5.0,
            cache_read_quoted: read_quoted,
            cache_write_quoted: true,
        }
    }

    fn mix_catalog() -> PricingCatalog {
        let mut cat = embedded_baseline_catalog();
        cat.models = BTreeMap::from([
            ("claude-opus-9".to_string(), rates(5.0, 0.5, 6.25, true)),
            ("gemini-9-pro".to_string(), rates(2.0, 0.2, 2.0, false)),
        ]);
        cat
    }

    #[test]
    fn usage_mix_prices_fresh_and_cache_tokens_at_their_own_rates() {
        let rows = vec![("anthropic".to_string(), "claude-opus-9-high".to_string(), 1_000_000, 8_000_000, 1_000_000)];
        let cat = mix_catalog().with_usage_mix(&rows);
        // (1M x $5 + 8M x $0.50 + 1M x $6.25) / 10M tokens
        assert_eq!(cat.tool_rate("claude-code"), 1.525);
        assert_eq!(cat.tool_rate("claude-desktop"), 1.525);
        // No Cursor logs: it follows the mix across every agent, not a fixed blend.
        assert_eq!(cat.tool_rate("cursor"), 1.525);
        assert!(cat.tools.iter().find(|t| t.id == "claude-code").unwrap().derivation.contains("100.0% of tokens priced"));
    }

    #[test]
    fn usage_mix_leaves_out_guessed_cache_prices_and_unknown_models() {
        let rows = vec![
            ("google".to_string(), "gemini-9-pro".to_string(), 1_000_000, 9_000_000, 0),
            ("google".to_string(), "mystery-model".to_string(), 5_000_000, 0, 0),
        ];
        let cat = mix_catalog().with_usage_mix(&rows);
        // Only the fresh tokens have a real price: 1M of 15M tokens.
        assert_eq!(cat.tool_rate("antigravity"), 2.0);
        let derivation = &cat.tools.iter().find(|t| t.id == "antigravity").unwrap().derivation;
        assert!(derivation.contains("6.7% of tokens priced"), "{derivation}");
    }

    #[test]
    fn usage_mix_keeps_synced_rates_without_local_usage() {
        let cat = mix_catalog();
        assert_eq!(cat.with_usage_mix(&[]).tools, cat.tools);
    }

    #[test]
    fn cache_read_mix_prices_agents_at_what_a_re_read_costs() {
        let rows = vec![("anthropic".to_string(), "claude-opus-9-high".to_string(), 1_000_000, 8_000_000, 1_000_000)];
        let blended = mix_catalog().with_usage_mix(&rows);
        let reads = blended.with_cache_read_mix(&rows);
        // Cache reads are $0.50/M against the $1.525/M blend of fresh, read and write tokens.
        assert_eq!(reads.tool_rate("claude-code"), 0.5);
        assert_eq!(reads.tool_rate("cursor"), 0.5);
        // No local usage: every agent keeps the rate it had.
        assert_eq!(blended.with_cache_read_mix(&[]).tools, blended.tools);
    }

    #[test]
    fn cache_read_mix_never_prices_an_agent_at_another_providers_cache_rate() {
        let rows = vec![
            ("anthropic".to_string(), "claude-opus-9-high".to_string(), 1_000_000, 8_000_000, 1_000_000),
            // Google's cache-read price is not listed for this model.
            ("google".to_string(), "gemini-9-pro".to_string(), 1_000_000, 9_000_000, 0),
        ];
        let blended = mix_catalog().with_usage_mix(&rows);
        let reads = blended.with_cache_read_mix(&rows);
        assert_eq!(reads.tool_rate("antigravity"), blended.tool_rate("antigravity"));
        assert_ne!(reads.tool_rate("antigravity"), 0.5);
        // Agents not tied to a provider still use the priced cache reads across all agents.
        assert_eq!(reads.tool_rate("cursor"), 0.5);
    }

    #[test]
    fn parsers_flag_cache_prices_the_source_did_not_list() {
        let payload = r#"{ "anthropic": { "models": { "claude-opus-9": { "cost": { "input": 5.0, "output": 25.0, "cache_read": 0.5, "cache_write": 6.25 } } } },
                          "google": { "models": { "gemini-9-pro": { "cost": { "input": 2.0, "output": 10.0 } } } } }"#;
        let (_, parsed) = parse_models_dev_payload(payload).unwrap();
        let r = parsed.models["gemini-9-pro"];
        assert!(!r.cache_read_quoted && !r.cache_write_quoted);
        let listed = parsed.models["claude-opus-9"];
        assert!(listed.cache_read_quoted && listed.cache_write_quoted);
    }

    #[test]
    fn legacy_pricing_files_count_cache_as_unlisted_and_refetch_in_full() {
        let dir = std::env::temp_dir().join(format!("airlock-legacy-pricing-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("pricing.json");
        fs::write(&path, r#"{"etag":"\"abc\"","last_modified":"x","checked_at_ms":5,"models":{"claude-opus-9":{"input_per_m":5,"cached_read_per_m":0.5,"cache_write_per_m":6.25,"output_per_m":25}}}"#).unwrap();
        let cat = load_catalog_from(&path);
        let r = cat.models["claude-opus-9"];
        assert!(!r.cache_read_quoted && !r.cache_write_quoted);
        assert!(cat.etag.is_none() && cat.last_modified.is_none() && cat.is_stale(1));

        // Once saved with the flags, it loads as written.
        save_catalog_to(&path, &cat).unwrap();
        let mut flagged = load_catalog_from(&path);
        flagged.models.get_mut("claude-opus-9").unwrap().cache_read_quoted = true;
        save_catalog_to(&path, &flagged).unwrap();
        assert!(load_catalog_from(&path).models["claude-opus-9"].cache_read_quoted);
        let _ = fs::remove_dir_all(&dir);
    }

    const LITELLM_SAMPLE: &str = r#"{
      "sample_spec": { "input_cost_per_token": 0 },
      "claude-sonnet-5-5": { "litellm_provider": "anthropic", "mode": "chat", "input_cost_per_token": 0.000002, "output_cost_per_token": 0.00001, "cache_read_input_token_cost": 0.0000001 },
      "deepseek/deepseek-v4": { "litellm_provider": "deepseek", "mode": "chat", "input_cost_per_token": 0.0000003, "output_cost_per_token": 0.0000012 },
      "openrouter/deepseek/deepseek-v4": { "litellm_provider": "openrouter", "mode": "chat", "input_cost_per_token": 0.0000009, "output_cost_per_token": 0.000003 },
      "xai/grok-5-code": { "litellm_provider": "xai", "mode": "chat", "input_cost_per_token": 0.000001, "output_cost_per_token": 0.000004 },
      "text-embedding-5": { "litellm_provider": "openai", "mode": "embedding", "input_cost_per_token": 0.0000001 }
    }"#;

    #[test]
    fn litellm_keeps_every_provider_and_prefers_the_vendor_listing() {
        let (source, parsed) = parse_litellm_payload(LITELLM_SAMPLE).unwrap();
        assert_eq!(source, "litellm");
        // Providers beyond Anthropic, OpenAI and Google are kept, under the full id and a bare alias.
        assert_eq!(parsed.models["xai/grok-5-code"].input_per_m, 1.0);
        assert_eq!(parsed.models["grok-5-code"].output_per_m, 4.0);
        // The vendor's own listing beats a reseller's for the bare name.
        assert_eq!(parsed.models["deepseek-v4"].input_per_m, 0.3);
        assert_eq!(parsed.models["openrouter/deepseek/deepseek-v4"].input_per_m, 0.9);
        // Non-chat entries and the spec row are skipped.
        assert!(!parsed.models.contains_key("text-embedding-5"));
        assert!(!parsed.models.contains_key("sample_spec"));
        // A models.dev payload is not mistaken for LiteLLM.
        assert!(parse_litellm_payload(r#"{"anthropic":{"models":{}}}"#).is_err());
    }

    #[test]
    fn blend_keeps_litellm_prices_and_models_dev_tool_rates() {
        let (_, litellm) = parse_litellm_payload(LITELLM_SAMPLE).unwrap();
        let (_, models_dev) = parse_models_dev_payload(r#"{
          "anthropic": { "models": {
            "claude-sonnet-5-5": { "release_date": "2026-09-28", "cost": { "input": 9.0, "output": 10.0 } },
            "claude-opus-5-5": { "release_date": "2026-09-22", "cost": { "input": 4.0, "output": 20.0 } }
          } }
        }"#).unwrap();
        let tools = models_dev.tools.clone();
        let blended = blend_catalogs(litellm, models_dev);
        assert_eq!(blended.models["claude-sonnet-5-5"].input_per_m, 2.0, "LiteLLM price wins");
        assert_eq!(blended.models["claude-opus-5-5"].input_per_m, 4.0, "models.dev fills a gap");
        assert_eq!(blended.tools, tools);
    }

    #[test]
    fn new_models_from_any_provider_are_priced_after_a_sync() {
        let mut cat = embedded_baseline_catalog();
        let (_, matched_before) = cat.lookup_model_rates("grok-5-code", "other");
        assert!(!matched_before);
        let (src, parsed) = parse_litellm_payload(LITELLM_SAMPLE).unwrap();
        apply_parsed_update(&mut cat, &src, DEFAULT_LITELLM_URL, None, None, parsed, "unknown_model:grok-5-code", 1);
        let (rates, matched) = cat.lookup_model_rates("openrouter/x-ai/grok-5-code", "other");
        assert!(matched);
        assert_eq!(rates.input_per_m, 1.0);
    }

    #[test]
    fn old_24_hour_catalogs_load_with_the_shorter_recheck() {
        let dir = std::env::temp_dir().join(format!("airlock-pricing-ttl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("pricing.json");
        let mut cat = embedded_baseline_catalog();
        cat.ttl_hours = 24;
        save_catalog_to(&path, &cat).unwrap();
        assert_eq!(load_catalog_from(&path).ttl_hours, DEFAULT_TTL_HOURS);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
