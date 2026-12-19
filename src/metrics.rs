use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::install::AgentStatus;
use crate::output::FormattedOutput;
use crate::shell::{BatchJob, BatchOutput, RunOutput};

const SCHEMA_VERSION: u8 = 1;
const MAX_LEDGER_BYTES: u64 = 8 * 1024 * 1024;
const ROTATE_KEEP_LINES: usize = 2_000;
const HOST_SPILL_CUTOFF_BYTES: u64 = 10_000;
const LOOP_WINDOW_MS: u64 = 5 * 60 * 1_000;
/// The most a native shell tool hands the model from one command: Claude Code's Bash
/// tool stops at 30,000 characters. Output past this never reached the model even
/// without tokenmaxx, so trimming it saves nothing.
pub const HOST_OUTPUT_CAP_B: u64 = 30_000;

/// Compare the result we returned with the measured, individually capped command outputs.
/// Older records have only an aggregate raw size. Exclude web downloads and use one
/// cap for the aggregate because individual command output lengths were not stored.
pub fn event_saved_bytes(e: &MetricEvent) -> u64 {
    let baseline = e.baseline_b.unwrap_or_else(|| {
        e.effective_raw_b.saturating_sub(e.web_raw_b).min(HOST_OUTPUT_CAP_B)
    });
    baseline.saturating_sub(e.sent_b)
}

/// Estimate the direct input tokens removed from tool output. Neither subsequent
/// retransmissions nor hypothetical extra model requests can be observed in this ledger.
fn estimate_tokens(bytes: u64) -> u64 {
    bytes / 4
}

fn apply_direct_savings(totals: &mut MeasuredTotals) {
    let tokens = estimate_tokens(totals.bytes_saved);
    totals.kept_out_tokens = tokens;
    totals.carry_multiplier = 1.0;
    totals.trim_tokens_saved = tokens;
    totals.batch_tokens_saved = 0;
    totals.est_tokens_saved = tokens;
}

/// Estimate the price of the removed input using current input pricing for each client.
/// Fractional token estimates avoid dropping bytes across client and chart boundaries.
fn usd_for_bytes(catalog: &crate::pricing::PricingCatalog, client: &str, bytes: u64) -> f64 {
    bytes as f64 / 4.0 * catalog.tool_rate(client) / 1_000_000.0
}

fn usd_saved<'a>(catalog: &crate::pricing::PricingCatalog, per_client: impl IntoIterator<Item = (&'a str, u64)>) -> f64 {
    per_client
        .into_iter()
        .map(|(client, bytes)| usd_for_bytes(catalog, client, bytes))
        // Not `sum()`: an empty f64 sum is -0.0, which formats as "$-0.00".
        .fold(0.0, |total, usd| total + usd)
}

static ROTATE_TICK: AtomicU64 = AtomicU64::new(0);
static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricEvent {
    pub v: u8,
    pub ts: u64,
    pub client: String,
    pub project: String,
    pub tool: String,
    #[serde(default)]
    pub ops: Vec<String>,
    pub op_sig: String,
    pub jobs: u32,
    pub builtin: u32,
    pub external: u32,
    pub failed: u32,
    pub timed_out: u32,
    pub reaped: u32,
    pub dag: bool,
    pub web_hits: u32,
    pub web_cached: u32,
    pub effective_raw_b: u64,
    /// Actual command output size capped for each command, without downloaded web payloads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_b: Option<u64>,
    /// Identifies a ledger entry even when two invocations have identical metrics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_id: Option<String>,
    pub web_raw_b: u64,
    pub sent_b: u64,
    pub spilled: bool,
    pub host_spill_risk: bool,
    pub ms: u64,
    pub slowest_ms: u64,
    #[serde(default)]
    pub slowest_op: Option<String>,
    #[serde(default)]
    pub secrets_redacted: u32,
    #[serde(default)]
    pub threats_blocked: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TimeWindow {
    #[serde(rename = "24h")]
    H24,
    #[serde(rename = "7d")]
    D7,
    #[serde(rename = "all")]
    All,
}

impl TimeWindow {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "7d" | "week" => Self::D7,
            "all" => Self::All,
            _ => Self::H24,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::H24 => "24h",
            Self::D7 => "7d",
            Self::All => "all",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MeasuredTotals {
    pub events: u64,
    pub commands: u64,
    pub batches: u64,
    pub dag_batches: u64,
    pub turns_avoided: u64,
    pub avg_batch_size: f64,
    pub builtin_jobs: u64,
    pub external_jobs: u64,
    pub builtin_pct: f64,
    pub failed_jobs: u64,
    pub timed_out_jobs: u64,
    pub reaped_helpers: u64,
    pub web_hits: u64,
    pub web_cached: u64,
    pub effective_raw_b: u64,
    pub web_raw_b: u64,
    pub sent_b: u64,
    pub bytes_saved: u64,
    /// Number of events for which an output comparison could be reconstructed.
    pub savings_events: u64,
    pub web_trimmed_b: u64,
    pub shell_trimmed_b: u64,
    pub compression_ratio: f64,
    /// Direct input token estimate using four bytes per token.
    pub est_tokens_saved: u64,
    /// Tokens trimming kept out of context, counted once (`bytes_saved / 4`).
    pub kept_out_tokens: u64,
    /// Legacy JSON field; direct savings always count a single transmission.
    pub carry_multiplier: f64,
    /// Direct input token estimate.
    pub trim_tokens_saved: u64,
    /// Legacy JSON field; unobserved avoided model requests are never billed as savings.
    pub batch_tokens_saved: u64,
    pub median_ms: u64,
    pub p95_ms: u64,
    pub total_exec_ms: u64,
    pub spills: u64,
    pub host_spill_risks: u64,
    pub secrets_redacted: u64,
    pub threats_blocked: u64,
    pub est_usd_saved: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TimeBucket {
    pub start_ms: u64,
    pub end_ms: u64,
    pub events: u64,
    pub commands: u64,
    pub turns_avoided: u64,
    pub bytes_saved: u64,
    pub sent_b: u64,
    pub spills: u64,
    pub failures: u64,
    /// Same method as the totals' `est_tokens_saved`, for this bucket alone.
    pub est_tokens_saved: u64,
    pub est_usd_saved: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClientRow {
    pub id: String,
    pub name: String,
    pub detected: bool,
    pub configured: bool,
    pub last_seen_ms: Option<u64>,
    pub events: u64,
    pub commands: u64,
    pub turns_avoided: u64,
    pub bytes_saved: u64,
    pub avg_ms: u64,
    pub failed: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectRow {
    pub project: String,
    pub events: u64,
    pub commands: u64,
    pub bytes_saved: u64,
    pub effective_raw_b: u64,
    pub sent_b: u64,
    pub fail_pct: f64,
    pub avg_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiagnosticAlert {
    pub severity: &'static str,
    pub kind: &'static str,
    pub title: String,
    pub detail: String,
    pub client: Option<String>,
    pub project: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DashboardSnapshot {
    pub window: &'static str,
    pub now_ms: u64,
    pub client_filter: Option<String>,
    pub project_filter: Option<String>,
    pub total_ledger_events: u64,
    pub filtered_events: u64,
    pub latest_ts: u64,
    pub available_clients: Vec<String>,
    pub available_projects: Vec<String>,
    pub totals: MeasuredTotals,
    pub buckets: Vec<TimeBucket>,
    pub agents: Vec<AgentStatus>,
    pub by_client: Vec<ClientRow>,
    pub by_project: Vec<ProjectRow>,
    pub alerts: Vec<DiagnosticAlert>,
    pub recent: Vec<MetricEvent>,
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn metrics_enabled() -> bool {
    match std::env::var("AIRLOCK_NO_METRICS") {
        Ok(v) => {
            let t = v.trim().to_ascii_lowercase();
            !(t == "1" || t == "true" || t == "yes")
        }
        Err(_) => true,
    }
}

pub fn app_support_dir() -> PathBuf {
    if let Ok(p) = std::env::var("AIRLOCK_HOME") {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            return PathBuf::from(local).join("Airlock");
        }
    }
    #[cfg(target_os = "macos")]
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("Airlock");
        }
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("airlock");
        }
    }
    std::env::temp_dir().join("airlock")
}

pub fn metrics_path() -> PathBuf {
    if let Ok(p) = std::env::var("AIRLOCK_METRICS_PATH") {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    app_support_dir().join("metrics.jsonl")
}

pub fn record_event(event: &MetricEvent) {
    if !metrics_enabled() {
        return;
    }
    record_event_to_path(&metrics_path(), event);
}

pub fn record_event_to_path(path: &Path, event: &MetricEvent) {
    let Ok(_lock) = lock_ledger(path) else {
        return;
    };
    let mut event = event.clone();
    event.event_id = Some(format!(
        "{}-{}-{}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos(),
        TMP_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let Ok(mut line) = serde_json::to_string(&event) else {
        return;
    };
    line.push('\n');
    let Ok(mut f) = OpenOptions::new().read(true).create(true).append(true).open(path) else {
        return;
    };
    // A previous process may have terminated during an append. Keep its torn
    // fragment separate from the new record so readers can still recover the latter.
    if f.metadata().is_ok_and(|meta| meta.len() > 0) {
        let mut last = [0];
        let complete = f.seek(SeekFrom::End(-1)).is_ok()
            && f.read_exact(&mut last).is_ok() && last[0] == b'\n';
        if !complete && f.write_all(b"\n").is_err() {
            return;
        }
    }
    if f.write_all(line.as_bytes()).is_err() {
        return;
    }
    drop(f);
    if ROTATE_TICK.fetch_add(1, Ordering::Relaxed).is_multiple_of(64) {
        maybe_rotate_ledger(path);
    }
}

/// Use a stable sibling lock because the ledger itself is replaced at rotation.
/// Every writer, history sync and reset must hold it for their complete operation.
fn lock_ledger(path: &Path) -> io::Result<File> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".lock");
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(path.with_file_name(name))?;
    file.lock()?;
    Ok(file)
}

fn maybe_rotate_ledger(path: &Path) {
    let Ok(meta) = fs::metadata(path) else {
        return;
    };
    if meta.len() <= MAX_LEDGER_BYTES {
        return;
    }
    // Never remove raw events until their totals have been successfully persisted.
    let (_, persisted) = sync_metric_history(path, None);
    if !persisted {
        return;
    }
    let Ok(raw) = fs::read_to_string(path) else {
        return;
    };
    let valid_lines: Vec<&str> = raw
        .lines()
        .filter(|l| {
            let t = l.trim();
            !t.is_empty() && serde_json::from_str::<MetricEvent>(t).is_ok()
        })
        .collect();
    if valid_lines.len() <= ROTATE_KEEP_LINES {
        return;
    }
    let start = valid_lines.len() - ROTATE_KEEP_LINES;
    let mut trimmed = valid_lines[start..].join("\n");
    trimmed.push('\n');

    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = path.with_file_name(format!(
        "metrics.jsonl.tmp.{}.{seq}",
        std::process::id()
    ));
    if fs::write(&tmp_path, trimmed.as_bytes()).is_ok() && fs::rename(&tmp_path, path).is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
}

pub fn read_events_from_path(path: &Path) -> Vec<MetricEvent> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .filter_map(|line| {
            let t = line.trim();
            if t.is_empty() {
                None
            } else {
                serde_json::from_str::<MetricEvent>(t).ok()
            }
        })
        .collect()
}

pub fn reset_metrics_at_path(path: &Path) -> Result<(), String> {
    let _lock = lock_ledger(path).map_err(|e| format!("failed to lock ledger: {e}"))?;
    let history = metric_history_path(path);
    match fs::remove_file(&history) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("failed to clear metric history: {e}")),
    }
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => fs::write(path, b"").map_err(|e| format!("failed to clear ledger: {e}")),
    }
}

fn metric_history_path(ledger: &Path) -> PathBuf {
    let mut name = ledger.file_name().unwrap_or_default().to_os_string();
    name.push(".days.json");
    ledger.with_file_name(name)
}

fn fnv1a64(s: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in s.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct MetricSlot {
    start_ms: u64,
    client: String,
    project: String,
    events: u64,
    commands: u64,
    turns_avoided: u64,
    bytes_saved: u64,
    #[serde(default)]
    savings_events: u64,
    #[serde(default)]
    web_trimmed_b: u64,
    /// Preserve the superseded measurement for old history without charging it.
    #[serde(default, skip_serializing_if = "is_zero")]
    legacy_bytes_saved: u64,
    sent_b: u64,
    effective_raw_b: u64,
    spills: u64,
    failures: u64,
    secrets_redacted: u64,
    threats_blocked: u64,
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

#[derive(Default, Serialize, Deserialize)]
struct MetricHistory {
    #[serde(default)]
    v: u8,
    #[serde(default)]
    last_hash: u64,
    /// Newest event timestamp already folded. Used when rotation drops the anchor line.
    #[serde(default)]
    max_ts: u64,
    #[serde(default)]
    slots: std::collections::BTreeMap<String, MetricSlot>,
}

/// `None` means the file exists but cannot be parsed. Callers must not replace it.
fn load_metric_history(path: &Path) -> Option<MetricHistory> {
    if !path.is_file() {
        return Some(MetricHistory::default());
    }
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

fn save_metric_history(path: &Path, history: &MetricHistory) -> bool {
    let Ok(json) = serde_json::to_string(history) else {
        return false;
    };
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(
        "{}.tmp.{}.{seq}",
        path.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    let persisted = (|| -> io::Result<()> {
        let mut file = File::create(&tmp)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })().is_ok();
    if !persisted {
        let _ = fs::remove_file(&tmp);
    }
    persisted
}

fn local_hour_start_ms(ts_ms: u64, offset_secs: i32) -> u64 {
    let secs = (ts_ms / 1000) as i64;
    let key = crate::civil_time::hour_key(secs, offset_secs);
    crate::civil_time::hour_start_unix(&key, offset_secs)
        .unwrap_or(secs)
        .max(0) as u64
        * 1000
}

fn add_event_to_history(history: &mut MetricHistory, e: &MetricEvent, offset_secs: i32) {
    let start_ms = local_hour_start_ms(e.ts, offset_secs);
    let key = format!("{start_ms}\u{1}{}\u{1}{}", e.client, e.project);
    let slot = history.slots.entry(key).or_default();
    if slot.client.is_empty() {
        slot.start_ms = start_ms;
        slot.client = e.client.clone();
        slot.project = e.project.clone();
    }
    slot.events += 1;
    slot.commands += e.jobs as u64;
    if e.jobs > 1 {
        slot.turns_avoided += (e.jobs - 1) as u64;
    }
    slot.bytes_saved += event_saved_bytes(e);
    slot.savings_events += 1;
    slot.web_trimmed_b += e.web_raw_b.saturating_sub(e.sent_b).min(event_saved_bytes(e));
    slot.sent_b += e.sent_b;
    slot.effective_raw_b += e.effective_raw_b;
    if e.spilled {
        slot.spills += 1;
    }
    history.max_ts = history.max_ts.max(e.ts);
    slot.failures += e.failed as u64;
    slot.secrets_redacted += e.secrets_redacted as u64;
    slot.threats_blocked += e.threats_blocked as u64;
}

/// Fold ledger lines that are not already in the day history. Rotation keeps the
/// tail of the file, including the last line already folded, so those lines are
/// not counted again and lines that were rotated away stay in the history.
fn sync_metric_history(ledger: &Path, offset_override: Option<i32>) -> (MetricHistory, bool) {
    let raw = match fs::read_to_string(ledger) {
        Ok(raw) => raw,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(_) => return (MetricHistory::default(), false),
    };
    let lines: Vec<&str> = raw.lines().filter(|l| !l.trim().is_empty()).collect();
    let history_path = metric_history_path(ledger);
    if lines.is_empty() && !history_path.is_file() {
        return (MetricHistory::default(), true);
    }
    let Some(mut history) = load_metric_history(&history_path) else {
        return (MetricHistory::default(), false);
    };
    let previous_max_ts = history.max_ts;
    let (start, only_newer) = if history.last_hash == 0 && history.slots.is_empty() {
        (0, false)
    } else if let Some(idx) = lines.iter().rposition(|l| fnv1a64(l) == history.last_hash) {
        (idx + 1, false)
    } else {
        // Rotation dropped the anchor. Fold only events newer than the last one kept.
        (0, true)
    };
    let migrating = history.v < 2;
    if migrating {
        // Older summaries may contain inflated output comparisons. Rebuild savings
        // from retained raw events while preserving all historical activity.
        for slot in history.slots.values_mut() {
            slot.legacy_bytes_saved = slot.bytes_saved;
            slot.bytes_saved = 0;
            slot.savings_events = 0;
            slot.web_trimmed_b = 0;
        }
        for (index, line) in lines.iter().enumerate() {
            if let Ok(ev) = serde_json::from_str::<MetricEvent>(line.trim()) {
                let already_folded = index < start || (only_newer && ev.ts <= previous_max_ts);
                if !already_folded {
                    continue;
                }
                let offset = offset_override
                    .unwrap_or_else(|| crate::civil_time::local_offset_secs((ev.ts / 1000) as i64));
                let hour = local_hour_start_ms(ev.ts, offset);
                let key = format!("{hour}\u{1}{}\u{1}{}", ev.client, ev.project);
                if let Some(slot) = history.slots.get_mut(&key).filter(|slot| slot.savings_events < slot.events) {
                    slot.bytes_saved += event_saved_bytes(&ev);
                    slot.savings_events += 1;
                    slot.web_trimmed_b += ev.web_raw_b.saturating_sub(ev.sent_b).min(event_saved_bytes(&ev));
                }
            }
        }
    }
    if !migrating && start == lines.len() {
        return (history, true);
    }
    for line in &lines[start..] {
        if let Ok(ev) = serde_json::from_str::<MetricEvent>(line.trim()) {
            if only_newer && ev.ts <= previous_max_ts {
                continue;
            }
            let offset = offset_override
                .unwrap_or_else(|| crate::civil_time::local_offset_secs((ev.ts / 1000) as i64));
            add_event_to_history(&mut history, &ev, offset);
        }
    }
    if let Some(last) = lines.iter().rev().find(|line| serde_json::from_str::<MetricEvent>(line.trim()).is_ok()) {
        history.last_hash = fnv1a64(last);
    }
    history.v = 2;
    let persisted = save_metric_history(&history_path, &history);
    (history, persisted)
}

fn slot_overlaps(start_ms: u64, window: TimeWindow, now_ms: u64) -> bool {
    let end_ms = start_ms.saturating_add(60 * 60 * 1_000);
    if start_ms > now_ms {
        return false;
    }
    let cutoff = match window {
        TimeWindow::H24 => now_ms.saturating_sub(24 * 60 * 60 * 1_000),
        TimeWindow::D7 => now_ms.saturating_sub(7 * 24 * 60 * 60 * 1_000),
        TimeWindow::All => 0,
    };
    end_ms > cutoff
}

fn overlay_metric_history(
    snap: &mut DashboardSnapshot,
    history: &MetricHistory,
    window: TimeWindow,
    now_ms: u64,
    client_filter: Option<&str>,
    project_filter: Option<&str>,
) {
    snap.total_ledger_events = history.slots.values().map(|slot| slot.events).sum();
    snap.available_clients.extend(history.slots.values().map(|slot| slot.client.clone()));
    snap.available_clients.sort();
    snap.available_clients.dedup();
    snap.available_projects.extend(history.slots.values().map(|slot| slot.project.clone()));
    snap.available_projects.sort();
    snap.available_projects.dedup();
    let client_filter = client_filter
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
        .map(normalize_client);
    let project_filter = project_filter
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"));
    let slots: Vec<&MetricSlot> = history
        .slots
        .values()
        .filter(|s| slot_overlaps(s.start_ms, window, now_ms))
        .filter(|s| client_filter.as_ref().is_none_or(|c| &s.client == c))
        .filter(|s| project_filter.is_none_or(|p| s.project == p))
        .collect();
    if slots.is_empty() {
        return;
    }
    let catalog = crate::pricing::live_input_catalog();
    if window == TimeWindow::All {
        let earliest = slots.iter().map(|slot| slot.start_ms).min();
        snap.buckets = build_buckets(&[], window, now_ms, earliest, &catalog);
    }
    snap.totals.events = 0;
    snap.totals.commands = 0;
    snap.totals.turns_avoided = 0;
    snap.totals.bytes_saved = 0;
    snap.totals.savings_events = 0;
    snap.totals.web_trimmed_b = 0;
    snap.totals.shell_trimmed_b = 0;
    snap.totals.sent_b = 0;
    snap.totals.effective_raw_b = 0;
    snap.totals.spills = 0;
    snap.totals.failed_jobs = 0;
    snap.totals.secrets_redacted = 0;
    snap.totals.threats_blocked = 0;
    for b in &mut snap.buckets {
        b.events = 0;
        b.commands = 0;
        b.turns_avoided = 0;
        b.bytes_saved = 0;
        b.sent_b = 0;
        b.spills = 0;
        b.failures = 0;
        b.est_tokens_saved = 0;
        b.est_usd_saved = 0.0;
    }
    for s in &slots {
        snap.totals.events += s.events;
        snap.totals.commands += s.commands;
        snap.totals.turns_avoided += s.turns_avoided;
        snap.totals.bytes_saved += s.bytes_saved;
        snap.totals.savings_events += s.savings_events;
        snap.totals.web_trimmed_b += s.web_trimmed_b;
        snap.totals.shell_trimmed_b += s.bytes_saved.saturating_sub(s.web_trimmed_b);
        snap.totals.sent_b += s.sent_b;
        snap.totals.effective_raw_b += s.effective_raw_b;
        snap.totals.spills += s.spills;
        snap.totals.failed_jobs += s.failures;
        snap.totals.secrets_redacted += s.secrets_redacted;
        snap.totals.threats_blocked += s.threats_blocked;
        let idx = if let Some(i) = snap
            .buckets
            .iter()
            .position(|b| s.start_ms >= b.start_ms && s.start_ms < b.end_ms)
        {
            Some(i)
        } else if let Some(i) = snap.buckets.iter().position(|b| s.start_ms < b.start_ms) {
            Some(i)
        } else if snap.buckets.is_empty() {
            None
        } else {
            Some(snap.buckets.len() - 1)
        };
        if let Some(i) = idx {
            let b = &mut snap.buckets[i];
            b.events += s.events;
            b.commands += s.commands;
            b.turns_avoided += s.turns_avoided;
            b.bytes_saved += s.bytes_saved;
            b.est_usd_saved += usd_for_bytes(&catalog, &s.client, s.bytes_saved);
            b.sent_b += s.sent_b;
            b.spills += s.spills;
            b.failures += s.failures;
        }
    }
    snap.filtered_events = snap.totals.events;
    if snap.totals.sent_b > 0 {
        snap.totals.compression_ratio = (snap.totals.effective_raw_b as f64 / snap.totals.sent_b as f64).max(1.0);
    }
    let mut by_client_acc: std::collections::BTreeMap<String, (u64, u64, u64, u64, u64)> =
        std::collections::BTreeMap::new();
    let mut by_project_acc: std::collections::BTreeMap<String, (u64, u64, u64, u64, u64)> =
        std::collections::BTreeMap::new();
    for s in &slots {
        let c = by_client_acc.entry(s.client.clone()).or_default();
        c.0 += s.events;
        c.1 += s.commands;
        c.2 += s.turns_avoided;
        c.3 += s.bytes_saved;
        c.4 += s.failures;
        let p = by_project_acc.entry(s.project.clone()).or_default();
        p.0 += s.events;
        p.1 += s.commands;
        p.2 += s.bytes_saved;
        p.3 += s.effective_raw_b;
        p.4 += s.sent_b;
    }
    let client_totals: Vec<(String, u64)> =
        by_client_acc.iter().map(|(c, v)| (c.clone(), v.3)).collect();
    for row in &mut snap.by_client {
        if let Some(v) = by_client_acc.remove(&row.id) {
            row.events = v.0;
            row.commands = v.1;
            row.turns_avoided = v.2;
            row.bytes_saved = v.3;
            row.failed = v.4;
        } else {
            row.events = 0;
            row.commands = 0;
            row.turns_avoided = 0;
            row.bytes_saved = 0;
            row.failed = 0;
        }
    }
    for (id, v) in by_client_acc {
        snap.by_client.push(ClientRow {
            name: client_display_name(&id),
            id,
            detected: false,
            configured: false,
            last_seen_ms: None,
            events: v.0,
            commands: v.1,
            turns_avoided: v.2,
            bytes_saved: v.3,
            avg_ms: 0,
            failed: v.4,
        });
    }
    snap.by_client.sort_by(|a, b| {
        b.bytes_saved
            .cmp(&a.bytes_saved)
            .then_with(|| b.commands.cmp(&a.commands))
            .then_with(|| a.name.cmp(&b.name))
    });
    let previous_projects = snap.by_project.clone();
    snap.by_project.clear();
    for (project, v) in by_project_acc {
        let prev = previous_projects.iter().find(|row| row.project == project);
        snap.by_project.push(ProjectRow {
            project,
            events: v.0,
            commands: v.1,
            bytes_saved: v.2,
            effective_raw_b: v.3,
            sent_b: v.4,
            fail_pct: prev.map(|row| row.fail_pct).unwrap_or(0.0),
            avg_ms: prev.map(|row| row.avg_ms).unwrap_or(0),
        });
    }
    snap.by_project.sort_by(|a, b| {
        b.commands
            .cmp(&a.commands)
            .then_with(|| b.bytes_saved.cmp(&a.bytes_saved))
            .then_with(|| a.project.cmp(&b.project))
    });

    apply_direct_savings(&mut snap.totals);
    snap.totals.est_usd_saved = usd_saved(&catalog, client_totals.iter().map(|(c, bytes)| (c.as_str(), *bytes)));
    for b in &mut snap.buckets {
        b.est_tokens_saved = estimate_tokens(b.bytes_saved);
    }
}

/// Ledger events plus daily history that survives rotation and midnight.
pub fn snapshot_from_ledger(
    ledger: &Path,
    window: TimeWindow,
    client_filter: Option<&str>,
    project_filter: Option<&str>,
    agents: Vec<AgentStatus>,
    now_ms: u64,
) -> DashboardSnapshot {
    snapshot_from_ledger_with_offset(ledger, window, client_filter, project_filter, agents, now_ms, None)
}

fn snapshot_from_ledger_with_offset(
    ledger: &Path,
    window: TimeWindow,
    client_filter: Option<&str>,
    project_filter: Option<&str>,
    agents: Vec<AgentStatus>,
    now_ms: u64,
    offset_override: Option<i32>,
) -> DashboardSnapshot {
    let lock = lock_ledger(ledger);
    let events = read_events_from_path(ledger);
    let (history, persisted) = if lock.is_ok() {
        sync_metric_history(ledger, offset_override)
    } else {
        (MetricHistory::default(), false)
    };
    drop(lock);
    let mut snap = aggregate(&events, window, client_filter, project_filter, agents, now_ms);
    // When every event is retained, the raw ledger is exact, including the
    // boundaries of rolling windows. Use hourly history only for archived events.
    if history.slots.values().map(|slot| slot.events).sum::<u64>() > events.len() as u64 {
        overlay_metric_history(&mut snap, &history, window, now_ms, client_filter, project_filter);
    }
    if !persisted {
        snap.alerts.push(DiagnosticAlert {
            severity: "warn",
            kind: "metric_history_unavailable",
            title: "Metric history could not be saved".to_string(),
            detail: "Raw records have been retained. Older savings may be unavailable until the history file can be read and saved.".to_string(),
            client: None,
            project: None,
        });
    }
    snap
}

pub fn resolve_mcp_client(raw: &str) -> String {
    let id = resolve_mcp_client_with_env(raw, std::env::vars());
    if id != "other" {
        return id;
    }
    // Hosts such as the Codex app-server and the Claude desktop app start helpers with a scrubbed
    // env and may send no clientInfo; the app that launched this process still says who it is.
    launching_agent().map_or(id, str::to_string)
}

fn launching_agent() -> Option<&'static str> {
    static AGENT: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();
    *AGENT.get_or_init(|| {
        let mut pid = std::process::id() as i32;
        for _ in 0..8 {
            pid = parent_pid(pid)?;
            if pid <= 1 {
                return None;
            }
            if let Some(agent) = agent_from_exe(&exe_path(pid)?) {
                return Some(agent);
            }
        }
        None
    })
}

/// Maps an ancestor's executable path to an agent id by its file name.
fn agent_from_exe(path: &str) -> Option<&'static str> {
    let file = path.rsplit('/').next().unwrap_or(path);
    let low = file.to_ascii_lowercase();
    match file {
        // The Claude Code CLI, including the build the Claude desktop app embeds.
        "claude" => Some("claude-code"),
        "Claude" => Some("claude-desktop"),
        _ if low.starts_with("codex") => Some("codex"),
        _ if low.starts_with("cursor") => Some("cursor"),
        _ if low.starts_with("antigravity") || low == "agy" => Some("antigravity"),
        _ if low.starts_with("opencode") => Some("opencode"),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
fn parent_pid(pid: i32) -> Option<i32> {
    // SAFETY: proc_pidinfo writes at most `size` bytes into a zeroed proc_bsdinfo.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    (n == size).then_some(info.pbi_ppid as i32)
}

#[cfg(target_os = "macos")]
fn exe_path(pid: i32) -> Option<String> {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: proc_pidpath writes at most buf.len() bytes and returns the length written.
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    (n > 0).then(|| String::from_utf8_lossy(&buf[..n as usize]).into_owned())
}

// shortcut: parent-chain attribution is macOS-only; add /proc or Toolhelp lookups if Linux/Windows builds need it.
#[cfg(not(target_os = "macos"))]
fn parent_pid(_pid: i32) -> Option<i32> {
    None
}

#[cfg(not(target_os = "macos"))]
fn exe_path(_pid: i32) -> Option<String> {
    None
}

fn resolve_mcp_client_with_env(
    raw: &str,
    envs: impl IntoIterator<Item = (String, String)>,
) -> String {
    let norm = normalize_client(raw);
    if norm != "other" {
        return norm;
    }
    let vars: Vec<(String, String)> = envs.into_iter().collect();
    let has_prefix = |prefix: &str| {
        vars.iter()
            .any(|(k, _)| k.to_ascii_uppercase().starts_with(prefix))
    };
    if has_prefix("AGY_")
        || has_prefix("ANTIGRAVITY_")
        || vars.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("CHROME_DEVTOOLS_MCP_JS")
                && v.to_ascii_lowercase().contains("antigravity")
        })
    {
        return "antigravity".to_string();
    }
    if has_prefix("CLAUDE_CODE_")
        || vars
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("CLAUDECODE") && v == "1")
    {
        return "claude-code".to_string();
    }
    if has_prefix("CURSOR_") {
        return "cursor".to_string();
    }
    if has_prefix("CODEX_") {
        return "codex".to_string();
    }
    if has_prefix("OPENCODE") {
        return "opencode".to_string();
    }
    "other".to_string()
}

pub fn normalize_client(raw: &str) -> String {
    let low = raw.trim().to_ascii_lowercase();
    if low.is_empty() {
        return "other".to_string();
    }
    if low == "cli" || low == "airlock-cli" {
        return "cli".to_string();
    }
    if low.contains("antigravity") || low == "agy" || low.contains("gemini") {
        return "antigravity".to_string();
    }
    if low.contains("claude-code") || low.contains("claude code") {
        return "claude-code".to_string();
    }
    if low.contains("claude") {
        return "claude-desktop".to_string();
    }
    if low.contains("cursor") {
        return "cursor".to_string();
    }
    if low.contains("codex") {
        return "codex".to_string();
    }
    if low.contains("opencode") {
        return "opencode".to_string();
    }
    "other".to_string()
}

fn client_display_name(id: &str) -> String {
    match id {
        "antigravity" => "Antigravity".to_string(),
        "claude-code" => "Claude Code".to_string(),
        "claude-desktop" => "Claude Desktop".to_string(),
        "cursor" => "Cursor".to_string(),
        "codex" => "Codex CLI".to_string(),
        "opencode" => "OpenCode".to_string(),
        "cli" => "CLI".to_string(),
        _ => "Other".to_string(),
    }
}

pub fn sanitize_project(cwd: Option<&str>) -> String {
    let raw_owned;
    let raw_path = match cwd.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(s) => s,
        None => match std::env::current_dir() {
            Ok(p) => {
                raw_owned = p.to_string_lossy().into_owned();
                &raw_owned
            }
            Err(_) => return "workspace".to_string(),
        },
    };

    let trimmed = raw_path.trim_end_matches(['/', '\\']);
    let leaf = trimmed
        .rsplit(['/', '\\'])
        .next()
        .map(str::trim)
        .unwrap_or("");
    if leaf.is_empty() || (leaf.len() == 2 && leaf.ends_with(':')) {
        return "workspace".to_string();
    }

    let cleaned: String = leaf
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(32)
        .collect();
    if cleaned.is_empty() || cleaned.chars().all(|c| c == '_' || c == '.') {
        "workspace".to_string()
    } else {
        cleaned
    }
}

fn is_env_assignment_tok(tok: &str) -> bool {
    if let Some((name, _)) = tok.split_once('=') {
        !name.is_empty()
            && !name.starts_with('-')
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
    } else {
        false
    }
}

fn clean_verb(raw: &str) -> Option<String> {
    let stripped_quotes = raw.trim_matches(['"', '\'', '`', '(', ')', '{', '}']);
    let leaf = stripped_quotes
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(stripped_quotes);
    let mut low = leaf.to_ascii_lowercase();
    for ext in [".exe", ".cmd", ".bat", ".ps1"] {
        if low.ends_with(ext) && low.len() > ext.len() {
            low.truncate(low.len() - ext.len());
            break;
        }
    }
    let clean: String = low
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        .take(20)
        .collect();
    if clean.is_empty() || clean.starts_with('-') {
        None
    } else {
        Some(clean)
    }
}

fn split_unquoted_commands(cmd: &str) -> Vec<String> {
    let chars: Vec<char> = cmd.chars().collect();
    let mut segs = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        if in_single {
            cur.push(c);
            if c == '\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if c == '\\' && i + 1 < chars.len() {
                cur.push(c);
                cur.push(chars[i + 1]);
                i += 2;
                continue;
            }
            cur.push(c);
            if c == '"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        match c {
            '\'' => {
                in_single = true;
                cur.push(c);
                i += 1;
            }
            '"' => {
                in_double = true;
                cur.push(c);
                i += 1;
            }
            '|' | ';' | '\n' => {
                if !cur.trim().is_empty() {
                    segs.push(std::mem::take(&mut cur));
                } else {
                    cur.clear();
                }
                if c == '|' && i + 1 < chars.len() && chars[i + 1] == '|' {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            '&' if i + 1 < chars.len() && chars[i + 1] == '&' => {
                if !cur.trim().is_empty() {
                    segs.push(std::mem::take(&mut cur));
                } else {
                    cur.clear();
                }
                i += 2;
            }
            _ => {
                cur.push(c);
                i += 1;
            }
        }
    }
    if !cur.trim().is_empty() {
        segs.push(cur);
    }
    segs
}

fn split_unquoted_tokens(seg: &str) -> Vec<String> {
    let chars: Vec<char> = seg.chars().collect();
    let mut toks = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        if in_single {
            cur.push(c);
            if c == '\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if c == '\\' && i + 1 < chars.len() {
                cur.push(c);
                cur.push(chars[i + 1]);
                i += 2;
                continue;
            }
            cur.push(c);
            if c == '"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        if c == '\'' {
            in_single = true;
            cur.push(c);
            i += 1;
        } else if c == '"' {
            in_double = true;
            cur.push(c);
            i += 1;
        } else if c.is_whitespace() {
            if !cur.is_empty() {
                toks.push(std::mem::take(&mut cur));
            }
            i += 1;
        } else {
            cur.push(c);
            i += 1;
        }
    }
    if !cur.is_empty() {
        toks.push(cur);
    }
    toks
}

/// Extracts up to 4 unique primary command verbs without preserving any arguments or paths.
pub fn extract_primary_ops(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for seg in split_unquoted_commands(cmd) {
        for tok in split_unquoted_tokens(&seg) {
            if tok == "!" || tok == "(" || tok == "{" || tok == "&" || is_env_assignment_tok(&tok) {
                continue;
            }
            if matches!(tok.as_str(), "if" | "then" | "else" | "do" | "time" | "command") {
                continue;
            }
            if let Some(verb) = clean_verb(&tok) {
                if seen.insert(verb.clone()) {
                    out.push(verb);
                    if out.len() >= 4 {
                        return out;
                    }
                }
            }
            break;
        }
    }
    out
}

pub fn hash_op_sig(project: &str, cmd: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in project
        .as_bytes()
        .iter()
        .chain(std::iter::once(&0u8))
        .chain(cmd.trim().as_bytes())
    {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

pub fn build_run_event(
    client: &str,
    tool: &str,
    cmd: &str,
    cwd: Option<&str>,
    out: &RunOutput,
    formatted: &FormattedOutput,
) -> MetricEvent {
    let project = sanitize_project(cwd);
    let ops = extract_primary_ops(cmd);
    let op_sig = hash_op_sig(&project, cmd);
    let web_raw_b = out.web_raw_bytes as u64;
    let sent_b = formatted.sent_bytes as u64;
    let effective_raw_b = (formatted.raw_bytes as u64).max(web_raw_b).max(sent_b);
    let baseline_b = ((out.stdout.len() + out.stderr.len()) as u64).min(HOST_OUTPUT_CAP_B);
    let web_hits = out.web_hits.max(usize::from(out.web_tag.is_some())) as u32;
    let slowest_op = ops.first().cloned();
    MetricEvent {
        v: SCHEMA_VERSION,
        ts: now_unix_ms(),
        client: normalize_client(client),
        project,
        tool: tool.to_string(),
        ops,
        op_sig,
        jobs: 1,
        builtin: u32::from(!out.used_external),
        external: u32::from(out.used_external),
        failed: u32::from(out.exit_code != 0 || out.timed_out),
        timed_out: u32::from(out.timed_out),
        reaped: out.reaped_helpers as u32,
        dag: false,
        web_hits,
        web_cached: out.web_cached_hits as u32,
        effective_raw_b,
        baseline_b: Some(baseline_b),
        event_id: None,
        web_raw_b,
        sent_b,
        spilled: formatted.spilled,
        host_spill_risk: sent_b > HOST_SPILL_CUTOFF_BYTES,
        ms: out.elapsed_ms as u64,
        slowest_ms: out.elapsed_ms as u64,
        slowest_op,
        secrets_redacted: 0,
        threats_blocked: 0,
    }
}

pub fn build_batch_event(
    client: &str,
    tool: &str,
    jobs: &[BatchJob],
    batch: &BatchOutput,
    formatted: &FormattedOutput,
) -> MetricEvent {
    let default_cwd = jobs.iter().find_map(|j| j.cwd.as_deref());
    let project = sanitize_project(default_cwd);
    let dag = jobs
        .iter()
        .any(|j| !j.after.is_empty() || !j.after_any.is_empty());

    let mut ops = Vec::new();
    let mut seen_ops = HashSet::new();
    let mut builtin = 0u32;
    let mut external = 0u32;
    let mut failed = 0u32;
    let mut timed_out = 0u32;
    let mut reaped = 0u32;
    let mut web_hits = 0u32;
    let mut web_cached = 0u32;
    let mut web_raw_b = 0u64;
    let mut per_job_raw_sum = 0u64;
    let mut baseline_b = 0u64;
    let mut slowest_ms = 0u64;
    let mut slowest_op: Option<String> = None;
    let mut first_fail_sig_src: Option<(String, &str)> = None;

    for (job, res) in jobs.iter().zip(batch.results.iter()) {
        let job_ops = extract_primary_ops(&job.cmd);
        for op in &job_ops {
            if seen_ops.insert(op.clone()) && ops.len() < 4 {
                ops.push(op.clone());
            }
        }
        match res {
            Ok(o) => {
                if o.used_external {
                    external += 1;
                } else {
                    builtin += 1;
                }
                let is_fail = o.exit_code != 0 || o.timed_out;
                if is_fail {
                    failed += 1;
                    if first_fail_sig_src.is_none() {
                        let jp = sanitize_project(job.cwd.as_deref().or(default_cwd));
                        first_fail_sig_src = Some((jp, job.cmd.as_str()));
                    }
                }
                if o.timed_out {
                    timed_out += 1;
                }
                reaped += o.reaped_helpers as u32;
                let j_web_hits = o.web_hits.max(usize::from(o.web_tag.is_some())) as u32;
                web_hits += j_web_hits;
                web_cached += o.web_cached_hits as u32;
                let j_web_raw = o.web_raw_bytes as u64;
                web_raw_b += j_web_raw;
                let j_out_len = (o.stdout.len() + o.stderr.len()) as u64;
                per_job_raw_sum += j_out_len.max(j_web_raw);
                baseline_b += j_out_len.min(HOST_OUTPUT_CAP_B);
                let j_ms = o.elapsed_ms as u64;
                if j_ms >= slowest_ms {
                    slowest_ms = j_ms;
                    slowest_op = job_ops.first().cloned().or(slowest_op);
                }
            }
            Err(_) => {
                failed += 1;
                if first_fail_sig_src.is_none() {
                    let jp = sanitize_project(job.cwd.as_deref().or(default_cwd));
                    first_fail_sig_src = Some((jp, job.cmd.as_str()));
                }
            }
        }
    }

    let op_sig = match first_fail_sig_src {
        Some((ref fp, cmd)) => hash_op_sig(fp, cmd),
        None => {
            let joined: String = jobs.iter().map(|j| j.cmd.trim()).collect::<Vec<_>>().join(";");
            hash_op_sig(&project, &joined)
        }
    };

    let sent_b = formatted.sent_bytes as u64;
    let effective_raw_b = per_job_raw_sum
        .max(formatted.raw_bytes as u64)
        .max(sent_b);

    MetricEvent {
        v: SCHEMA_VERSION,
        ts: now_unix_ms(),
        client: normalize_client(client),
        project,
        tool: tool.to_string(),
        ops,
        op_sig,
        jobs: jobs.len() as u32,
        builtin,
        external,
        failed,
        timed_out,
        reaped,
        dag,
        web_hits,
        web_cached,
        effective_raw_b,
        baseline_b: Some(baseline_b),
        event_id: None,
        web_raw_b,
        sent_b,
        spilled: formatted.spilled,
        host_spill_risk: sent_b > HOST_SPILL_CUTOFF_BYTES,
        ms: batch.total_elapsed_ms as u64,
        slowest_ms,
        slowest_op,
        secrets_redacted: 0,
        threats_blocked: 0,
    }
}

pub fn build_session_event(
    client: &str,
    action: &str,
    cwd: Option<&str>,
    elapsed_ms: u64,
    sent_b: u64,
    failed: bool,
) -> MetricEvent {
    let project = sanitize_project(cwd);
    let act_clean: String = action
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(12)
        .collect();
    let op = format!("session:{act_clean}");
    let op_sig = hash_op_sig(&project, &op);
    MetricEvent {
        v: SCHEMA_VERSION,
        ts: now_unix_ms(),
        client: normalize_client(client),
        project,
        tool: "session".to_string(),
        ops: vec![op.clone()],
        op_sig,
        jobs: 0,
        builtin: 1,
        external: 0,
        failed: u32::from(failed),
        timed_out: 0,
        reaped: 0,
        dag: false,
        web_hits: 0,
        web_cached: 0,
        effective_raw_b: sent_b,
        baseline_b: Some(sent_b),
        event_id: None,
        web_raw_b: 0,
        sent_b,
        spilled: false,
        host_spill_risk: sent_b > HOST_SPILL_CUTOFF_BYTES,
        ms: elapsed_ms,
        slowest_ms: elapsed_ms,
        slowest_op: Some(op),
        secrets_redacted: 0,
        threats_blocked: 0,
    }
}

pub fn aggregate(
    events: &[MetricEvent],
    window: TimeWindow,
    client_filter: Option<&str>,
    project_filter: Option<&str>,
    agents: Vec<AgentStatus>,
    now_ms: u64,
) -> DashboardSnapshot {
    let cutoff = match window {
        TimeWindow::H24 => now_ms.saturating_sub(24 * 60 * 60 * 1_000),
        TimeWindow::D7 => now_ms.saturating_sub(7 * 24 * 60 * 60 * 1_000),
        TimeWindow::All => 0,
    };

    let c_filter = client_filter
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
        .map(normalize_client);
    let p_filter = project_filter
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
        .map(ToOwned::to_owned);

    let in_window: Vec<&MetricEvent> = events
        .iter()
        .filter(|e| window == TimeWindow::All || e.ts >= cutoff)
        .collect();

    let mut client_set: HashSet<String> = HashSet::new();
    for a in &agents {
        if a.detected || a.configured {
            client_set.insert(a.id.to_string());
        }
    }
    let mut project_set: HashSet<String> = HashSet::new();
    for e in &in_window {
        client_set.insert(e.client.clone());
        project_set.insert(e.project.clone());
    }
    let mut available_clients: Vec<String> = client_set.into_iter().collect();
    available_clients.sort();
    let mut available_projects: Vec<String> = project_set.into_iter().collect();
    available_projects.sort();

    let filtered: Vec<&MetricEvent> = in_window
        .iter()
        .copied()
        .filter(|e| c_filter.as_ref().is_none_or(|c| &e.client == c))
        .filter(|e| p_filter.as_ref().is_none_or(|p| &e.project == p))
        .collect();

    let mut totals = MeasuredTotals::default();
    let mut latencies: Vec<u64> = Vec::with_capacity(filtered.len());
    let mut batch_jobs_sum = 0u64;
    let mut latest_ts = 0u64;

    for e in &filtered {
        totals.events += 1;
        totals.commands += e.jobs as u64;
        if e.tool == "batch" {
            totals.batches += 1;
            batch_jobs_sum += e.jobs as u64;
            if e.dag {
                totals.dag_batches += 1;
            }
        }
        if e.jobs > 1 {
            totals.turns_avoided += (e.jobs - 1) as u64;
        }
        totals.builtin_jobs += e.builtin as u64;
        totals.external_jobs += e.external as u64;
        totals.failed_jobs += e.failed as u64;
        totals.timed_out_jobs += e.timed_out as u64;
        totals.reaped_helpers += e.reaped as u64;
        totals.web_hits += e.web_hits as u64;
        totals.web_cached += e.web_cached as u64;
        totals.effective_raw_b += e.effective_raw_b;
        totals.web_raw_b += e.web_raw_b;
        totals.sent_b += e.sent_b;

        let ev_saved = event_saved_bytes(e);
        totals.bytes_saved += ev_saved;
        totals.savings_events += 1;
        let ev_web_trimmed = e.web_raw_b.saturating_sub(e.sent_b).min(ev_saved);
        totals.web_trimmed_b += ev_web_trimmed;
        totals.shell_trimmed_b += ev_saved.saturating_sub(ev_web_trimmed);

        totals.total_exec_ms += e.ms;
        if e.spilled {
            totals.spills += 1;
        }
        if e.host_spill_risk {
            totals.host_spill_risks += 1;
        }
        totals.secrets_redacted += e.secrets_redacted as u64;
        totals.threats_blocked += e.threats_blocked as u64;
        latencies.push(e.ms);
        latest_ts = latest_ts.max(e.ts);
    }

    if totals.batches > 0 {
        totals.avg_batch_size = batch_jobs_sum as f64 / totals.batches as f64;
    }
    let total_mode_jobs = totals.builtin_jobs + totals.external_jobs;
    if total_mode_jobs > 0 {
        totals.builtin_pct = (totals.builtin_jobs as f64 * 100.0) / total_mode_jobs as f64;
    }
    if totals.sent_b > 0 {
        totals.compression_ratio = (totals.effective_raw_b as f64 / totals.sent_b as f64).max(1.0);
    } else {
        totals.compression_ratio = 1.0;
    }
    apply_direct_savings(&mut totals);

    if !latencies.is_empty() {
        latencies.sort_unstable();
        totals.median_ms = latencies[latencies.len() / 2];
        let p95_idx = (latencies.len() * 95)
            .div_ceil(100)
            .saturating_sub(1)
            .min(latencies.len() - 1);
        totals.p95_ms = latencies[p95_idx].max(totals.median_ms);
    }

    // Rolling time buckets
    let catalog = crate::pricing::live_input_catalog();
    let mut buckets = build_buckets(&filtered, window, now_ms, None, &catalog);
    for b in &mut buckets {
        b.est_tokens_saved = estimate_tokens(b.bytes_saved);
    }

    // Per-client comparison rows (merged with install.rs status)
    #[derive(Default)]
    struct ClientAcc {
        last_seen: Option<u64>,
        events: u64,
        commands: u64,
        turns_avoided: u64,
        bytes_saved: u64,
        ms_sum: u64,
        failed: u64,
    }
    let mut client_map: HashMap<String, ClientAcc> = HashMap::new();
    for e in &filtered {
        let ent = client_map.entry(e.client.clone()).or_default();
        ent.events += 1;
        ent.commands += e.jobs as u64;
        if e.jobs > 1 {
            ent.turns_avoided += (e.jobs - 1) as u64;
        }
        ent.bytes_saved += event_saved_bytes(e);
        ent.ms_sum += e.ms;
        ent.failed += e.failed as u64;
        ent.last_seen = Some(ent.last_seen.map_or(e.ts, |prev| prev.max(e.ts)));
    }
    totals.est_usd_saved = usd_saved(&catalog, client_map.iter().map(|(c, acc)| (c.as_str(), acc.bytes_saved)));
    let agent_lookup: HashMap<&str, &AgentStatus> =
        agents.iter().map(|a| (a.id, a)).collect();

    let mut all_row_ids: HashSet<String> = client_map.keys().cloned().collect();
    for a in &agents {
        if a.detected || a.configured {
            all_row_ids.insert(a.id.to_string());
        }
    }
    let mut by_client: Vec<ClientRow> = all_row_ids
        .into_iter()
        .map(|id| {
            let acc = client_map.remove(&id).unwrap_or_default();
            let agent = agent_lookup.get(id.as_str()).copied();
            ClientRow {
                name: agent
                    .map(|a| a.name.to_string())
                    .unwrap_or_else(|| client_display_name(&id)),
                id,
                detected: agent.is_some_and(|a| a.detected),
                configured: agent.is_some_and(|a| a.configured),
                last_seen_ms: acc.last_seen,
                events: acc.events,
                commands: acc.commands,
                turns_avoided: acc.turns_avoided,
                bytes_saved: acc.bytes_saved,
                avg_ms: acc.ms_sum.checked_div(acc.events).unwrap_or(0),
                failed: acc.failed,
            }
        })
        .collect();
    by_client.sort_by(|a, b| {
        b.bytes_saved
            .cmp(&a.bytes_saved)
            .then_with(|| b.commands.cmp(&a.commands))
            .then_with(|| b.configured.cmp(&a.configured))
            .then_with(|| a.name.cmp(&b.name))
    });

    // Per-project rows (top 12)
    #[derive(Default)]
    struct ProjAcc {
        events: u64,
        commands: u64,
        bytes_saved: u64,
        raw_b: u64,
        sent_b: u64,
        failed: u64,
        total_jobs: u64,
        ms_sum: u64,
    }
    let mut proj_map: HashMap<String, ProjAcc> = HashMap::new();
    for e in &filtered {
        let ent = proj_map.entry(e.project.clone()).or_default();
        ent.events += 1;
        ent.commands += e.jobs as u64;
        ent.bytes_saved += event_saved_bytes(e);
        ent.raw_b += e.effective_raw_b;
        ent.sent_b += e.sent_b;
        ent.failed += e.failed as u64;
        ent.total_jobs += (e.builtin + e.external).max(e.jobs) as u64;
        ent.ms_sum += e.ms;
    }
    let mut by_project: Vec<ProjectRow> = proj_map
        .into_iter()
        .map(|(project, acc)| ProjectRow {
            project,
            events: acc.events,
            commands: acc.commands,
            bytes_saved: acc.bytes_saved,
            effective_raw_b: acc.raw_b,
            sent_b: acc.sent_b,
            fail_pct: if acc.total_jobs > 0 {
                (acc.failed as f64 * 100.0) / acc.total_jobs as f64
            } else {
                0.0
            },
            avg_ms: acc.ms_sum.checked_div(acc.events).unwrap_or(0),
        })
        .collect();
    by_project.sort_by(|a, b| {
        b.commands
            .cmp(&a.commands)
            .then_with(|| b.bytes_saved.cmp(&a.bytes_saved))
            .then_with(|| a.project.cmp(&b.project))
    });
    // Consumers join live workspaces to these rows, including low-activity folders.

    let alerts = detect_alerts(
        events,
        &filtered,
        &totals,
        &agents,
        c_filter.is_some() || p_filter.is_some(),
    );

    let mut recent: Vec<MetricEvent> = filtered.iter().copied().cloned().collect();
    recent.sort_by_key(|a| std::cmp::Reverse(a.ts));
    recent.truncate(50);

    DashboardSnapshot {
        window: window.label(),
        now_ms,
        client_filter: c_filter,
        project_filter: p_filter,
        total_ledger_events: events.len() as u64,
        filtered_events: filtered.len() as u64,
        latest_ts,
        available_clients,
        available_projects,
        totals,
        buckets,
        agents,
        by_client,
        by_project,
        alerts,
        recent,
    }
}

fn build_buckets(
    events: &[&MetricEvent],
    window: TimeWindow,
    now_ms: u64,
    earliest: Option<u64>,
    catalog: &crate::pricing::PricingCatalog,
) -> Vec<TimeBucket> {
    let (count, span_ms, start_ms) = match window {
        TimeWindow::H24 => {
            let hour = 60 * 60 * 1_000u64;
            (24usize, hour, now_ms.saturating_sub(24 * hour))
        }
        TimeWindow::D7 => {
            let day = 24 * 60 * 60 * 1_000u64;
            (7usize, day, now_ms.saturating_sub(7 * day))
        }
        TimeWindow::All => {
            let min_ts = earliest.or_else(|| events.iter().map(|e| e.ts).min()).unwrap_or(now_ms);
            let total_span = now_ms.saturating_sub(min_ts).max(24 * 60 * 60 * 1_000);
            let n = 14usize;
            let step = total_span.div_ceil(n as u64).max(1);
            (n, step, now_ms.saturating_sub(step * n as u64))
        }
    };

    let mut buckets: Vec<TimeBucket> = (0..count)
        .map(|i| {
            let s = start_ms + (i as u64) * span_ms;
            let e = if i + 1 == count { now_ms.max(s + span_ms) } else { s + span_ms };
            TimeBucket {
                start_ms: s,
                end_ms: e,
                events: 0,
                commands: 0,
                turns_avoided: 0,
                bytes_saved: 0,
                sent_b: 0,
                spills: 0,
                failures: 0,
                est_tokens_saved: 0,
                est_usd_saved: 0.0,
            }
        })
        .collect();

    for ev in events {
        if ev.ts < start_ms {
            continue;
        }
        let idx = (((ev.ts - start_ms) / span_ms.max(1)) as usize).min(count - 1);
        let b = &mut buckets[idx];
        b.events += 1;
        b.commands += ev.jobs as u64;
        if ev.jobs > 1 {
            b.turns_avoided += (ev.jobs - 1) as u64;
        }
        let saved = event_saved_bytes(ev);
        b.bytes_saved += saved;
        b.est_usd_saved += usd_for_bytes(catalog, &ev.client, saved);
        b.sent_b += ev.sent_b;
        if ev.spilled || ev.host_spill_risk {
            b.spills += 1;
        }
        b.failures += ev.failed as u64;
    }
    buckets
}

fn detect_alerts(
    all_events: &[MetricEvent],
    filtered: &[&MetricEvent],
    totals: &MeasuredTotals,
    agents: &[AgentStatus],
    has_active_filter: bool,
) -> Vec<DiagnosticAlert> {
    let mut alerts = Vec::new();

    // 1. Failing command retry loops (>= 3 identical failing op_sig within 5 minutes)
    let mut fail_groups: HashMap<&str, Vec<&MetricEvent>> = HashMap::new();
    for e in filtered {
        if e.failed > 0 && !e.op_sig.is_empty() {
            fail_groups.entry(&e.op_sig).or_default().push(e);
        }
    }
    let mut seen_loop_sigs: HashSet<String> = HashSet::new();
    for (sig, mut list) in fail_groups {
        if list.len() < 3 {
            continue;
        }
        list.sort_by_key(|e| e.ts);
        let mut left = 0usize;
        for right in 0..list.len() {
            while list[right].ts.saturating_sub(list[left].ts) > LOOP_WINDOW_MS {
                left += 1;
            }
            let streak = right - left + 1;
            if streak >= 3 && seen_loop_sigs.insert(sig.to_string()) {
                let sample = list[right];
                let verbs = if sample.ops.is_empty() {
                    "command".to_string()
                } else {
                    sample.ops.join(", ")
                };
                alerts.push(DiagnosticAlert {
                    severity: "error",
                    kind: "failure_loop",
                    title: format!("Repeat failure loop ({streak}x in 5m)"),
                    detail: format!(
                        "{} failed {}x running `{verbs}` in {} (sig {}).",
                        client_display_name(&sample.client),
                        list.len(),
                        sample.project,
                        &sig[..sig.len().min(6)]
                    ),
                    client: Some(sample.client.clone()),
                    project: Some(sample.project.clone()),
                });
                break;
            }
        }
    }

    // 2. Host inline spill risks (>10,000 B returned, flagging Antigravity cutoff)
    let agy_risk_count = filtered
        .iter()
        .filter(|e| e.host_spill_risk && e.client == "antigravity")
        .count();
    let other_risk_count = filtered
        .iter()
        .filter(|e| e.host_spill_risk && e.client != "antigravity")
        .count();
    if agy_risk_count > 0 {
        let sample = filtered
            .iter()
            .rfind(|e| e.host_spill_risk && e.client == "antigravity")
            .unwrap();
        alerts.push(DiagnosticAlert {
            severity: "warn",
            kind: "host_spill_risk",
            title: format!("Antigravity >10 KB spill risk ({agy_risk_count}x)"),
            detail: format!(
                "Output exceeded 10,000 B (up to {}). Use `run_batch` (8.8 KB cap) or `--query`/`--lines` to avoid host file spills.",
                fmt_bytes(sample.sent_b)
            ),
            client: Some("antigravity".to_string()),
            project: Some(sample.project.clone()),
        });
    } else if other_risk_count > 0 {
        alerts.push(DiagnosticAlert {
            severity: "warn",
            kind: "host_spill_risk",
            title: format!("Large >10 KB payloads ({other_risk_count}x)"),
            detail: "Payloads over 10,000 B can trigger host context spills. Pass tighter `max_output_bytes` or `fetch --query`.".to_string(),
            client: None,
            project: None,
        });
    }

    // 3. External fallback drag (>35% external spawns with >= 10 commands)
    let total_mode = totals.builtin_jobs + totals.external_jobs;
    if total_mode >= 10 && totals.external_jobs * 100 / total_mode > 35 {
        let mut ext_ops: HashMap<&str, u64> = HashMap::new();
        for e in filtered {
            if e.external > 0 {
                if let Some(op) = e.slowest_op.as_deref() {
                    *ext_ops.entry(op).or_insert(0) += e.slowest_ms.max(1);
                }
            }
        }
        let top_ext = ext_ops
            .into_iter()
            .max_by_key(|(_, ms)| *ms)
            .map(|(op, _)| op.to_string())
            .unwrap_or_else(|| "external tools".to_string());
        let ext_pct = (totals.external_jobs * 100) / total_mode;
        alerts.push(DiagnosticAlert {
            severity: "warn",
            kind: "external_drag",
            title: format!("High external process ratio ({ext_pct}%)"),
            detail: format!(
                "{} external spawns (heaviest: `{top_ext}`). Swap simple searches/reads to built-ins (`rg`, `fd`, `awk`, `jq`, `slice`) where possible.",
                totals.external_jobs
            ),
            client: None,
            project: None,
        });
    }

    // 4. Configured-but-idle agents (never observed in ledger across all history)
    if !has_active_filter {
        let seen_clients: HashSet<&str> = all_events.iter().map(|e| e.client.as_str()).collect();
        for a in agents {
            if a.configured && !seen_clients.contains(a.id) {
                alerts.push(DiagnosticAlert {
                    severity: "info",
                    kind: "configured_idle",
                    title: format!("{} configured — awaiting first call", a.name),
                    detail: "MCP config detected, zero calls recorded yet. Reload MCP or restart that client if you expected live traffic.".to_string(),
                    client: Some(a.id.to_string()),
                    project: None,
                });
            }
        }
    }

    alerts
}

pub fn fmt_bytes(b: u64) -> String {
    if b < 1_024 {
        format!("{b} B")
    } else if b < 1_024 * 1_024 {
        format!("{:.1} KB", b as f64 / 1_024.0)
    } else if b < 1_024 * 1_024 * 1_024 {
        format!("{:.2} MB", b as f64 / (1_024.0 * 1_024.0))
    } else {
        format!("{:.2} GB", b as f64 / (1_024.0 * 1_024.0 * 1_024.0))
    }
}

pub fn format_stats_cli(snap: &DashboardSnapshot) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "airlock stats ({}) — MEASURED ledger + config check\n",
        snap.window
    ));
    out.push_str("=====================================================\n");

    if snap.filtered_events == 0 {
        out.push_str("No recorded airlock events yet in this window.\n");
        out.push_str(&format!("Ledger path: {}\n\n", metrics_path().display()));
    } else {
        let t = &snap.totals;
        out.push_str(&format!(
            "Context output: {} -> {} ({:.1}x smaller; {} estimated avoided input bytes)\n",
            fmt_bytes(t.effective_raw_b),
            fmt_bytes(t.sent_b),
            t.compression_ratio,
            fmt_bytes(t.bytes_saved)
        ));
        out.push_str(&format!(
            "Commands Batched [MEASURED]: {} commands in {} batches ({} additional commands grouped, {:.1}x avg batch, {} DAG)\n",
            t.commands, t.batches, t.turns_avoided, t.avg_batch_size, t.dag_batches
        ));
        out.push_str(&format!(
            "Native Speed    [MEASURED]:  {:.0}% built-in ({} built-in / {} ext) · {}ms median / {}ms p95 · {} web hits ({} cached)\n",
            t.builtin_pct,
            t.builtin_jobs,
            t.external_jobs,
            t.median_ms,
            t.p95_ms,
            t.web_hits,
            t.web_cached
        ));
        if t.reaped_helpers > 0 || t.spills > 0 || t.host_spill_risks > 0 || t.failed_jobs > 0 {
            out.push_str(&format!(
                "Safety & Health [MEASURED]:  {} failed · {} reaped orphans · {} airlock spills · {} >10KB payloads\n",
                t.failed_jobs, t.reaped_helpers, t.spills, t.host_spill_risks
            ));
        }

        // Time is a separate operational estimate; grouped commands are not verified model turns.
        let est_spawn_s = (t.builtin_jobs as f64) * 0.25;
        let est_turn_s = (t.turns_avoided as f64) * 2.5;
        let est_mins = (est_spawn_s + est_turn_s) / 60.0;
        out.push_str(&format!(
            "Input Savings   [ESTIMATED]: ~{} tokens · ~${:.2} (4 bytes/token, current input rates)\n",
            t.est_tokens_saved, t.est_usd_saved
        ));
        out.push_str(&format!(
            "Wait Savings    [ESTIMATED]: ~{:.1}m (250ms/built-in, 2.5s/grouped command)\n",
            est_mins
        ));
        if t.savings_events < t.events {
            out.push_str(&format!("  Savings coverage: {} of {} events have retained output measurements.\n", t.savings_events, t.events));
        }
    }

    if !snap.by_client.is_empty() {
        out.push_str("\nAgents:\n");
        for c in &snap.by_client {
            let cfg = if c.configured {
                "configured"
            } else if c.detected {
                "detected"
            } else {
                "unconfigured"
            };
            out.push_str(&format!(
                "  {:<15} {:<12} {:>5} cmds · {:>4} grouped · {:>9} trimmed · {}ms avg\n",
                c.name,
                format!("[{cfg}]"),
                c.commands,
                c.turns_avoided,
                fmt_bytes(c.bytes_saved),
                c.avg_ms
            ));
        }
    }

    if !snap.by_project.is_empty() {
        out.push_str("\nTop Projects:\n");
        for p in snap.by_project.iter().take(5) {
            out.push_str(&format!(
                "  {:<22} {:>5} cmds · {:>9} trimmed · {:.0}% fail · {}ms avg\n",
                p.project,
                p.commands,
                fmt_bytes(p.bytes_saved),
                p.fail_pct,
                p.avg_ms
            ));
        }
    }

    if !snap.alerts.is_empty() {
        out.push_str("\nDiagnostics Alerts:\n");
        for a in &snap.alerts {
            out.push_str(&format!("  [{}] {}: {}\n", a.severity.to_ascii_uppercase(), a.title, a.detail));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_run_out(stdout: &str, used_ext: bool, exit_code: i32, web_raw: usize, cached: usize) -> RunOutput {
        RunOutput {
            stdout: stdout.to_string(),
            stderr: String::new(),
            exit_code,
            elapsed_ms: 8,
            elapsed_us: 8_000,
            used_builtin: !used_ext,
            used_external: used_ext,
            reaped_helpers: 0,
            timed_out: false,
            web_tag: if web_raw > 0 { Some("web · cached".into()) } else { None },
            hint: None,
            source_ref: None,
            web_raw_bytes: web_raw,
            web_hits: usize::from(web_raw > 0),
            web_cached_hits: cached,
        }
    }

    #[test]
    fn bytes_funnel_no_double_count_for_web_and_shell() {
        // Fetch downloads 146_000 B HTML, distills to 2_400 B body, MCP sends 2_420 B
        let out = mk_run_out(&"a".repeat(2_400), false, 0, 146_000, 1);
        let fmt = FormattedOutput {
            text: "a".repeat(2_420),
            raw_bytes: 2_420,
            sent_bytes: 2_420,
            spilled: false,
        };
        let ev = build_run_event("antigravity", "run", "fetch https://secret.example.com/private?token=abc", Some("C:\\my\\repos\\airlock"), &out, &fmt);
        assert_eq!(ev.web_raw_b, 146_000);
        assert_eq!(ev.effective_raw_b, 146_000, "must not add web_raw_b + raw_bytes");
        assert_eq!(ev.sent_b, 2_420);
        assert_eq!(ev.web_hits, 1);
        assert_eq!(ev.web_cached, 1);

        let snap = aggregate(&[ev], TimeWindow::H24, None, None, Vec::new(), now_unix_ms());
        // Downloaded HTML is not part of the command output that would enter a model.
        assert_eq!(snap.totals.bytes_saved, 0);
        assert_eq!(snap.totals.web_trimmed_b, 0);
        assert_eq!(snap.totals.shell_trimmed_b, 0);
    }

    fn ev_bytes(raw: u64, sent: u64, jobs: u32) -> MetricEvent {
        let output = mk_run_out("ok", false, 0, 0, 0);
        let fmt = FormattedOutput { text: "ok".into(), raw_bytes: 2, sent_bytes: 2, spilled: false };
        let mut e = build_run_event("claude-code", "run", "echo ok", None, &output, &fmt);
        e.effective_raw_b = raw;
        e.baseline_b = None;
        e.sent_b = sent;
        e.jobs = jobs;
        e
    }

    #[test]
    fn saved_bytes_stop_at_what_the_agents_own_shell_would_pass_on() {
        // A 40 MB search the agent's Bash would have cut to 30 KB saved 30 KB, not 40 MB.
        assert_eq!(event_saved_bytes(&ev_bytes(40_000_000, 8_000, 1)), HOST_OUTPUT_CAP_B - 8_000);
        // Old batches have no individual output lengths, so use a single cap.
        assert_eq!(event_saved_bytes(&ev_bytes(200_000, 9_000, 3)), HOST_OUTPUT_CAP_B - 9_000);
        // Under the cap nothing changes.
        assert_eq!(event_saved_bytes(&ev_bytes(12_000, 8_800, 1)), 3_200);
        assert_eq!(event_saved_bytes(&ev_bytes(500, 900, 1)), 0);
    }

    #[test]
    fn direct_savings_never_count_hypothetical_requests_or_retransmissions() {
        let mut t = MeasuredTotals { bytes_saved: 400_000, turns_avoided: 10, ..Default::default() };
        apply_direct_savings(&mut t);
        assert_eq!(t.kept_out_tokens, 100_000);
        assert_eq!(t.carry_multiplier, 1.0);
        assert_eq!(t.trim_tokens_saved, 100_000);
        assert_eq!(t.batch_tokens_saved, 0);
        assert_eq!(t.est_tokens_saved, 100_000);
    }

    #[test]
    fn all_tools_dollars_are_the_sum_of_each_tools_own_dollars() {
        let mut events = Vec::new();
        for (client, raw) in [("antigravity", 90_000), ("claude-code", 40_000), ("other", 25_000)] {
            let mut e = ev_bytes(raw, 1_000, 3);
            e.client = client.to_string();
            events.push(e);
        }
        let now = now_unix_ms();
        let usd = |client: Option<&str>| aggregate(&events, TimeWindow::H24, client, None, Vec::new(), now).totals.est_usd_saved;
        let parts = usd(Some("antigravity")) + usd(Some("claude-code")) + usd(Some("other"));
        assert!((usd(None) - parts).abs() < 1e-9, "{} != {parts}", usd(None));
        // An agent with no activity shows $0.00, not "$-0.00".
        assert!(usd(Some("cursor")).is_sign_positive() && usd(Some("cursor")) == 0.0);
    }

    #[test]
    fn workspace_history_keeps_rows_outside_the_top_twelve() {
        let output = mk_run_out("ok", false, 0, 0, 0);
        let fmt = FormattedOutput {
            text: "ok".into(),
            raw_bytes: 2,
            sent_bytes: 2,
            spilled: false,
        };
        let events: Vec<_> = (0..15)
            .map(|i| {
                let label = format!("project-{i:02}");
                build_run_event("cli", "run", "ls", Some(&label), &output, &fmt)
            })
            .collect();
        let snapshot = aggregate(
            &events,
            TimeWindow::H24, None, None, Vec::new(), now_unix_ms(),
        );
        assert_eq!(snapshot.by_project.len(), 15);
        assert_eq!(snapshot.by_project[14].project, "project-14");
    }

    #[test]
    fn privacy_scrub_strips_full_paths_and_raw_command_args() {
        let project = sanitize_project(Some(r"C:\Users\AliceSecret\repos\my_app\"));
        assert_eq!(project, "my_app");
        assert!(!project.contains("AliceSecret"));
        assert!(!project.contains("Users"));

        let ops = extract_primary_ops(
            "API_KEY=sk-secret123 rg.exe --hidden 'Bearer tok_xyz' C:\\Users\\AliceSecret\\env | head -n 20 && cargo.exe test",
        );
        assert_eq!(ops, vec!["rg", "head", "cargo"]);

        let sig = hash_op_sig(&project, "cat /Users/AliceSecret/.npmrc");
        assert_eq!(sig.len(), 16);
        assert!(!sig.contains("AliceSecret"));
        assert!(!sig.contains("npmrc"));

        let out = mk_run_out("ok\n", false, 0, 0, 0);
        let fmt = FormattedOutput {
            text: "ok\n".into(),
            raw_bytes: 3,
            sent_bytes: 3,
            spilled: false,
        };
        let ev = build_run_event(
            "Antigravity",
            "run",
            "rg SECRET_TOKEN_XYZ C:\\Users\\AliceSecret\\secret.txt",
            Some(r"C:\Users\AliceSecret\work\secret-proj"),
            &out,
            &fmt,
        );
        let line = serde_json::to_string(&ev).unwrap();
        assert!(!line.contains("SECRET_TOKEN_XYZ"));
        assert!(!line.contains("AliceSecret"));
        assert!(!line.contains("secret.txt"));
        assert_eq!(ev.project, "secret-proj");
        assert_eq!(ev.ops, vec!["rg"]);
    }

    #[test]
    fn reader_skips_torn_or_corrupt_jsonl_lines() {
        let tmp = std::env::temp_dir().join(format!("airlock-metrics-corrupt-{}.jsonl", std::process::id()));
        let _ = fs::remove_file(&tmp);

        let out = mk_run_out("ok", false, 0, 0, 0);
        let fmt = FormattedOutput {
            text: "ok".into(),
            raw_bytes: 2,
            sent_bytes: 2,
            spilled: false,
        };
        let ev1 = build_run_event("cli", "cli", "echo ok", Some("F:\\repo\\demo"), &out, &fmt);
        let ev2 = build_run_event("claude-code", "run", "rg foo", Some("F:\\repo\\demo"), &out, &fmt);

        let content = format!(
            "{}\n{{\"v\":1,\"broken_torn_write\":\nnot json at all\n{}\n",
            serde_json::to_string(&ev1).unwrap(),
            serde_json::to_string(&ev2).unwrap()
        );
        fs::write(&tmp, content).unwrap();

        let parsed = read_events_from_path(&tmp);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].client, "cli");
        assert_eq!(parsed[1].client, "claude-code");

        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn loop_detector_flags_three_identical_failures_within_five_minutes() {
        let base_ts = 1_700_000_000_000u64;
        let fail_out = mk_run_out("", true, 1, 0, 0);
        let ok_out = mk_run_out("ok", false, 0, 0, 0);
        let fmt_fail = FormattedOutput {
            text: "err".into(),
            raw_bytes: 3,
            sent_bytes: 3,
            spilled: false,
        };

        // Fail twice inside different batches + once in `run` with the exact same failing sub-command!
        let batch_jobs_1 = vec![
            BatchJob { id: None, cmd: "echo ok".into(), cwd: Some("F:\\w\\projA".into()), timeout_ms: None, after: vec![], after_any: vec![] },
            BatchJob { id: None, cmd: "cargo test --locked".into(), cwd: Some("F:\\w\\projA".into()), timeout_ms: None, after: vec![], after_any: vec![] },
        ];
        let mut e1 = build_batch_event(
            "antigravity",
            "batch",
            &batch_jobs_1,
            &BatchOutput { results: vec![Ok(ok_out.clone()), Ok(fail_out.clone())], total_elapsed_ms: 50 },
            &fmt_fail,
        );
        e1.ts = base_ts;

        let batch_jobs_2 = vec![
            BatchJob { id: None, cmd: "git status".into(), cwd: Some("F:\\w\\projA".into()), timeout_ms: None, after: vec![], after_any: vec![] },
            BatchJob { id: None, cmd: "cargo test --locked".into(), cwd: Some("F:\\w\\projA".into()), timeout_ms: None, after: vec![], after_any: vec![] },
        ];
        let mut e2 = build_batch_event(
            "antigravity",
            "batch",
            &batch_jobs_2,
            &BatchOutput { results: vec![Ok(ok_out), Ok(fail_out.clone())], total_elapsed_ms: 60 },
            &fmt_fail,
        );
        e2.ts = base_ts + 30_000;

        let mut e3 = build_run_event(
            "antigravity",
            "run",
            "cargo test --locked",
            Some("F:\\w\\projA"),
            &fail_out,
            &fmt_fail,
        );
        e3.ts = base_ts + 60_000;

        assert_eq!(e1.op_sig, e2.op_sig);
        assert_eq!(e2.op_sig, e3.op_sig);

        let snap = aggregate(&[e1, e2, e3], TimeWindow::H24, None, None, Vec::new(), base_ts + 90_000);
        assert!(
            snap.alerts.iter().any(|a| a.kind == "failure_loop" && a.severity == "error"),
            "expected failure_loop alert, got {:?}",
            snap.alerts
        );
    }

    #[test]
    fn antigravity_host_spill_risk_alert_triggers_above_10kb() {
        let now = now_unix_ms();
        let out = mk_run_out(&"x".repeat(12_500), false, 0, 0, 0);
        let fmt = FormattedOutput {
            text: "x".repeat(12_500),
            raw_bytes: 12_500,
            sent_bytes: 12_500,
            spilled: false,
        };
        let mut ev = build_run_event("antigravity", "run", "cat big.txt", Some("F:\\w\\projB"), &out, &fmt);
        ev.ts = now - 5_000;
        assert!(ev.host_spill_risk);
        assert!(!ev.spilled);

        let snap = aggregate(&[ev], TimeWindow::H24, None, None, Vec::new(), now);
        assert_eq!(snap.totals.host_spill_risks, 1);
        assert!(snap
            .alerts
            .iter()
            .any(|a| a.kind == "host_spill_risk" && a.client.as_deref() == Some("antigravity")));
    }

    #[test]
    fn rolling_window_buckets_and_cross_filters_match_exact_totals() {
        let now = 2_000_000_000_000u64;
        let out = mk_run_out(&"x".repeat(1_000), false, 0, 0, 0);
        let fmt = FormattedOutput {
            text: "ok\n".into(),
            raw_bytes: 1_000,
            sent_bytes: 200,
            spilled: false,
        };

        let mut old_ev = build_run_event("cli", "cli", "echo old", Some("F:\\r\\alpha"), &out, &fmt);
        old_ev.ts = now - (3 * 24 * 60 * 60 * 1_000); // 3 days ago (outside 24h, inside 7d)

        let mut recent_agy = build_run_event("antigravity", "run", "rg foo", Some("F:\\r\\beta"), &out, &fmt);
        recent_agy.ts = now - 60_000;

        let mut recent_cc = build_run_event("claude-code", "run", "fd .", Some("F:\\r\\alpha"), &out, &fmt);
        recent_cc.ts = now - 30_000;

        let events = vec![old_ev, recent_agy, recent_cc];

        let h24 = aggregate(&events, TimeWindow::H24, None, None, Vec::new(), now);
        assert_eq!(h24.totals.events, 2);
        assert_eq!(h24.buckets.len(), 24);
        assert_eq!(h24.buckets.iter().map(|b| b.bytes_saved).sum::<u64>(), h24.totals.bytes_saved);

        let d7 = aggregate(&events, TimeWindow::D7, None, None, Vec::new(), now);
        assert_eq!(d7.totals.events, 3);
        assert_eq!(d7.buckets.len(), 7);

        let filt_agy = aggregate(&events, TimeWindow::D7, Some("antigravity"), None, Vec::new(), now);
        assert_eq!(filt_agy.totals.events, 1);
        assert_eq!(filt_agy.totals.bytes_saved, 800);
        // Pills keep all active hosts visible even when filtered
        assert!(filt_agy.available_clients.contains(&"claude-code".to_string()));

        let filt_proj = aggregate(&events, TimeWindow::D7, None, Some("alpha"), Vec::new(), now);
        assert_eq!(filt_proj.totals.events, 2);
        assert!(filt_proj.totals.p95_ms >= filt_proj.totals.median_ms);
    }

    #[test]
    fn resolve_mcp_client_detects_antigravity_from_env_when_client_name_is_generic() {
        let agy_env = vec![(
            "AGY_REQUIRE_AUTHENTICATED_UI_BOOTSTRAP".to_string(),
            "1".to_string(),
        )];
        assert_eq!(resolve_mcp_client_with_env("", agy_env.clone()), "antigravity");
        assert_eq!(
            resolve_mcp_client_with_env("mcp-client", agy_env.clone()),
            "antigravity"
        );
        assert_eq!(
            resolve_mcp_client_with_env("claude-code", agy_env),
            "claude-code"
        );

        let chrome_env = vec![(
            "CHROME_DEVTOOLS_MCP_JS".to_string(),
            r"C:\Users\demo\AppData\Local\Programs\antigravity\resources\chrome-devtools-mcp.js"
                .to_string(),
        )];
        assert_eq!(
            resolve_mcp_client_with_env("generic-host", chrome_env),
            "antigravity"
        );
        assert_eq!(
            resolve_mcp_client_with_env("generic-host", Vec::new()),
            "other"
        );
    }

    #[test]
    fn agent_from_exe_names_the_launching_app() {
        let cases = [
            ("/Applications/Claude.app/Contents/MacOS/Claude", Some("claude-desktop")),
            (
                "/Users/demo/Library/Application Support/Claude/claude-code/a/claude.app/Contents/MacOS/claude",
                Some("claude-code"),
            ),
            (
                "/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex",
                Some("codex"),
            ),
            ("/Users/demo/.codex/packages/app-server-daemon/bin/codex", Some("codex")),
            ("/Users/demo/.opencode/bin/opencode", Some("opencode")),
            (
                "/Applications/Cursor.app/Contents/Frameworks/Cursor Helper (Plugin).app/Contents/MacOS/Cursor Helper (Plugin)",
                Some("cursor"),
            ),
            ("/Applications/Antigravity.app/Contents/MacOS/Antigravity", Some("antigravity")),
            ("/bin/zsh", None),
            ("/Applications/Airlock.app/Contents/MacOS/Airlock", None),
        ];
        for (path, want) in cases {
            assert_eq!(agent_from_exe(path), want, "{path}");
        }
    }

    #[test]
    fn extract_primary_ops_respects_quotes_in_paths_regex_and_inline_scripts() {
        assert_eq!(
            extract_primary_ops(
                "\"C:/Users/Demo User/.cargo/bin/cargo.exe\" build --release --offline"
            ),
            vec!["cargo"]
        );
        assert_eq!(
            extract_primary_ops("rg -n 'Sonnet|haiku|opus|gpt4o' src/"),
            vec!["rg"]
        );
        assert_eq!(
            extract_primary_ops("python -c \"import json; p = 1; reqs = 2\""),
            vec!["python"]
        );
        assert_eq!(
            extract_primary_ops("& 'f:/repos/airlock/target/release/airlock.exe' ui"),
            vec!["airlock"]
        );
    }

    #[test]
    fn daily_history_survives_ledger_rotation_across_midnight() {
        let dir = std::env::temp_dir().join(format!("airlock_metrics_days_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let ledger = dir.join("metrics.jsonl");
        let mk = |ts: u64, raw: u64, sent: u64| {
            let out = mk_run_out(&"x".repeat(raw as usize), false, 0, 0, 0);
            let fmt = FormattedOutput {
                text: "ok\n".into(),
                raw_bytes: raw as usize,
                sent_bytes: sent as usize,
                spilled: false,
            };
            let mut ev = build_run_event("claude-code", "run", "echo hi", Some("demo"), &out, &fmt);
            ev.ts = ts;
            ev
        };
        let day1 = crate::civil_time::parse_rfc3339_secs("2026-12-17T23:30:00Z").unwrap() * 1000;
        let day2 = crate::civil_time::parse_rfc3339_secs("2026-12-18T00:30:00Z").unwrap() * 1000;
        let later = crate::civil_time::parse_rfc3339_secs("2026-12-19T12:00:00Z").unwrap() * 1000;
        let e1 = mk(day1, 1_000, 100);
        let e2 = mk(day2, 400, 50);
        let line1 = serde_json::to_string(&e1).unwrap();
        let line2 = serde_json::to_string(&e2).unwrap();
        fs::write(&ledger, format!("{line1}\n{line2}\n")).unwrap();
        let snap = snapshot_from_ledger_with_offset(
            &ledger,
            TimeWindow::All,
            None,
            None,
            Vec::new(),
            later,
            Some(0),
        );
        assert_eq!(snap.totals.events, 2);
        assert_eq!(snap.totals.bytes_saved, event_saved_bytes(&e1) + event_saved_bytes(&e2));
        assert_eq!(
            snap.buckets.iter().map(|b| b.bytes_saved).sum::<u64>(),
            snap.totals.bytes_saved
        );

        // End of the day: the ledger is rotated down to the newest line.
        fs::write(&ledger, format!("{line2}\n")).unwrap();
        let kept = snapshot_from_ledger_with_offset(
            &ledger,
            TimeWindow::All,
            None,
            None,
            Vec::new(),
            later,
            Some(0),
        );
        assert_eq!(kept.totals.events, 2, "rotated ledger must not drop the previous local day");
        assert_eq!(kept.totals.bytes_saved, event_saved_bytes(&e1) + event_saved_bytes(&e2));

        let day3 = crate::civil_time::parse_rfc3339_secs("2026-12-19T11:00:00Z").unwrap() * 1000;
        let e3 = mk(day3, 200, 20);
        let line3 = serde_json::to_string(&e3).unwrap();
        fs::write(&ledger, format!("{line2}\n{line3}\n")).unwrap();
        let grown = snapshot_from_ledger_with_offset(
            &ledger,
            TimeWindow::All,
            None,
            None,
            Vec::new(),
            later,
            Some(0),
        );
        assert_eq!(grown.totals.events, 3);
        assert_eq!(
            grown.totals.bytes_saved,
            event_saved_bytes(&e1) + event_saved_bytes(&e2) + event_saved_bytes(&e3)
        );
        let h24 = snapshot_from_ledger_with_offset(
            &ledger,
            TimeWindow::H24,
            None,
            None,
            Vec::new(),
            later,
            Some(0),
        );
        assert_eq!(h24.totals.events, 1);
        assert_eq!(h24.totals.bytes_saved, event_saved_bytes(&e3));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_folds_events_newer_than_the_dropped_anchor() {
        let dir = std::env::temp_dir().join(format!("airlock_metrics_anchor_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let ledger = dir.join("metrics.jsonl");
        let mk = |ts: u64, raw: u64| {
            let out = mk_run_out(&"x".repeat(raw as usize), false, 0, 0, 0);
            let fmt = FormattedOutput {
                text: "ok\n".into(),
                raw_bytes: raw as usize,
                sent_bytes: 10,
                spilled: false,
            };
            let mut ev = build_run_event("claude-code", "run", "echo hi", Some("demo"), &out, &fmt);
            ev.ts = ts;
            ev
        };
        let t1 = 1_700_000_000_000u64;
        let t2 = t1 + 60_000;
        let t3 = t2 + 3_600_000;
        let e1 = mk(t1, 100);
        let e2 = mk(t2, 200);
        let line1 = serde_json::to_string(&e1).unwrap();
        let line2 = serde_json::to_string(&e2).unwrap();
        fs::write(&ledger, format!("{line1}\n{line2}\n")).unwrap();
        let first = snapshot_from_ledger_with_offset(
            &ledger,
            TimeWindow::All,
            None,
            None,
            Vec::new(),
            t3,
            Some(0),
        );
        assert_eq!(first.totals.events, 2);
        // Rotation kept a newer line and dropped the anchor.
        let e3 = mk(t3, 50);
        fs::write(&ledger, format!("{}\n", serde_json::to_string(&e3).unwrap())).unwrap();
        let kept = snapshot_from_ledger_with_offset(
            &ledger,
            TimeWindow::All,
            None,
            None,
            Vec::new(),
            t3 + 1_000,
            Some(0),
        );
        assert_eq!(kept.totals.events, 3);
        assert_eq!(
            kept.totals.bytes_saved,
            event_saved_bytes(&e1) + event_saved_bytes(&e2) + event_saved_bytes(&e3)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn batch_baseline_caps_each_job_and_excludes_web_downloads() {
        let jobs = vec![
            BatchJob { id: None, cmd: "cat large".into(), cwd: None, timeout_ms: None, after: vec![], after_any: vec![] },
            BatchJob { id: None, cmd: "fetch".into(), cwd: None, timeout_ms: None, after: vec![], after_any: vec![] },
        ];
        let output = BatchOutput {
            results: vec![
                Ok(mk_run_out(&"x".repeat(100_000), false, 0, 0, 0)),
                Ok(mk_run_out(&"x".repeat(100), false, 0, 200_000, 0)),
            ],
            total_elapsed_ms: 10,
        };
        let formatted = FormattedOutput { text: String::new(), raw_bytes: 100_100, sent_bytes: 8_000, spilled: true };
        let event = build_batch_event("claude-code", "batch", &jobs, &output, &formatted);
        assert_eq!(event.baseline_b, Some(HOST_OUTPUT_CAP_B + 100));
        assert_eq!(event_saved_bytes(&event), HOST_OUTPUT_CAP_B + 100 - 8_000);
        let snapshot = aggregate(&[event], TimeWindow::All, None, None, Vec::new(), now_unix_ms());
        assert_eq!(snapshot.totals.est_tokens_saved, (HOST_OUTPUT_CAP_B + 100 - 8_000) / 4);
        let bucket_usd: f64 = snapshot.buckets.iter().map(|b| b.est_usd_saved).sum();
        assert!((bucket_usd - snapshot.totals.est_usd_saved).abs() < 1e-9);
    }

    #[test]
    fn rotation_never_drops_unsaved_history_and_keeps_all_savings() {
        let dir = std::env::temp_dir().join(format!("airlock_metrics_rotation_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let ledger = dir.join("metrics.jsonl");
        let history_path = metric_history_path(&ledger);
        let mut event = ev_bytes(4_000, 1_000, 1);
        event.op_sig = "x".repeat(4_000);
        let count = ROTATE_KEEP_LINES + 100;
        let line = serde_json::to_string(&event).unwrap() + "\n";
        fs::write(&ledger, line.repeat(count)).unwrap();
        assert!(fs::metadata(&ledger).unwrap().len() > MAX_LEDGER_BYTES);
        fs::write(&history_path, "unreadable history").unwrap();
        {
            let _lock = lock_ledger(&ledger).unwrap();
            maybe_rotate_ledger(&ledger);
        }
        assert_eq!(read_events_from_path(&ledger).len(), count);
        fs::remove_file(&history_path).unwrap();
        {
            let _lock = lock_ledger(&ledger).unwrap();
            maybe_rotate_ledger(&ledger);
        }
        assert_eq!(read_events_from_path(&ledger).len(), ROTATE_KEEP_LINES);
        let snapshot = snapshot_from_ledger(&ledger, TimeWindow::All, None, None, Vec::new(), now_unix_ms());
        assert_eq!(snapshot.totals.events, count as u64);
        assert_eq!(snapshot.totals.savings_events, count as u64);
        assert_eq!(snapshot.totals.est_tokens_saved, count as u64 * 750);
        assert_eq!(snapshot.buckets.iter().map(|b| b.bytes_saved).sum::<u64>(), snapshot.totals.bytes_saved);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_history_rebuilds_retained_savings_without_losing_activity() {
        let dir = std::env::temp_dir().join(format!("airlock_metrics_migrate_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let ledger = dir.join("metrics.jsonl");
        let mut archived = ev_bytes(40_000, 2_000, 2);
        archived.ts = 1_700_000_000_000;
        let mut retained = ev_bytes(8_000, 4_000, 1);
        retained.ts = archived.ts + 3_600_000;
        let mut old = MetricHistory { v: 1, ..Default::default() };
        add_event_to_history(&mut old, &archived, 0);
        add_event_to_history(&mut old, &retained, 0);
        let line = serde_json::to_string(&retained).unwrap();
        old.last_hash = fnv1a64(&line);
        assert!(save_metric_history(&metric_history_path(&ledger), &old));
        fs::write(&ledger, format!("{line}\n")).unwrap();
        let snapshot = snapshot_from_ledger_with_offset(&ledger, TimeWindow::All, None, None, Vec::new(), retained.ts + 1000, Some(0));
        assert_eq!(snapshot.totals.events, 2);
        assert_eq!(snapshot.totals.savings_events, 1);
        assert_eq!(snapshot.totals.est_tokens_saved, 1000);
        let again = snapshot_from_ledger_with_offset(&ledger, TimeWindow::All, None, None, Vec::new(), retained.ts + 1000, Some(0));
        assert_eq!(again.totals.est_tokens_saved, 1000);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn duplicate_looking_events_and_torn_tail_are_counted_once_each() {
        let dir = std::env::temp_dir().join(format!("airlock_metrics_duplicates_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let ledger = dir.join("metrics.jsonl");
        let event = ev_bytes(4_000, 1_000, 1);
        record_event_to_path(&ledger, &event);
        let first = snapshot_from_ledger(&ledger, TimeWindow::All, None, None, Vec::new(), now_unix_ms());
        assert_eq!(first.totals.events, 1);
        OpenOptions::new().append(true).open(&ledger).unwrap().write_all(b"{\"torn\":").unwrap();
        record_event_to_path(&ledger, &event);
        let second = snapshot_from_ledger(&ledger, TimeWindow::All, None, None, Vec::new(), now_unix_ms());
        assert_eq!(second.totals.events, 2);
        assert_eq!(second.totals.est_tokens_saved, 1500);
        let _ = fs::remove_dir_all(&dir);
    }
}
