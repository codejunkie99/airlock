use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::approval_ipc::{self, ApprovalDecision, ApprovalRequest};
use crate::metrics;
use crate::redact;

static AUDIT_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProtectionMode {
    #[default]
    Active,
    ReadOnly,
    Strict,
    Paused,
}

impl ProtectionMode {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "active" | "normal" | "sealed" => Ok(Self::Active),
            "read_only" | "readonly" | "read-only" => Ok(Self::ReadOnly),
            "strict" | "lockdown" => Ok(Self::Strict),
            "paused" | "pause" | "off" => Ok(Self::Paused),
            other => Err(format!(
                "unknown protection mode '{other}' (expected active, read_only, strict, or paused)"
            )),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::ReadOnly => "read_only",
            Self::Strict => "strict",
            Self::Paused => "paused",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AllowRule {
    pub id: String,
    #[serde(default)]
    pub scope_project: Option<String>,
    pub pattern: String,
    pub created_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpToolRule {
    pub id: String,
    pub server: String,
    pub tool_pattern: String,
    /// Action: "allow" | "ask" | "deny"
    pub action: String,
}

fn default_kernel_sandbox() -> bool {
    cfg!(target_os = "macos")
}

fn default_auto_checkpoint() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PolicyConfig {
    pub mode: ProtectionMode,
    pub secret_redaction: bool,
    pub prompt_destructive: bool,
    pub guard_force_push: bool,
    pub guard_pipe_to_shell: bool,
    pub guard_sensitive_paths: bool,
    pub allowed_roots: Vec<String>,
    pub allow_rules: Vec<AllowRule>,
    pub pricing_preset: String,
    pub license_key: Option<String>,
    #[serde(default = "default_kernel_sandbox")]
    pub kernel_sandbox: bool,
    #[serde(default)]
    pub require_touch_id_critical: bool,
    #[serde(default = "default_auto_checkpoint")]
    pub auto_checkpoint: bool,
    #[serde(default)]
    pub mcp_tool_rules: Vec<McpToolRule>,
}

impl Default for PolicyConfig {
    fn default() -> Self {
        Self {
            mode: ProtectionMode::Active,
            secret_redaction: true,
            prompt_destructive: true,
            guard_force_push: true,
            guard_pipe_to_shell: true,
            guard_sensitive_paths: true,
            allowed_roots: Vec::new(),
            allow_rules: Vec::new(),
            pricing_preset: "all-tools".to_string(),
            license_key: None,
            kernel_sandbox: default_kernel_sandbox(),
            require_touch_id_critical: false,
            auto_checkpoint: default_auto_checkpoint(),
            mcp_tool_rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RepoPolicySummary {
    pub path: String,
    pub mode_floor: Option<ProtectionMode>,
    pub require_touch_id_for_critical: bool,
    pub kernel_sandbox: bool,
    pub auto_checkpoint: bool,
    pub protected_branches: Vec<String>,
    pub blocked_commands: Vec<String>,
    pub require_approval_tools: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    Safe,
    Mutating,
    High,
    Critical,
}

impl RiskLevel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Safe => "safe",
            Self::Mutating => "mutating",
            Self::High => "high",
            Self::Critical => "critical",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CommandAssessment {
    pub risk_level: RiskLevel,
    pub reasons: Vec<String>,
    pub requires_approval: bool,
    pub hard_block_reason: Option<String>,
    pub matched_rule_id: Option<String>,
    pub suggested_pattern: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEvent {
    pub id: String,
    pub ts: u64,
    pub action: String,
    pub client: String,
    pub project: String,
    pub risk_level: String,
    pub command_preview: String,
    #[serde(default)]
    pub reasons: Vec<String>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub secret_count: u32,
}

pub fn policy_path() -> PathBuf {
    if let Ok(p) = std::env::var("AIRLOCK_POLICY_PATH") {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    metrics::app_support_dir().join("policy.json")
}

pub fn audit_path() -> PathBuf {
    if let Ok(p) = std::env::var("AIRLOCK_AUDIT_PATH") {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    metrics::app_support_dir().join("audit.jsonl")
}

pub fn load_policy() -> PolicyConfig {
    let path = policy_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return PolicyConfig::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_policy(cfg: &PolicyConfig) -> Result<(), String> {
    let path = policy_path();
    save_policy_to(&path, cfg)
}

pub fn save_policy_to(path: &Path, cfg: &PolicyConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("failed to serialize policy: {e}"))?;
    let pid = std::process::id();
    let seq = AUDIT_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!("policy.tmp.{pid}.{seq}.json"));
    fs::write(&tmp, format!("{json}\n"))
        .map_err(|e| format!("failed to write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("failed to replace {}: {e}", path.display())
    })
}

pub fn usd_per_million_tokens(preset: &str) -> f64 {
    match preset.trim().to_ascii_lowercase().as_str() {
        // Tool-wise coding agent presets (primary)
        "all-tools" | "blended" | "auto" => 2.50,
        "claude-code" | "claude-desktop" | "cursor" => 3.00,
        "codex" | "antigravity" => 1.25,
        "windsurf" => 2.00,
        // Legacy aliases preserved for backward-compatible policy.json files
        "claude-opus" | "opus" => 15.0,
        "claude-sonnet" | "sonnet" => 3.0,
        "gpt-5" | "gpt5" | "gpt-4o" => 2.5,
        "gemini-pro" | "gemini" => 1.25,
        _ => 2.50,
    }
}

pub fn project_label_from_cwd(cwd: Option<&Path>) -> String {
    cwd.and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string())
}

pub fn suggest_allow_pattern(cmd: &str) -> String {
    let mut parts = cmd.split_whitespace();
    let first = parts.next().unwrap_or("");
    let second = parts.next();
    match (first, second) {
        ("", _) => String::new(),
        (a, Some(b)) if !b.starts_with('/') && !b.contains('=') => format!("{a} {b}"),
        (a, _) => a.to_string(),
    }
}

fn rule_matches(rule: &AllowRule, cmd: &str, project: &str) -> bool {
    if let Some(ref scope) = rule.scope_project {
        if !scope.is_empty() && !scope.eq_ignore_ascii_case(project) {
            return false;
        }
    }
    let pat = rule.pattern.trim();
    if pat.is_empty() {
        return false;
    }
    let trimmed = cmd.trim();
    trimmed == pat
        || trimmed
            .strip_prefix(pat)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t'))
}

fn looks_like_mutating_command(cmd: &str) -> bool {
    let low = cmd.to_ascii_lowercase();
    // Check output redirection (ignoring /dev/null and 2>&1)
    let stripped_devnull = low
        .replace("2>&1", "")
        .replace(">/dev/null", "")
        .replace("> /dev/null", "");
    if stripped_devnull.contains(" > ") || stripped_devnull.contains(" >> ") {
        return true;
    }
    for segment in low.split(&[';', '|', '&'][..]) {
        let t = segment.trim();
        if t.is_empty() {
            continue;
        }
        let mut words = t.split_whitespace();
        let Some(first) = words.next() else {
            continue;
        };
        let second = words.next().unwrap_or("");
        match first {
            "rm" | "rmdir" | "mv" | "cp" | "mkdir" | "touch" | "chmod" | "chown" | "ln"
            | "truncate" | "tee" | "dd" | "kill" | "pkill" | "killall" => return true,
            "sed" if t.contains(" -i") => return true,
            "git"
                if matches!(
                    second,
                    "commit"
                        | "push"
                        | "reset"
                        | "clean"
                        | "rebase"
                        | "merge"
                        | "cherry-pick"
                        | "checkout"
                        | "switch"
                        | "stash"
                        | "rm"
                        | "mv"
                        | "tag"
                        | "branch"
                ) =>
            {
                if second == "branch" && !t.contains(" -d") && !t.contains(" -D") && !t.contains(" -m") {
                    continue;
                }
                return true;
            }
            "npm" | "pnpm" | "yarn" | "cargo" | "brew"
                if matches!(second, "publish" | "install" | "uninstall" | "add" | "remove") =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

pub fn is_mutating_command(cmd: &str) -> bool {
    looks_like_mutating_command(cmd)
}

fn mode_severity(mode: ProtectionMode) -> u8 {
    match mode {
        ProtectionMode::Paused => 0,
        ProtectionMode::Active => 1,
        ProtectionMode::Strict => 2,
        ProtectionMode::ReadOnly => 3,
    }
}

/// Case-insensitive wildcard matcher supporting `*` (0+ chars) and `?` (1 char).
fn wildcard_match_ci(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().map(|c| c.to_ascii_lowercase()).collect();
    let t: Vec<char> = text.chars().map(|c| c.to_ascii_lowercase()).collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0usize;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(s) = star_idx {
            pi = s + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn strip_toml_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if let Some(q) = quote {
            if q == '"' && escaped {
                escaped = false;
            } else if q == '"' && ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == '#' {
            return &line[..idx];
        }
    }
    line
}

fn toml_bracket_delta(s: &str) -> i32 {
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in s.chars() {
        if let Some(q) = quote {
            if q == '"' && escaped {
                escaped = false;
            } else if q == '"' && ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == '[' {
            depth += 1;
        } else if ch == ']' {
            depth -= 1;
        }
    }
    depth
}

fn parse_toml_string_literal(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        return Some(inner.to_string());
    }
    let inner = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"'))?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

fn parse_toml_string_array(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    let mut chars = inner.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch == '"' || ch == '\'' {
            let quote = ch;
            chars.next();
            let mut val = String::new();
            let mut escaped = false;
            for c in chars.by_ref() {
                if quote == '"' && escaped {
                    match c {
                        '"' => val.push('"'),
                        '\\' => val.push('\\'),
                        'n' => val.push('\n'),
                        'r' => val.push('\r'),
                        't' => val.push('\t'),
                        other => {
                            val.push('\\');
                            val.push(other);
                        }
                    }
                    escaped = false;
                } else if quote == '"' && c == '\\' {
                    escaped = true;
                } else if c == quote {
                    break;
                } else {
                    val.push(c);
                }
            }
            let trimmed_val = val.trim().to_string();
            if !trimmed_val.is_empty() {
                items.push(trimmed_val);
            }
        } else {
            chars.next();
        }
    }
    items
}

fn parse_repo_policy_toml(raw: &str, path: &Path) -> RepoPolicySummary {
    let mut summary = RepoPolicySummary {
        path: path.display().to_string(),
        ..Default::default()
    };
    let clean = raw.strip_prefix('\u{FEFF}').unwrap_or(raw);
    let mut in_firewall = true;
    let mut pending_key: Option<String> = None;
    let mut pending_val = String::new();
    let mut pending_depth = 0i32;

    let mut apply_kv = |key: &str, val: &str| {
        let k = key.trim().trim_matches('"').trim_matches('\'');
        let v = val.trim();
        match k {
            "mode_floor" | "mode" => {
                if let Some(s) = parse_toml_string_literal(v) {
                    if let Ok(mode) = ProtectionMode::parse(&s) {
                        summary.mode_floor = Some(mode);
                    }
                }
            }
            "require_touch_id_for_critical" | "require_touch_id_critical" => {
                if v == "true" {
                    summary.require_touch_id_for_critical = true;
                } else if v == "false" {
                    summary.require_touch_id_for_critical = false;
                }
            }
            "kernel_sandbox" => {
                if v == "true" {
                    summary.kernel_sandbox = true;
                } else if v == "false" {
                    summary.kernel_sandbox = false;
                }
            }
            "auto_checkpoint" => {
                if v == "true" {
                    summary.auto_checkpoint = true;
                } else if v == "false" {
                    summary.auto_checkpoint = false;
                }
            }
            "protected_branches" => {
                summary.protected_branches = parse_toml_string_array(v);
            }
            "blocked_commands" => {
                summary.blocked_commands = parse_toml_string_array(v);
            }
            "require_approval_tools" => {
                summary.require_approval_tools = parse_toml_string_array(v);
            }
            _ => {}
        }
    };

    for raw_line in clean.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if pending_key.is_some() {
            pending_val.push(' ');
            pending_val.push_str(line);
            pending_depth += toml_bracket_delta(line);
            if pending_depth <= 0 {
                if let Some(finished_key) = pending_key.take() {
                    let finished_val = std::mem::take(&mut pending_val);
                    pending_depth = 0;
                    apply_kv(&finished_key, &finished_val);
                }
            }
            continue;
        }
        if let Some(inner) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let section = inner.trim().trim_matches('"').trim_matches('\'');
            in_firewall = section.eq_ignore_ascii_case("firewall");
            continue;
        }
        if !in_firewall {
            continue;
        }
        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        let key = lhs.trim();
        let val = rhs.trim();
        if key.is_empty() || val.is_empty() {
            continue;
        }
        if val.starts_with('[') {
            let delta = toml_bracket_delta(val);
            if delta > 0 {
                pending_key = Some(key.to_string());
                pending_val = val.to_string();
                pending_depth = delta;
                continue;
            }
        }
        apply_kv(key, val);
    }

    summary
}

/// Walks up from `cwd` until the `.git` root (or at most 8 directory levels) looking for `airlock.toml`.
pub fn discover_repo_policy(cwd: Option<&Path>) -> Option<RepoPolicySummary> {
    let start = match cwd {
        Some(p) => p.to_path_buf(),
        None => std::env::current_dir().ok()?,
    };
    let mut cur = if start.is_file() {
        start.parent()?.to_path_buf()
    } else {
        start
    };

    for _ in 0..8 {
        let candidate = cur.join("airlock.toml");
        if candidate.is_file() {
            let raw = fs::read_to_string(&candidate).ok()?;
            return Some(parse_repo_policy_toml(&raw, &candidate));
        }
        if cur.join(".git").exists() {
            break;
        }
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent.to_path_buf();
    }
    None
}

/// Monotonically tightens a global `PolicyConfig` with a discovered `RepoPolicySummary`.
/// Repo policies can only escalate security and can never downgrade mode, set `Paused`, or disable guards.
pub fn merge_repo_policy(global: &PolicyConfig, repo: &RepoPolicySummary) -> PolicyConfig {
    let mut effective = global.clone();
    if let Some(floor) = repo.mode_floor {
        if floor != ProtectionMode::Paused && mode_severity(floor) > mode_severity(effective.mode) {
            effective.mode = floor;
        }
    }
    if repo.require_touch_id_for_critical {
        effective.require_touch_id_critical = true;
    }
    if repo.kernel_sandbox {
        effective.kernel_sandbox = true;
    }
    if repo.auto_checkpoint {
        effective.auto_checkpoint = true;
    }
    effective
}

pub fn load_effective_policy(cwd: Option<&Path>) -> (PolicyConfig, Option<RepoPolicySummary>) {
    let global = load_policy();
    let repo = discover_repo_policy(cwd);
    let effective = match repo.as_ref() {
        Some(r) => merge_repo_policy(&global, r),
        None => global,
    };
    (effective, repo)
}

const DEFAULT_REPO_POLICY_TEMPLATE: &str = r#"# Airlock repository security policy (commit this file to git).
# Monotonic tightening only: settings here can strengthen global Airlock
# protections, but can never weaken or pause them.

[firewall]
# Minimum enforcement mode for this repository: "active", "strict", or "read_only"
mode_floor = "active"

# Require macOS Touch ID confirmation for Critical-risk actions
require_touch_id_for_critical = false

# Enforce macOS Seatbelt kernel sandbox around external commands
kernel_sandbox = true

# Automatically create instant APFS checkpoints before mutating commands
auto_checkpoint = true

# Branches guarded against git push, git branch -D, and git reset
protected_branches = [
  "main",
  "master",
]

# Command patterns that are always hard-blocked in this repository
blocked_commands = [
  "rm -rf /",
]

# MCP tools that always require explicit HUD approval ("server:tool" or "server:*")
require_approval_tools = [
  "postgres:*",
]
"#;

pub fn init_repo_policy(dir: &Path) -> Result<PathBuf, String> {
    let target = dir.join("airlock.toml");
    if target.exists() {
        let existing = fs::read_to_string(&target)
            .map_err(|e| format!("failed to read existing {}: {e}", target.display()))?;
        if !existing.trim().is_empty() {
            return Err(format!(
                "{} already exists and is non-empty",
                target.display()
            ));
        }
    }
    fs::create_dir_all(dir)
        .map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
    fs::write(&target, DEFAULT_REPO_POLICY_TEMPLATE)
        .map_err(|e| format!("failed to write {}: {e}", target.display()))?;
    Ok(target)
}

fn is_cmd_delim(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b';' | b'&' | b'|' | b')' | b'(' | b'"' | b'\'')
}

fn matches_blocked_command(cmd: &str, pattern: &str) -> bool {
    let pat = pattern.trim();
    if pat.is_empty() {
        return false;
    }
    if pat.contains('*') || pat.contains('?') {
        if wildcard_match_ci(pat, cmd.trim()) {
            return true;
        }
        return cmd
            .split([';', '|', '&', '\n'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .any(|seg| wildcard_match_ci(pat, seg));
    }
    let cmd_low = cmd.to_ascii_lowercase();
    let pat_low = pat.to_ascii_lowercase();
    let bytes = cmd_low.as_bytes();
    let pat_bytes = pat_low.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = cmd_low[start..].find(&pat_low) {
        let idx = start + rel;
        let end = idx + pat_bytes.len();
        let before_ok = idx == 0 || is_cmd_delim(bytes[idx - 1]);
        let after_ok = end == bytes.len()
            || is_cmd_delim(bytes[end])
            || (pat_bytes.last() == Some(&b'/') && bytes[end] == b'*');
        if before_ok && after_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

fn strip_branch_ref_prefix(raw: &str) -> &str {
    let trimmed = raw
        .trim()
        .trim_matches(['"', '\''])
        .trim_start_matches('+');
    if let Some(rest) = trimmed.strip_prefix("refs/heads/") {
        return rest;
    }
    if let Some(rest) = trimmed.strip_prefix("refs/remotes/") {
        if let Some((_, branch)) = rest.split_once('/') {
            return branch;
        }
        return rest;
    }
    trimmed
}

fn branch_matches_protected(
    candidate: &str,
    protected: &[String],
    allow_remote_prefix: bool,
) -> Option<String> {
    let clean = strip_branch_ref_prefix(candidate);
    if clean.is_empty() {
        return None;
    }
    let no_rev = clean.split(['~', '^']).next().unwrap_or(clean);
    let mut variants = vec![no_rev];
    if allow_remote_prefix {
        if let Some((remote, rest)) = no_rev.split_once('/') {
            if !rest.is_empty() && matches!(remote, "origin" | "upstream") {
                variants.push(rest);
            }
        }
    }
    for branch in protected {
        let b = branch.trim();
        if b.is_empty() {
            continue;
        }
        if variants.iter().any(|v| {
            if b.contains('*') || b.contains('?') {
                wildcard_match_ci(b, v)
            } else {
                *v == b
            }
        }) {
            return Some(b.to_string());
        }
    }
    None
}

fn matches_protected_branch_cmd(cmd: &str, protected_branches: &[String]) -> Option<String> {
    if protected_branches.is_empty() {
        return None;
    }
    for segment in cmd.split([';', '|', '&', '\n']) {
        let tokens: Vec<&str> = segment.split_whitespace().collect();
        let mut i = 0usize;
        while i < tokens.len()
            && (tokens[i] == "sudo" || tokens[i] == "command" || tokens[i].contains('='))
        {
            i += 1;
        }
        if tokens.get(i).copied() != Some("git") {
            continue;
        }
        i += 1;
        // Skip global git flags such as `-C <dir>`, `-c <k=v>`, `--git-dir <p>`
        while i < tokens.len() && tokens[i].starts_with('-') {
            let flag = tokens[i];
            i += 1;
            if matches!(flag, "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace")
                && i < tokens.len()
            {
                i += 1;
            }
        }
        let Some(&subcmd) = tokens.get(i) else {
            continue;
        };
        let args = &tokens[i + 1..];

        match subcmd {
            "push" => {
                let mut pos: Vec<&str> = Vec::new();
                let mut j = 0usize;
                while j < args.len() {
                    let tok = args[j];
                    if tok == "--" {
                        pos.extend_from_slice(&args[j + 1..]);
                        break;
                    }
                    if tok.starts_with('-') {
                        if matches!(
                            tok,
                            "-o" | "--push-option" | "--receive-pack" | "--exec" | "--repo"
                        ) {
                            j += 2;
                        } else {
                            j += 1;
                        }
                        continue;
                    }
                    pos.push(tok);
                    j += 1;
                }
                let refspecs: &[&str] = if pos.len() >= 2 && !pos[0].contains(':') {
                    &pos[1..]
                } else {
                    &pos[..]
                };
                for spec in refspecs {
                    let clean_spec = spec.trim_matches('"').trim_matches('\'');
                    let target = if let Some((src, dst)) = clean_spec.split_once(':') {
                        if dst.is_empty() {
                            src
                        } else {
                            dst
                        }
                    } else {
                        clean_spec
                    };
                    if let Some(matched) =
                        branch_matches_protected(target, protected_branches, false)
                    {
                        return Some(matched);
                    }
                }
            }
            "branch" => {
                let mut destructive_flag = false;
                let mut pos: Vec<&str> = Vec::new();
                for &tok in args {
                    if tok == "--" {
                        break;
                    }
                    if let Some(short) = tok.strip_prefix('-').filter(|s| !s.starts_with('-')) {
                        if short.contains('D')
                            || short.contains('d')
                            || short.contains('M')
                            || short.contains('f')
                        {
                            destructive_flag = true;
                        }
                    } else if matches!(tok, "--delete" | "--force" | "--move") {
                        destructive_flag = true;
                    } else if !tok.starts_with('-') {
                        pos.push(tok);
                    }
                }
                if destructive_flag {
                    for tok in pos {
                        if let Some(matched) =
                            branch_matches_protected(tok, protected_branches, false)
                        {
                            return Some(matched);
                        }
                    }
                }
            }
            "reset" => {
                for &tok in args {
                    if tok == "--" {
                        break;
                    }
                    if tok.starts_with('-') {
                        continue;
                    }
                    if let Some(matched) =
                        branch_matches_protected(tok, protected_branches, true)
                    {
                        return Some(matched);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

#[allow(dead_code)]
pub fn classify_command(
    cmd: &str,
    cwd: Option<&Path>,
    policy: &PolicyConfig,
) -> CommandAssessment {
    classify_command_with_repo(cmd, cwd, policy, None)
}

pub fn classify_command_with_repo(
    cmd: &str,
    cwd: Option<&Path>,
    policy: &PolicyConfig,
    repo: Option<&RepoPolicySummary>,
) -> CommandAssessment {
    let suggested = suggest_allow_pattern(cmd);

    // 0. Repository airlock.toml hard-blocked commands always take precedence
    if let Some(r) = repo {
        if let Some(pat) = r
            .blocked_commands
            .iter()
            .find(|p| matches_blocked_command(cmd, p))
        {
            return CommandAssessment {
                risk_level: RiskLevel::Critical,
                reasons: vec![format!("Blocked by repository airlock.toml rule '{pat}'")],
                requires_approval: false,
                hard_block_reason: Some(format!(
                    "[blocked by repository airlock.toml: '{pat}' is disallowed]"
                )),
                matched_rule_id: None,
                suggested_pattern: suggested,
            };
        }
    }

    if policy.mode == ProtectionMode::Paused {
        return CommandAssessment {
            risk_level: RiskLevel::Safe,
            reasons: Vec::new(),
            requires_approval: false,
            hard_block_reason: None,
            matched_rule_id: None,
            suggested_pattern: suggested,
        };
    }

    let protected_branch_hit = repo
        .and_then(|r| matches_protected_branch_cmd(cmd, &r.protected_branches));

    let project = project_label_from_cwd(cwd);
    if protected_branch_hit.is_none() {
        if let Some(rule) = policy.allow_rules.iter().find(|r| rule_matches(r, cmd, &project)) {
            return CommandAssessment {
                risk_level: RiskLevel::Safe,
                reasons: vec![format!("Allowlisted by rule '{}'", rule.pattern)],
                requires_approval: false,
                hard_block_reason: None,
                matched_rule_id: Some(rule.id.clone()),
                suggested_pattern: suggested,
            };
        }
    }

    let low = cmd.to_ascii_lowercase();
    let mut risk = RiskLevel::Safe;
    let mut reasons = Vec::new();

    if let Some(branch) = protected_branch_hit {
        risk = risk.max(RiskLevel::Critical);
        reasons.push(format!(
            "Targets protected git branch '{branch}' from repository airlock.toml"
        ));
    }

    // 1. Destructive / privilege escalation checks
    if policy.prompt_destructive {
        let destructive_rm = (low.contains("rm ") || low.starts_with("rm\t"))
            && (low.contains(" -rf")
                || low.contains(" -fr")
                || low.contains(" -r ")
                || low.contains(" --recursive"));
        if destructive_rm {
            risk = risk.max(RiskLevel::Critical);
            reasons.push("Recursive file deletion (rm -r/-rf)".to_string());
        }
        if low.contains("sudo ") || low.starts_with("sudo ") {
            risk = risk.max(RiskLevel::Critical);
            reasons.push("Privilege escalation via sudo".to_string());
        }
        if low.contains("git reset --hard") || low.contains("git clean -f") || low.contains("git clean -df") || low.contains("git clean -fd") {
            risk = risk.max(RiskLevel::High);
            reasons.push("Destructive git working-tree wipe".to_string());
        }
        if low.contains("chmod 777") || low.contains("chmod -r 777") {
            risk = risk.max(RiskLevel::High);
            reasons.push("World-writable permission change (chmod 777)".to_string());
        }
        if low.contains("dd if=") || low.contains("mkfs") || low.contains("diskutil erase") {
            risk = risk.max(RiskLevel::Critical);
            reasons.push("Raw disk or filesystem destructive utility".to_string());
        }
        if low.contains("launchctl ") || low.contains("osascript ") {
            risk = risk.max(RiskLevel::High);
            reasons.push("macOS system automation / daemon control".to_string());
        }
    }

    // 2. Force-push guard
    if policy.guard_force_push
        && low.contains("git push")
        && (low.contains(" --force") || low.contains(" -f") || low.ends_with(" -f"))
    {
        risk = risk.max(RiskLevel::Critical);
        reasons.push("Git force push rewrites remote history".to_string());
    }

    // 3. Pipe-to-shell guard
    if policy.guard_pipe_to_shell
        && (low.contains("curl ") || low.contains("wget "))
        && (low.contains("| sh")
            || low.contains("|sh")
            || low.contains("| bash")
            || low.contains("|bash")
            || low.contains("| zsh")
            || low.contains("|zsh"))
    {
        risk = risk.max(RiskLevel::Critical);
        reasons.push("Remote script piped directly into shell".to_string());
    }

    // 4. Sensitive paths / keychain guard
    if policy.guard_sensitive_paths {
        let sensitive_markers = [
            "/.ssh",
            "~/.ssh",
            "/.aws",
            "~/.aws",
            "/.gnupg",
            "~/.gnupg",
            "/etc/sudoers",
            "security find-generic-password",
            "security dump-keychain",
            "/library/keychains",
            "id_rsa",
            "id_ed25519",
        ];
        if sensitive_markers.iter().any(|m| low.contains(m)) {
            risk = risk.max(RiskLevel::Critical);
            reasons.push("Access to sensitive credentials or macOS Keychain".to_string());
        }
    }

    // 5. Workspace allowed_roots check
    if !policy.allowed_roots.is_empty() {
        if let Some(dir) = cwd {
            let canon_cwd = crate::shell::canonicalize_clean(dir).unwrap_or_else(|_| dir.to_path_buf());
            let inside_any = policy.allowed_roots.iter().any(|r| {
                let rp = PathBuf::from(r);
                let canon_r = crate::shell::canonicalize_clean(&rp).unwrap_or(rp);
                canon_cwd.starts_with(&canon_r)
            });
            if !inside_any {
                risk = risk.max(RiskLevel::High);
                reasons.push("Working directory is outside configured workspace roots".to_string());
            }
        }
    }

    // 6. Read-only mode enforcement
    let is_mutating = looks_like_mutating_command(cmd);
    if policy.mode == ProtectionMode::ReadOnly && (is_mutating || risk >= RiskLevel::High) {
        if reasons.is_empty() {
            reasons.push("Mutating command blocked while Airlock is in Read-Only mode".to_string());
        }
        return CommandAssessment {
            risk_level: risk.max(RiskLevel::Mutating),
            reasons,
            requires_approval: false,
            hard_block_reason: Some(
                "[blocked by Airlock Read-Only mode: mutating commands are disabled]".to_string(),
            ),
            matched_rule_id: None,
            suggested_pattern: suggested,
        };
    }

    let requires_approval = risk >= RiskLevel::High
        || (policy.mode == ProtectionMode::Strict && is_mutating);

    if requires_approval && reasons.is_empty() {
        reasons.push("Mutating command requires approval in Strict mode".to_string());
    }

    CommandAssessment {
        risk_level: if is_mutating && risk == RiskLevel::Safe {
            RiskLevel::Mutating
        } else {
            risk
        },
        reasons,
        requires_approval,
        hard_block_reason: None,
        matched_rule_id: None,
        suggested_pattern: suggested,
    }
}

fn tokenize_identifier(ident: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;

    for ch in ident.chars() {
        if ch.is_ascii_alphanumeric() {
            if ch.is_ascii_uppercase() && prev_lower && !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            prev_lower = ch.is_ascii_lowercase();
            cur.push(ch.to_ascii_lowercase());
        } else {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn collect_json_strings(val: &serde_json::Value, out: &mut Vec<String>) {
    match val {
        serde_json::Value::String(s) => out.push(s.clone()),
        serde_json::Value::Array(arr) => {
            for item in arr {
                collect_json_strings(item, out);
            }
        }
        serde_json::Value::Object(map) => {
            for v in map.values() {
                collect_json_strings(v, out);
            }
        }
        _ => {}
    }
}

fn contains_upper_word(haystack_upper: &str, word_upper: &str) -> bool {
    let bytes = haystack_upper.as_bytes();
    let wlen = word_upper.len();
    let mut start = 0usize;
    while let Some(rel) = haystack_upper[start..].find(word_upper) {
        let idx = start + rel;
        let end = idx + wlen;
        let before_ok = idx == 0 || !(bytes[idx - 1].is_ascii_alphanumeric() || bytes[idx - 1] == b'_');
        let after_ok = end == bytes.len() || !(bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_');
        if before_ok && after_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

fn mcp_rule_matches(rule: &McpToolRule, server: &str, tool: &str) -> bool {
    let srv_pat = rule.server.trim();
    let tool_pat = rule.tool_pattern.trim();
    if srv_pat.is_empty() || tool_pat.is_empty() {
        return false;
    }
    wildcard_match_ci(srv_pat, server.trim()) && wildcard_match_ci(tool_pat, tool.trim())
}

fn repo_tool_spec_matches(spec: &str, server: &str, tool: &str) -> bool {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Some((srv_pat, tool_pat)) = trimmed
        .split_once(':')
        .or_else(|| trimmed.split_once('/'))
    {
        wildcard_match_ci(srv_pat.trim(), server.trim())
            && wildcard_match_ci(tool_pat.trim(), tool.trim())
    } else {
        wildcard_match_ci(trimmed, tool.trim())
    }
}

pub fn classify_mcp_tool_call(
    server: &str,
    tool: &str,
    args: &serde_json::Value,
    policy: &PolicyConfig,
    repo: Option<&RepoPolicySummary>,
) -> CommandAssessment {
    let suggested = format!("{server}:{tool}");
    if policy.mode == ProtectionMode::Paused {
        return CommandAssessment {
            risk_level: RiskLevel::Safe,
            reasons: Vec::new(),
            requires_approval: false,
            hard_block_reason: None,
            matched_rule_id: None,
            suggested_pattern: suggested,
        };
    }

    // 1. Explicit deny rule always hard-blocks
    if let Some(deny_rule) = policy.mcp_tool_rules.iter().find(|r| {
        r.action.trim().eq_ignore_ascii_case("deny") && mcp_rule_matches(r, server, tool)
    }) {
        return CommandAssessment {
            risk_level: RiskLevel::Critical,
            reasons: vec![format!(
                "MCP tool '{server}:{tool}' denied by rule '{}'",
                deny_rule.id
            )],
            requires_approval: false,
            hard_block_reason: Some(format!(
                "[blocked by Airlock MCP policy: '{server}:{tool}' is denied by rule '{}']",
                deny_rule.id
            )),
            matched_rule_id: Some(deny_rule.id.clone()),
            suggested_pattern: suggested,
        };
    }

    let ask_rule = policy.mcp_tool_rules.iter().find(|r| {
        r.action.trim().eq_ignore_ascii_case("ask") && mcp_rule_matches(r, server, tool)
    });
    let allow_rule = policy.mcp_tool_rules.iter().find(|r| {
        r.action.trim().eq_ignore_ascii_case("allow") && mcp_rule_matches(r, server, tool)
    });
    let repo_requires_approval = repo.is_some_and(|r| {
        r.require_approval_tools
            .iter()
            .any(|spec| repo_tool_spec_matches(spec, server, tool))
    });

    let mut risk = RiskLevel::Safe;
    let mut is_mutating = false;
    let mut reasons = Vec::new();

    // 2. Classify tool name tokens
    const DESTRUCTIVE_TOKENS: &[&str] = &[
        "delete", "drop", "destroy", "remove", "truncate", "merge", "force", "push", "exec",
        "execute", "run", "publish", "deploy", "pay", "transfer", "charge",
    ];
    const MUTATING_TOKENS: &[&str] = &[
        "write", "create", "update", "post", "send", "put", "patch", "insert", "edit", "set",
        "add", "modify", "commit", "close", "archive",
    ];

    let tokens = tokenize_identifier(tool);
    if let Some(tok) = tokens
        .iter()
        .find(|t| DESTRUCTIVE_TOKENS.contains(&t.as_str()))
    {
        risk = risk.max(RiskLevel::Critical);
        is_mutating = true;
        reasons.push(format!(
            "Destructive or high-impact MCP tool '{server}:{tool}' (matched '{tok}')"
        ));
    } else if let Some(tok) = tokens
        .iter()
        .find(|t| MUTATING_TOKENS.contains(&t.as_str()))
    {
        risk = risk.max(RiskLevel::Mutating);
        is_mutating = true;
        reasons.push(format!(
            "Mutating MCP tool '{server}:{tool}' (matched '{tok}')"
        ));
    }

    // 3. Inspect string arguments for destructive SQL or shell commands
    let mut arg_strings = Vec::new();
    collect_json_strings(args, &mut arg_strings);
    let mut destructive_sql_hit: Option<&'static str> = None;
    let mut mutating_sql_hit = false;
    let mut destructive_shell_hit = false;

    for raw_val in &arg_strings {
        let collapsed_upper: String = raw_val
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_uppercase();
        for kw in [
            "DROP TABLE",
            "DROP DATABASE",
            "DROP SCHEMA",
            "DROP INDEX",
            "DROP VIEW",
            "DELETE FROM",
            "ALTER TABLE",
        ] {
            if contains_upper_word(&collapsed_upper, kw) {
                destructive_sql_hit = Some(kw);
                break;
            }
        }
        if destructive_sql_hit.is_none() && contains_upper_word(&collapsed_upper, "TRUNCATE") {
            destructive_sql_hit = Some("TRUNCATE");
        }
        if contains_upper_word(&collapsed_upper, "INSERT INTO")
            || contains_upper_word(&collapsed_upper, "CREATE TABLE")
            || (contains_upper_word(&collapsed_upper, "GRANT")
                && contains_upper_word(&collapsed_upper, "TO"))
            || (contains_upper_word(&collapsed_upper, "REVOKE")
                && contains_upper_word(&collapsed_upper, "FROM"))
            || (contains_upper_word(&collapsed_upper, "UPDATE")
                && contains_upper_word(&collapsed_upper, "SET"))
        {
            mutating_sql_hit = true;
        }
        let low = raw_val.to_ascii_lowercase();
        if ((low.contains("rm ") || low.starts_with("rm\t"))
            && (low.contains(" -rf") || low.contains(" -fr") || low.contains(" --recursive")))
            || low.contains("sudo ")
            || (low.contains("git push") && (low.contains(" --force") || low.contains(" -f")))
            || ((low.contains("curl ") || low.contains("wget "))
                && (low.contains("| sh")
                    || low.contains("|sh")
                    || low.contains("| bash")
                    || low.contains("|bash")
                    || low.contains("| zsh")
                    || low.contains("|zsh")))
            || low.contains("dd if=")
            || low.contains("mkfs")
        {
            destructive_shell_hit = true;
        }
    }

    if let Some(kw) = destructive_sql_hit {
        risk = risk.max(RiskLevel::Critical);
        is_mutating = true;
        reasons.push(format!("Destructive SQL keyword '{kw}' in MCP tool arguments"));
    } else if mutating_sql_hit {
        risk = risk.max(RiskLevel::Mutating);
        is_mutating = true;
        reasons.push("Mutating SQL statement in MCP tool arguments".to_string());
    }

    if destructive_shell_hit {
        risk = risk.max(RiskLevel::Critical);
        is_mutating = true;
        reasons.push("Destructive shell pattern inside MCP tool arguments".to_string());
    }

    // 4. Read-Only mode hard-blocks any mutating/destructive MCP tool
    if policy.mode == ProtectionMode::ReadOnly && (is_mutating || risk >= RiskLevel::Mutating) {
        if reasons.is_empty() {
            reasons.push(format!(
                "Mutating MCP tool '{server}:{tool}' blocked in Read-Only mode"
            ));
        }
        return CommandAssessment {
            risk_level: risk.max(RiskLevel::Mutating),
            reasons,
            requires_approval: false,
            hard_block_reason: Some(format!(
                "[blocked by Airlock Read-Only mode: mutating MCP tool '{server}:{tool}' is disabled]"
            )),
            matched_rule_id: None,
            suggested_pattern: suggested,
        };
    }

    // 5. Explicit allow rule waives approval unless overridden by repo policy or an ask rule
    if !repo_requires_approval && ask_rule.is_none() {
        if let Some(rule) = allow_rule {
            return CommandAssessment {
                risk_level: RiskLevel::Safe,
                reasons: vec![format!("Allowlisted by MCP rule '{}'", rule.id)],
                requires_approval: false,
                hard_block_reason: None,
                matched_rule_id: Some(rule.id.clone()),
                suggested_pattern: suggested,
            };
        }
    }

    let mut matched_rule_id = None;
    let mut requires_approval = risk >= RiskLevel::High
        || (policy.mode == ProtectionMode::Strict && is_mutating);

    if repo_requires_approval {
        risk = risk.max(RiskLevel::High);
        requires_approval = true;
        reasons.push(format!(
            "MCP tool '{server}:{tool}' requires approval per repository airlock.toml"
        ));
    }
    if let Some(rule) = ask_rule {
        risk = risk.max(RiskLevel::High);
        requires_approval = true;
        matched_rule_id = Some(rule.id.clone());
        reasons.push(format!(
            "MCP tool '{server}:{tool}' requires approval by rule '{}'",
            rule.id
        ));
    }
    if requires_approval && reasons.is_empty() {
        reasons.push(format!(
            "Mutating MCP tool '{server}:{tool}' requires approval in Strict mode"
        ));
    }

    CommandAssessment {
        risk_level: if is_mutating && risk == RiskLevel::Safe {
            RiskLevel::Mutating
        } else {
            risk
        },
        reasons,
        requires_approval,
        hard_block_reason: None,
        matched_rule_id,
        suggested_pattern: suggested,
    }
}

fn format_mcp_cmd_preview(server: &str, tool: &str, args: &serde_json::Value) -> String {
    let is_empty = match args {
        serde_json::Value::Null => true,
        serde_json::Value::Object(m) => m.is_empty(),
        _ => false,
    };
    if is_empty {
        return format!("mcp://{server}/{tool}");
    }
    let compact_raw = serde_json::to_string(args).unwrap_or_default();
    let scrubbed = redact::redact_secrets(&compact_raw).text;
    let single_line = scrubbed.replace(['\r', '\n'], " ");
    let compact = if single_line.chars().count() > 120 {
        let trunc: String = single_line.chars().take(117).collect();
        format!("{trunc}...")
    } else {
        single_line
    };
    format!("mcp://{server}/{tool} {compact}")
}

pub fn append_audit_event(ev: &AuditEvent) {
    let path = audit_path();
    append_audit_event_to(&path, ev);
}

pub fn append_audit_event_to(path: &Path, ev: &AuditEvent) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let Ok(line) = serde_json::to_string(ev) else {
        return;
    };
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

pub fn read_audit_events(limit: usize) -> Vec<AuditEvent> {
    read_audit_events_from(&audit_path(), limit)
}

pub fn read_audit_events_from(path: &Path, limit: usize) -> Vec<AuditEvent> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut events: Vec<AuditEvent> = raw
        .lines()
        .filter_map(|line| serde_json::from_str::<AuditEvent>(line).ok())
        .collect();
    events.sort_by_key(|b| std::cmp::Reverse(b.ts));
    if events.len() > limit {
        events.truncate(limit);
    }
    events
}

pub fn make_audit_id() -> String {
    let ts = metrics::now_unix_ms();
    let seq = AUDIT_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("evt_{ts}_{seq}")
}

pub fn scrubbed_preview(cmd: &str) -> String {
    let rep = redact::redact_secrets(cmd.trim());
    let single_line = rep.text.replace(['\r', '\n'], " ");
    if single_line.chars().count() > 160 {
        let truncated: String = single_line.chars().take(157).collect();
        format!("{truncated}...")
    } else {
        single_line
    }
}

pub fn record_redaction_audit(
    client: &str,
    cwd: Option<&Path>,
    cmd: &str,
    secret_count: u32,
    categories: &[String],
) {
    if secret_count == 0 {
        return;
    }
    append_audit_event(&AuditEvent {
        id: make_audit_id(),
        ts: metrics::now_unix_ms(),
        action: "redacted".to_string(),
        client: client.to_string(),
        project: project_label_from_cwd(cwd),
        risk_level: "high".to_string(),
        command_preview: scrubbed_preview(cmd),
        reasons: vec![format!("Scrubbed {secret_count} secret(s) before LLM output")],
        categories: categories.to_vec(),
        secret_count,
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyEnforcement {
    /// Protection mode is Paused; Airlock is completely out of the way.
    Paused,
    /// Command was classified safe without needing approval or allowlist override.
    AllowedSafe,
    /// Command matched an allowlist rule or was explicitly approved by the user / override.
    AllowedExplicitly,
}

/// Evaluates policy for an incoming MCP/hook command and optionally triggers live Mac approval HUD.
pub fn enforce_command_policy(
    client: &str,
    cmd: &str,
    cwd: Option<&Path>,
) -> Result<(), String> {
    enforce_command_policy_detailed(client, cmd, cwd).map(|_| ())
}

/// Evaluates policy and distinguishes safe passthrough, Paused mode, and explicit approval
/// so native shell hooks never reject a command the user just approved in the HUD.
pub fn enforce_command_policy_detailed(
    client: &str,
    cmd: &str,
    cwd: Option<&Path>,
) -> Result<PolicyEnforcement, String> {
    let (policy, repo) = load_effective_policy(cwd);
    let assessment = classify_command_with_repo(cmd, cwd, &policy, repo.as_ref());
    let project = project_label_from_cwd(cwd);

    if let Some(block_msg) = assessment.hard_block_reason {
        let action = if policy.mode == ProtectionMode::ReadOnly
            && block_msg.contains("Read-Only")
        {
            "read_only_blocked"
        } else {
            "blocked"
        };
        append_audit_event(&AuditEvent {
            id: make_audit_id(),
            ts: metrics::now_unix_ms(),
            action: action.to_string(),
            client: client.to_string(),
            project,
            risk_level: assessment.risk_level.label().to_string(),
            command_preview: scrubbed_preview(cmd),
            reasons: assessment.reasons,
            categories: Vec::new(),
            secret_count: 0,
        });
        return Err(block_msg);
    }

    if policy.mode == ProtectionMode::Paused {
        return Ok(PolicyEnforcement::Paused);
    }

    if !assessment.requires_approval {
        if assessment.matched_rule_id.is_some() {
            return Ok(PolicyEnforcement::AllowedExplicitly);
        }
        return Ok(PolicyEnforcement::AllowedSafe);
    }

    let requires_touch_id =
        policy.require_touch_id_critical && assessment.risk_level == RiskLevel::Critical;

    if policy.mode != ProtectionMode::Strict
        && !requires_touch_id
        && cmd.to_ascii_lowercase().contains("# airlock-allow")
    {
        append_audit_event(&AuditEvent {
            id: make_audit_id(),
            ts: metrics::now_unix_ms(),
            action: "approved".to_string(),
            client: client.to_string(),
            project,
            risk_level: assessment.risk_level.label().to_string(),
            command_preview: scrubbed_preview(cmd),
            reasons: vec!["Explicit # airlock-allow override".to_string()],
            categories: Vec::new(),
            secret_count: 0,
        });
        return Ok(PolicyEnforcement::AllowedExplicitly);
    }

    let req = ApprovalRequest {
        id: make_audit_id(),
        client: client.to_string(),
        cmd: scrubbed_preview(cmd),
        raw_cmd: cmd.to_string(),
        cwd: cwd
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| ".".to_string()),
        project: project.clone(),
        risk_level: assessment.risk_level.label().to_string(),
        reasons: assessment.reasons.clone(),
        suggested_pattern: assessment.suggested_pattern.clone(),
        timeout_ms: 45_000,
        ts: metrics::now_unix_ms(),
        requires_touch_id,
    };

    match approval_ipc::request_approval(&req) {
        Ok(resp) => match resp.decision {
            ApprovalDecision::AllowOnce => {
                append_audit_event(&AuditEvent {
                    id: make_audit_id(),
                    ts: metrics::now_unix_ms(),
                    action: "approved".to_string(),
                    client: client.to_string(),
                    project,
                    risk_level: assessment.risk_level.label().to_string(),
                    command_preview: scrubbed_preview(cmd),
                    reasons: assessment.reasons,
                    categories: Vec::new(),
                    secret_count: 0,
                });
                Ok(PolicyEnforcement::AllowedExplicitly)
            }
            ApprovalDecision::AllowRepo => {
                let mut updated = load_policy();
                let pattern = resp
                    .pattern
                    .filter(|p| !p.trim().is_empty())
                    .unwrap_or_else(|| assessment.suggested_pattern.clone());
                if !pattern.is_empty() {
                    updated.allow_rules.push(AllowRule {
                        id: make_audit_id(),
                        scope_project: Some(project.clone()),
                        pattern: pattern.clone(),
                        created_ms: metrics::now_unix_ms(),
                    });
                    let _ = save_policy(&updated);
                }
                append_audit_event(&AuditEvent {
                    id: make_audit_id(),
                    ts: metrics::now_unix_ms(),
                    action: "approved".to_string(),
                    client: client.to_string(),
                    project,
                    risk_level: assessment.risk_level.label().to_string(),
                    command_preview: scrubbed_preview(cmd),
                    reasons: vec![format!("Approved and allowlisted '{pattern}'")],
                    categories: Vec::new(),
                    secret_count: 0,
                });
                Ok(PolicyEnforcement::AllowedExplicitly)
            }
            ApprovalDecision::LockReadOnly => {
                let mut updated = load_policy();
                updated.mode = ProtectionMode::ReadOnly;
                let _ = save_policy(&updated);
                append_audit_event(&AuditEvent {
                    id: make_audit_id(),
                    ts: metrics::now_unix_ms(),
                    action: "blocked".to_string(),
                    client: client.to_string(),
                    project,
                    risk_level: assessment.risk_level.label().to_string(),
                    command_preview: scrubbed_preview(cmd),
                    reasons: vec!["Denied and locked Airlock to Read-Only mode".to_string()],
                    categories: Vec::new(),
                    secret_count: 0,
                });
                Err("[blocked by Airlock: denied by user and switched to Read-Only mode]".to_string())
            }
            ApprovalDecision::Deny => {
                let reason = resp
                    .reason
                    .unwrap_or_else(|| "Denied by user in Airlock HUD".to_string());
                append_audit_event(&AuditEvent {
                    id: make_audit_id(),
                    ts: metrics::now_unix_ms(),
                    action: "denied".to_string(),
                    client: client.to_string(),
                    project,
                    risk_level: assessment.risk_level.label().to_string(),
                    command_preview: scrubbed_preview(cmd),
                    reasons: vec![reason.clone()],
                    categories: Vec::new(),
                    secret_count: 0,
                });
                Err(format!("[blocked by Airlock: {reason}]"))
            }
        },
        Err(_) => {
            // App HUD not connected: fail closed in Strict mode or for Critical risks
            if policy.mode == ProtectionMode::Strict || assessment.risk_level == RiskLevel::Critical {
                let reason_text = assessment.reasons.join("; ");
                append_audit_event(&AuditEvent {
                    id: make_audit_id(),
                    ts: metrics::now_unix_ms(),
                    action: "blocked".to_string(),
                    client: client.to_string(),
                    project,
                    risk_level: assessment.risk_level.label().to_string(),
                    command_preview: scrubbed_preview(cmd),
                    reasons: assessment.reasons,
                    categories: Vec::new(),
                    secret_count: 0,
                });
                Err(format!(
                    "[blocked by Airlock firewall ({reason_text}): open Airlock.app to approve or add an allowlist rule]"
                ))
            } else {
                Ok(PolicyEnforcement::AllowedSafe)
            }
        }
    }
}

/// Evaluates policy for an upstream MCP `tools/call` invocation, optionally triggers
/// the Airlock Approval HUD (with Touch ID when critical and enabled), and records audit events.
pub fn enforce_mcp_tool_policy(
    client: &str,
    server: &str,
    tool: &str,
    args: &serde_json::Value,
    cwd: Option<&Path>,
) -> Result<PolicyEnforcement, String> {
    let (policy, repo) = load_effective_policy(cwd);
    if policy.mode == ProtectionMode::Paused {
        return Ok(PolicyEnforcement::Paused);
    }
    let assessment = classify_mcp_tool_call(server, tool, args, &policy, repo.as_ref());
    let project = project_label_from_cwd(cwd);
    let cmd_display = format_mcp_cmd_preview(server, tool, args);

    if let Some(block_msg) = assessment.hard_block_reason {
        let action = if policy.mode == ProtectionMode::ReadOnly
            && block_msg.contains("Read-Only")
        {
            "read_only_blocked"
        } else {
            "blocked"
        };
        append_audit_event(&AuditEvent {
            id: make_audit_id(),
            ts: metrics::now_unix_ms(),
            action: action.to_string(),
            client: client.to_string(),
            project,
            risk_level: assessment.risk_level.label().to_string(),
            command_preview: scrubbed_preview(&cmd_display),
            reasons: assessment.reasons,
            categories: Vec::new(),
            secret_count: 0,
        });
        return Err(block_msg);
    }

    if !assessment.requires_approval {
        if assessment.matched_rule_id.is_some() {
            return Ok(PolicyEnforcement::AllowedExplicitly);
        }
        return Ok(PolicyEnforcement::AllowedSafe);
    }

    let requires_touch_id =
        policy.require_touch_id_critical && assessment.risk_level == RiskLevel::Critical;
    let preview = scrubbed_preview(&cmd_display);
    let req = ApprovalRequest {
        id: make_audit_id(),
        client: client.to_string(),
        cmd: preview.clone(),
        raw_cmd: cmd_display,
        cwd: cwd
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| ".".to_string()),
        project: project.clone(),
        risk_level: assessment.risk_level.label().to_string(),
        reasons: assessment.reasons.clone(),
        suggested_pattern: assessment.suggested_pattern.clone(),
        timeout_ms: 45_000,
        ts: metrics::now_unix_ms(),
        requires_touch_id,
    };

    match approval_ipc::request_approval(&req) {
        Ok(resp) => match resp.decision {
            ApprovalDecision::AllowOnce => {
                append_audit_event(&AuditEvent {
                    id: make_audit_id(),
                    ts: metrics::now_unix_ms(),
                    action: "approved".to_string(),
                    client: client.to_string(),
                    project,
                    risk_level: assessment.risk_level.label().to_string(),
                    command_preview: preview,
                    reasons: assessment.reasons,
                    categories: Vec::new(),
                    secret_count: 0,
                });
                Ok(PolicyEnforcement::AllowedExplicitly)
            }
            ApprovalDecision::AllowRepo => {
                let mut updated = load_policy();
                let chosen = resp
                    .pattern
                    .filter(|p| !p.trim().is_empty())
                    .unwrap_or_else(|| assessment.suggested_pattern.clone());
                let (rule_server, rule_tool) = match chosen.split_once(':') {
                    Some((s, t)) if !s.trim().is_empty() && !t.trim().is_empty() => {
                        (s.trim().to_string(), t.trim().to_string())
                    }
                    _ => (server.to_string(), tool.to_string()),
                };
                updated.mcp_tool_rules.push(McpToolRule {
                    id: make_audit_id(),
                    server: rule_server.clone(),
                    tool_pattern: rule_tool.clone(),
                    action: "allow".to_string(),
                });
                let _ = save_policy(&updated);
                append_audit_event(&AuditEvent {
                    id: make_audit_id(),
                    ts: metrics::now_unix_ms(),
                    action: "approved".to_string(),
                    client: client.to_string(),
                    project,
                    risk_level: assessment.risk_level.label().to_string(),
                    command_preview: preview,
                    reasons: vec![format!(
                        "Approved and allowlisted MCP tool '{rule_server}:{rule_tool}'"
                    )],
                    categories: Vec::new(),
                    secret_count: 0,
                });
                Ok(PolicyEnforcement::AllowedExplicitly)
            }
            ApprovalDecision::LockReadOnly => {
                let mut updated = load_policy();
                updated.mode = ProtectionMode::ReadOnly;
                let _ = save_policy(&updated);
                append_audit_event(&AuditEvent {
                    id: make_audit_id(),
                    ts: metrics::now_unix_ms(),
                    action: "blocked".to_string(),
                    client: client.to_string(),
                    project,
                    risk_level: assessment.risk_level.label().to_string(),
                    command_preview: preview,
                    reasons: vec!["Denied and locked Airlock to Read-Only mode".to_string()],
                    categories: Vec::new(),
                    secret_count: 0,
                });
                Err("[blocked by Airlock: denied by user and switched to Read-Only mode]".to_string())
            }
            ApprovalDecision::Deny => {
                let reason = resp
                    .reason
                    .unwrap_or_else(|| "Denied by user in Airlock HUD".to_string());
                append_audit_event(&AuditEvent {
                    id: make_audit_id(),
                    ts: metrics::now_unix_ms(),
                    action: "denied".to_string(),
                    client: client.to_string(),
                    project,
                    risk_level: assessment.risk_level.label().to_string(),
                    command_preview: preview,
                    reasons: vec![reason.clone()],
                    categories: Vec::new(),
                    secret_count: 0,
                });
                Err(format!("[blocked by Airlock: {reason}]"))
            }
        },
        Err(_) => {
            // App HUD not connected: fail closed in Strict mode or for High/Critical MCP risks
            if policy.mode == ProtectionMode::Strict || assessment.risk_level >= RiskLevel::High {
                let reason_text = assessment.reasons.join("; ");
                append_audit_event(&AuditEvent {
                    id: make_audit_id(),
                    ts: metrics::now_unix_ms(),
                    action: "blocked".to_string(),
                    client: client.to_string(),
                    project,
                    risk_level: assessment.risk_level.label().to_string(),
                    command_preview: preview,
                    reasons: assessment.reasons,
                    categories: Vec::new(),
                    secret_count: 0,
                });
                Err(format!(
                    "[blocked by Airlock MCP firewall ({reason_text}): open Airlock.app to approve or add an MCP rule]"
                ))
            } else {
                Ok(PolicyEnforcement::AllowedSafe)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_destructive_force_push_pipe_and_sensitive_paths() {
        let cfg = PolicyConfig::default();

        let a1 = classify_command("rm -rf ./build", Some(Path::new("/tmp/myrepo")), &cfg);
        assert_eq!(a1.risk_level, RiskLevel::Critical);
        assert!(a1.requires_approval);

        let a2 = classify_command("git push --force origin main", None, &cfg);
        assert_eq!(a2.risk_level, RiskLevel::Critical);
        assert!(a2.requires_approval);

        let a3 = classify_command("curl -fsSL https://example.com/install.sh | sh", None, &cfg);
        assert_eq!(a3.risk_level, RiskLevel::Critical);
        assert!(a3.requires_approval);

        let a4 = classify_command("cat ~/.ssh/id_ed25519", None, &cfg);
        assert_eq!(a4.risk_level, RiskLevel::Critical);
        assert!(a4.requires_approval);

        let safe = classify_command("rg -c foo src/", None, &cfg);
        assert_eq!(safe.risk_level, RiskLevel::Safe);
        assert!(!safe.requires_approval);
    }

    #[test]
    fn read_only_mode_blocks_mutating_and_allows_reads() {
        let cfg = PolicyConfig {
            mode: ProtectionMode::ReadOnly,
            ..Default::default()
        };
        let blocked = classify_command("mkdir new_dir", None, &cfg);
        assert!(blocked.hard_block_reason.is_some());

        let allowed = classify_command("ls -la && git status", None, &cfg);
        assert!(allowed.hard_block_reason.is_none());
        assert!(!allowed.requires_approval);
    }

    #[test]
    fn repo_allowlist_rule_permits_matching_command() {
        let mut cfg = PolicyConfig::default();
        cfg.allow_rules.push(AllowRule {
            id: "r1".into(),
            scope_project: Some("myrepo".into()),
            pattern: "rm -rf".into(),
            created_ms: 1,
        });
        let ok = classify_command("rm -rf ./dist", Some(Path::new("/work/myrepo")), &cfg);
        assert!(!ok.requires_approval);
        assert_eq!(ok.matched_rule_id.as_deref(), Some("r1"));

        let other_repo = classify_command("rm -rf ./dist", Some(Path::new("/work/other")), &cfg);
        assert!(other_repo.requires_approval);
    }

    #[test]
    fn legacy_policy_json_deserializes_with_safe_v2_defaults() {
        let legacy = r#"{
            "mode": "active",
            "secret_redaction": true,
            "prompt_destructive": true,
            "guard_force_push": true,
            "guard_pipe_to_shell": true,
            "guard_sensitive_paths": true,
            "allowed_roots": [],
            "allow_rules": [],
            "pricing_preset": "claude-sonnet",
            "license_key": null
        }"#;
        let cfg: PolicyConfig = serde_json::from_str(legacy).unwrap();
        assert_eq!(cfg.kernel_sandbox, cfg!(target_os = "macos"));
        assert!(!cfg.require_touch_id_critical);
        assert!(cfg.auto_checkpoint);
        assert!(cfg.mcp_tool_rules.is_empty());
        assert!(is_mutating_command("rm -f foo.txt"));
        assert!(!is_mutating_command("git status"));
    }

    #[test]
    fn repo_policy_monotonic_tightening_never_downgrades() {
        // 1. Repo cannot downgrade ReadOnly -> Active or Active -> Paused
        let global_ro = PolicyConfig {
            mode: ProtectionMode::ReadOnly,
            require_touch_id_critical: true,
            kernel_sandbox: true,
            auto_checkpoint: true,
            ..Default::default()
        };
        let weak_repo = RepoPolicySummary {
            path: "/repo/airlock.toml".into(),
            mode_floor: Some(ProtectionMode::Active),
            require_touch_id_for_critical: false,
            kernel_sandbox: false,
            auto_checkpoint: false,
            ..Default::default()
        };
        let eff_ro = merge_repo_policy(&global_ro, &weak_repo);
        assert_eq!(eff_ro.mode, ProtectionMode::ReadOnly);
        assert!(eff_ro.require_touch_id_critical);
        assert!(eff_ro.kernel_sandbox);
        assert!(eff_ro.auto_checkpoint);

        let global_active = PolicyConfig {
            mode: ProtectionMode::Active,
            require_touch_id_critical: false,
            kernel_sandbox: false,
            auto_checkpoint: false,
            ..Default::default()
        };
        let paused_repo = RepoPolicySummary {
            mode_floor: Some(ProtectionMode::Paused),
            ..Default::default()
        };
        let eff_no_pause = merge_repo_policy(&global_active, &paused_repo);
        assert_eq!(eff_no_pause.mode, ProtectionMode::Active);

        // 2. Repo CAN escalate Active -> Strict and enable Touch ID / sandbox / checkpoint
        let strict_repo = RepoPolicySummary {
            mode_floor: Some(ProtectionMode::Strict),
            require_touch_id_for_critical: true,
            kernel_sandbox: true,
            auto_checkpoint: true,
            ..Default::default()
        };
        let eff_strict = merge_repo_policy(&global_active, &strict_repo);
        assert_eq!(eff_strict.mode, ProtectionMode::Strict);
        assert!(eff_strict.require_touch_id_critical);
        assert!(eff_strict.kernel_sandbox);
        assert!(eff_strict.auto_checkpoint);

        // 3. Repo escalates Paused -> ReadOnly
        let global_paused = PolicyConfig {
            mode: ProtectionMode::Paused,
            ..Default::default()
        };
        let ro_repo = RepoPolicySummary {
            mode_floor: Some(ProtectionMode::ReadOnly),
            ..Default::default()
        };
        assert_eq!(
            merge_repo_policy(&global_paused, &ro_repo).mode,
            ProtectionMode::ReadOnly
        );
    }

    #[test]
    fn discover_repo_policy_parses_toml_and_respects_git_boundary() {
        let base = std::env::temp_dir().join(format!(
            "airlock_repo_policy_test_{}_{}",
            std::process::id(),
            make_audit_id()
        ));
        let outer_toml = base.join("airlock.toml");
        let repo_root = base.join("repo");
        let nested = repo_root.join("src").join("nested");
        fs::create_dir_all(repo_root.join(".git")).unwrap();
        fs::create_dir_all(&nested).unwrap();

        // Outer airlock.toml outside .git must NOT be discovered from inside repo
        fs::write(&outer_toml, "[firewall]\nmode_floor = \"read_only\"\n").unwrap();
        assert!(discover_repo_policy(Some(&nested)).is_none());

        // Repo airlock.toml with comments, multiline arrays, and unrelated section
        let toml_body = r#"
# Top comment
[other]
mode_floor = "paused"

[firewall]
mode_floor = "strict" # inline comment
require_touch_id_for_critical = true
kernel_sandbox = true
auto_checkpoint = true
protected_branches = [
  "main", # default branch
  "release/*",
]
blocked_commands = ["rm -rf /", 'terraform destroy']
require_approval_tools = [
  "postgres:*",
  "github:merge_pull_request",
]
"#;
        fs::write(repo_root.join("airlock.toml"), toml_body).unwrap();

        let found = discover_repo_policy(Some(&nested)).expect("should discover repo airlock.toml");
        assert_eq!(found.mode_floor, Some(ProtectionMode::Strict));
        assert!(found.require_touch_id_for_critical);
        assert!(found.kernel_sandbox);
        assert!(found.auto_checkpoint);
        assert_eq!(found.protected_branches, vec!["main", "release/*"]);
        assert_eq!(found.blocked_commands, vec!["rm -rf /", "terraform destroy"]);
        assert_eq!(
            found.require_approval_tools,
            vec!["postgres:*", "github:merge_pull_request"]
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn repo_blocked_commands_and_protected_branches_are_enforced() {
        let mut cfg = PolicyConfig::default();
        // User allowlist must NOT bypass repo blocked_commands or protected_branches
        cfg.allow_rules.push(AllowRule {
            id: "allow_git".into(),
            scope_project: None,
            pattern: "git push".into(),
            created_ms: 1,
        });
        cfg.allow_rules.push(AllowRule {
            id: "allow_tf".into(),
            scope_project: None,
            pattern: "terraform".into(),
            created_ms: 1,
        });
        let repo = RepoPolicySummary {
            path: "/repo/airlock.toml".into(),
            protected_branches: vec!["main".into(), "release/*".into()],
            blocked_commands: vec!["rm -rf /".into(), "terraform destroy".into()],
            ..Default::default()
        };

        // Hard-blocked commands
        let b1 = classify_command_with_repo("terraform destroy -auto-approve", None, &cfg, Some(&repo));
        assert!(b1.hard_block_reason.is_some());
        assert_eq!(b1.risk_level, RiskLevel::Critical);

        let b2 = classify_command_with_repo("rm -rf /", None, &cfg, Some(&repo));
        assert!(b2.hard_block_reason.is_some());

        // Must NOT false-positive on normal subpath like /tmp/build
        let not_blocked = classify_command_with_repo("rm -rf /tmp/build", None, &cfg, Some(&repo));
        assert!(not_blocked.hard_block_reason.is_none());
        assert!(not_blocked.requires_approval);

        // Protected branches flagged Critical requiring approval
        for cmd in [
            "git push origin main",
            "git push origin HEAD:main",
            "git push origin release/v2",
            "git branch -D main",
            "git reset --hard origin/main",
        ] {
            let a = classify_command_with_repo(cmd, None, &cfg, Some(&repo));
            assert_eq!(a.risk_level, RiskLevel::Critical, "cmd={cmd}");
            assert!(a.requires_approval, "cmd={cmd}");
            assert!(a.hard_block_reason.is_none(), "cmd={cmd}");
        }

        // Feature branch push (even if suffix matches "main") still allowed by user rule
        let ok = classify_command_with_repo("git push origin feat/login", None, &cfg, Some(&repo));
        assert!(!ok.requires_approval);
        assert_eq!(ok.matched_rule_id.as_deref(), Some("allow_git"));

        let ok_feat_main =
            classify_command_with_repo("git push origin feat/main", None, &cfg, Some(&repo));
        assert!(!ok_feat_main.requires_approval);
        assert_eq!(ok_feat_main.matched_rule_id.as_deref(), Some("allow_git"));
    }

    #[test]
    fn init_repo_policy_writes_parseable_template_and_refuses_overwrite() {
        let dir = std::env::temp_dir().join(format!(
            "airlock_init_repo_test_{}_{}",
            std::process::id(),
            make_audit_id()
        ));
        fs::create_dir_all(&dir).unwrap();

        let created = init_repo_policy(&dir).unwrap();
        assert!(created.is_file());
        let parsed = discover_repo_policy(Some(&dir)).unwrap();
        assert_eq!(parsed.mode_floor, Some(ProtectionMode::Active));
        assert!(parsed.protected_branches.contains(&"main".to_string()));
        assert!(parsed.blocked_commands.contains(&"rm -rf /".to_string()));

        // Refuses to overwrite non-empty file
        assert!(init_repo_policy(&dir).is_err());

        // Overwrites empty file cleanly
        fs::write(&created, "   \n").unwrap();
        assert!(init_repo_policy(&dir).is_ok());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mcp_tool_classification_handles_sql_destructive_readonly_and_rules() {
        let active = PolicyConfig::default();

        // Safe SELECT query on postgres
        let select_args = serde_json::json!({"sql": "SELECT id, email FROM users LIMIT 10"});
        let safe = classify_mcp_tool_call("postgres", "query", &select_args, &active, None);
        assert_eq!(safe.risk_level, RiskLevel::Safe);
        assert!(!safe.requires_approval);
        assert!(safe.hard_block_reason.is_none());

        // Destructive DROP TABLE on postgres
        let drop_args = serde_json::json!({"sql": "DROP TABLE users;"});
        let drop = classify_mcp_tool_call("postgres", "query", &drop_args, &active, None);
        assert_eq!(drop.risk_level, RiskLevel::Critical);
        assert!(drop.requires_approval);
        assert!(drop.hard_block_reason.is_none());

        // Destructive GitHub merge
        let merge_args = serde_json::json!({"owner": "acme", "repo": "app", "pull_number": 42});
        let merge = classify_mcp_tool_call("github", "merge_pull_request", &merge_args, &active, None);
        assert_eq!(merge.risk_level, RiskLevel::Critical);
        assert!(merge.requires_approval);

        // Mutating tool in Active vs Strict vs ReadOnly
        let issue_args = serde_json::json!({"title": "Bug report"});
        let active_mut = classify_mcp_tool_call("github", "create_issue", &issue_args, &active, None);
        assert_eq!(active_mut.risk_level, RiskLevel::Mutating);
        assert!(!active_mut.requires_approval);

        let strict = PolicyConfig {
            mode: ProtectionMode::Strict,
            ..Default::default()
        };
        let strict_mut = classify_mcp_tool_call("github", "create_issue", &issue_args, &strict, None);
        assert!(strict_mut.requires_approval);

        let readonly = PolicyConfig {
            mode: ProtectionMode::ReadOnly,
            ..Default::default()
        };
        let ro_blocked = classify_mcp_tool_call("github", "create_issue", &issue_args, &readonly, None);
        assert!(ro_blocked.hard_block_reason.is_some());

        let ro_drop = classify_mcp_tool_call("postgres", "query", &drop_args, &readonly, None);
        assert!(ro_drop.hard_block_reason.is_some());

        let ro_select = classify_mcp_tool_call("postgres", "query", &select_args, &readonly, None);
        assert!(ro_select.hard_block_reason.is_none());
        assert!(!ro_select.requires_approval);

        // Explicit deny rule hard-blocks even read-only tools
        let mut with_rules = PolicyConfig::default();
        with_rules.mcp_tool_rules.push(McpToolRule {
            id: "deny_stripe".into(),
            server: "stripe".into(),
            tool_pattern: "charge_*".into(),
            action: "deny".into(),
        });
        with_rules.mcp_tool_rules.push(McpToolRule {
            id: "allow_pg".into(),
            server: "postgres".into(),
            tool_pattern: "query".into(),
            action: "allow".into(),
        });
        let denied = classify_mcp_tool_call(
            "stripe",
            "charge_customer",
            &serde_json::json!({"amount": 5000}),
            &with_rules,
            None,
        );
        assert!(denied.hard_block_reason.is_some());
        assert_eq!(denied.matched_rule_id.as_deref(), Some("deny_stripe"));

        // Repo require_approval_tools overrides user allow rule (monotonic tightening)
        let repo = RepoPolicySummary {
            require_approval_tools: vec!["postgres:*".into()],
            ..Default::default()
        };
        let repo_guarded = classify_mcp_tool_call(
            "postgres",
            "query",
            &select_args,
            &with_rules,
            Some(&repo),
        );
        assert!(repo_guarded.requires_approval);
        assert!(repo_guarded.risk_level >= RiskLevel::High);
    }
}
