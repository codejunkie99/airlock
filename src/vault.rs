use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::metrics;

pub const KEYCHAIN_SERVICE: &str = "com.airlock.mac.vault";
const VAULT_SCHEMA_VERSION: u8 = 1;
const MAX_NAME_LEN: usize = 128;
const MAX_ENV_VAR_LEN: usize = 256;
const MAX_SLUG_LEN: usize = 32;

static VAULT_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

type ReferencedCacheMap = HashMap<(PathBuf, String), String>;
static REFERENCED_CACHE: OnceLock<Mutex<ReferencedCacheMap>> = OnceLock::new();

fn referenced_cache() -> &'static Mutex<ReferencedCacheMap> {
    REFERENCED_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultEntry {
    pub name: String,
    pub env_var: String,
    pub handle: String,
    pub created_ms: u64,
    #[serde(default)]
    pub use_count: u64,
    #[serde(default)]
    pub last_used_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultResolution {
    pub rewritten_cmd: String,
    pub injected_env: Vec<(String, String)>,
    pub redact_pairs: Vec<(String, String)>,
    pub used_names: Vec<String>,
}

impl VaultResolution {
    fn unchanged(cmd: &str) -> Self {
        Self {
            rewritten_cmd: cmd.to_string(),
            injected_env: Vec::new(),
            redact_pairs: Vec::new(),
            used_names: Vec::new(),
        }
    }
}

fn default_vault_version() -> u8 {
    VAULT_SCHEMA_VERSION
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct VaultIndex {
    #[allow(dead_code)]
    #[serde(default = "default_vault_version")]
    version: u8,
    #[serde(default)]
    entries: Vec<VaultEntry>,
}

pub trait SecretStore: Send + Sync {
    fn set(&self, account: &str, secret: &str) -> Result<(), String>;
    fn get(&self, account: &str) -> Result<Option<String>, String>;
    fn delete(&self, account: &str) -> Result<bool, String>;
}

#[derive(Debug, Clone)]
pub struct KeychainSecretStore {
    service: String,
}

impl KeychainSecretStore {
    pub fn new() -> Self {
        Self {
            service: KEYCHAIN_SERVICE.to_string(),
        }
    }

    #[allow(dead_code)]
    pub fn with_service(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }
}

impl Default for KeychainSecretStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_os = "macos")]
fn is_keychain_not_found(status: std::process::ExitStatus, stderr: &str) -> bool {
    status.code() == Some(44) || stderr.to_ascii_lowercase().contains("could not be found")
}

impl SecretStore for KeychainSecretStore {
    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        {
            let out = Command::new("/usr/bin/security")
                .args([
                    "add-generic-password",
                    "-U",
                    "-s",
                    &self.service,
                    "-a",
                    account,
                    "-w",
                    secret,
                ])
                .output()
                .map_err(|e| format!("failed to invoke /usr/bin/security: {e}"))?;
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr);
                return Err(format!(
                    "macOS Keychain store failed for '{account}': {}",
                    stderr.trim()
                ));
            }
            Ok(())
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (&self.service, account, secret);
            Err("macOS Keychain backend is only available on macOS".to_string())
        }
    }

    fn get(&self, account: &str) -> Result<Option<String>, String> {
        #[cfg(target_os = "macos")]
        {
            let out = Command::new("/usr/bin/security")
                .args([
                    "find-generic-password",
                    "-s",
                    &self.service,
                    "-a",
                    account,
                    "-w",
                ])
                .output()
                .map_err(|e| format!("failed to invoke /usr/bin/security: {e}"))?;
            if out.status.success() {
                let raw = String::from_utf8_lossy(&out.stdout);
                let stripped = raw.strip_suffix('\n').unwrap_or(&raw);
                let stripped = stripped.strip_suffix('\r').unwrap_or(stripped);
                return Ok(Some(stripped.to_string()));
            }
            let stderr = String::from_utf8_lossy(&out.stderr);
            if is_keychain_not_found(out.status, &stderr) {
                return Ok(None);
            }
            Err(format!(
                "macOS Keychain lookup failed for '{account}': {}",
                stderr.trim()
            ))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (&self.service, account);
            Err("macOS Keychain backend is only available on macOS".to_string())
        }
    }

    fn delete(&self, account: &str) -> Result<bool, String> {
        #[cfg(target_os = "macos")]
        {
            let out = Command::new("/usr/bin/security")
                .args([
                    "delete-generic-password",
                    "-s",
                    &self.service,
                    "-a",
                    account,
                ])
                .output()
                .map_err(|e| format!("failed to invoke /usr/bin/security: {e}"))?;
            if out.status.success() {
                return Ok(true);
            }
            let stderr = String::from_utf8_lossy(&out.stderr);
            if is_keychain_not_found(out.status, &stderr) {
                return Ok(false);
            }
            Err(format!(
                "macOS Keychain delete failed for '{account}': {}",
                stderr.trim()
            ))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (&self.service, account);
            Err("macOS Keychain backend is only available on macOS".to_string())
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Default)]
pub struct MemorySecretStore {
    secrets: Mutex<HashMap<String, String>>,
    fetches: Mutex<HashMap<String, usize>>,
}

#[allow(dead_code)]
impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn fetch_count(&self, account: &str) -> usize {
        self.fetches
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(account)
            .copied()
            .unwrap_or(0)
    }

    pub fn total_fetches(&self) -> usize {
        self.fetches
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .sum()
    }

    pub fn len(&self) -> usize {
        self.secrets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl SecretStore for MemorySecretStore {
    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        let mut map = self
            .secrets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.insert(account.to_string(), secret.to_string());
        Ok(())
    }

    fn get(&self, account: &str) -> Result<Option<String>, String> {
        {
            let mut fetches = self
                .fetches
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *fetches.entry(account.to_string()).or_insert(0) += 1;
        }
        let map = self
            .secrets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(map.get(account).cloned())
    }

    fn delete(&self, account: &str) -> Result<bool, String> {
        let mut map = self
            .secrets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(map.remove(account).is_some())
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct FileSecretStore {
    path: PathBuf,
    lock: Arc<Mutex<()>>,
}

#[allow(dead_code)]
impl FileSecretStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn load_map(&self) -> Result<HashMap<String, String>, String> {
        match fs::read_to_string(&self.path) {
            Ok(raw) if raw.trim().is_empty() => Ok(HashMap::new()),
            Ok(raw) => serde_json::from_str(&raw).map_err(|e| {
                format!(
                    "failed to parse secret store {}: {e}",
                    self.path.display()
                )
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HashMap::new()),
            Err(e) => Err(format!(
                "failed to read secret store {}: {e}",
                self.path.display()
            )),
        }
    }

    fn save_map(&self, map: &HashMap<String, String>) -> Result<(), String> {
        let json = serde_json::to_string_pretty(map)
            .map_err(|e| format!("failed to serialize secret store: {e}"))?;
        atomic_write_private(&self.path, "vault_store", &format!("{json}\n"))
    }
}

impl SecretStore for FileSecretStore {
    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut map = self.load_map()?;
        map.insert(account.to_string(), secret.to_string());
        self.save_map(&map)
    }

    fn get(&self, account: &str) -> Result<Option<String>, String> {
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let map = self.load_map()?;
        Ok(map.get(account).cloned())
    }

    fn delete(&self, account: &str) -> Result<bool, String> {
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut map = self.load_map()?;
        let removed = map.remove(account).is_some();
        if removed {
            self.save_map(&map)?;
        }
        Ok(removed)
    }
}

pub fn vault_path() -> PathBuf {
    if let Ok(p) = std::env::var("AIRLOCK_VAULT_PATH") {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    metrics::app_support_dir().join("vault.json")
}

pub fn is_valid_env_var(env_var: &str) -> bool {
    if env_var.is_empty() || env_var.len() > MAX_ENV_VAR_LEN {
        return false;
    }
    let mut bytes = env_var.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn validate_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("secret name must not be empty".to_string());
    }
    if trimmed.len() > MAX_NAME_LEN {
        return Err(format!(
            "secret name must be {MAX_NAME_LEN} characters or fewer"
        ));
    }
    if trimmed.chars().any(char::is_control) {
        return Err("secret name must not contain control characters".to_string());
    }
    if !trimmed.chars().any(|c| c.is_ascii_alphanumeric()) {
        return Err("secret name must contain at least one alphanumeric character".to_string());
    }
    Ok(trimmed.to_string())
}

fn slugify_name(name: &str) -> String {
    let mut slug = String::new();
    let mut prev_underscore = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_underscore = false;
        } else if !slug.is_empty() && !prev_underscore {
            slug.push('_');
            prev_underscore = true;
        }
        if slug.len() >= MAX_SLUG_LEN {
            break;
        }
    }
    let trimmed = slug.trim_matches('_');
    if trimmed.is_empty() {
        "secret".to_string()
    } else {
        trimmed.to_string()
    }
}

fn fnv1a_32_parts(name: &str, env_var: &str, created_ms: u64) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    let ms_bytes = created_ms.to_be_bytes();
    for &b in name
        .as_bytes()
        .iter()
        .chain(std::iter::once(&0u8))
        .chain(env_var.as_bytes())
        .chain(std::iter::once(&0u8))
        .chain(ms_bytes.iter())
    {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

pub fn generate_ghost_handle(name: &str, env_var: &str, created_ms: u64) -> String {
    let slug = slugify_name(name);
    let hash = fnv1a_32_parts(name, env_var, created_ms);
    format!("airlock_ghost_{slug}_{hash:08x}")
}

fn atomic_write_private(path: &Path, tmp_prefix: &str, contents: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
        }
    }
    let pid = std::process::id();
    let seq = VAULT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!("{tmp_prefix}.tmp.{pid}.{seq}.json"));
    fs::write(&tmp, contents.as_bytes())
        .map_err(|e| format!("failed to write {}: {e}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("failed to replace {}: {e}", path.display())
    })
}

fn save_entries_to_path(path: &Path, entries: &[VaultEntry]) -> Result<(), String> {
    let index = VaultIndex {
        version: VAULT_SCHEMA_VERSION,
        entries: entries.to_vec(),
    };
    let json = serde_json::to_string_pretty(&index)
        .map_err(|e| format!("failed to serialize vault index: {e}"))?;
    atomic_write_private(path, "vault", &format!("{json}\n"))
}

pub fn list_entries_from_path(path: &Path) -> Vec<VaultEntry> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.starts_with('[') {
        serde_json::from_str::<Vec<VaultEntry>>(trimmed).unwrap_or_default()
    } else {
        serde_json::from_str::<VaultIndex>(trimmed)
            .map(|idx| idx.entries)
            .unwrap_or_default()
    }
}

pub fn list_entries() -> Vec<VaultEntry> {
    list_entries_from_path(&vault_path())
}

pub fn set_secret_with_store(
    path: &Path,
    store: &dyn SecretStore,
    name: &str,
    env_var: &str,
    secret_value: &str,
) -> Result<VaultEntry, String> {
    let clean_name = validate_name(name)?;
    if !is_valid_env_var(env_var) {
        return Err(format!(
            "invalid POSIX environment variable name '{env_var}' (expected [A-Za-z_][A-Za-z0-9_]*)"
        ));
    }
    if secret_value.trim().is_empty() {
        return Err("secret value must not be empty".to_string());
    }
    if secret_value.contains('\0') {
        return Err("secret value must not contain NUL bytes".to_string());
    }

    store.set(&clean_name, secret_value)?;

    let mut entries = list_entries_from_path(path);
    let (entry, is_new) = if let Some(existing) = entries.iter_mut().find(|e| e.name == clean_name)
    {
        existing.env_var = env_var.to_string();
        existing.handle =
            generate_ghost_handle(&existing.name, &existing.env_var, existing.created_ms);
        (existing.clone(), false)
    } else {
        let created_ms = metrics::now_unix_ms();
        let handle = generate_ghost_handle(&clean_name, env_var, created_ms);
        let created = VaultEntry {
            name: clean_name.clone(),
            env_var: env_var.to_string(),
            handle,
            created_ms,
            use_count: 0,
            last_used_ms: None,
        };
        entries.push(created.clone());
        (created, true)
    };

    if let Err(err) = save_entries_to_path(path, &entries) {
        if is_new {
            let _ = store.delete(&clean_name);
        }
        return Err(err);
    }

    Ok(entry)
}

pub fn set_secret(name: &str, env_var: &str, secret_value: &str) -> Result<VaultEntry, String> {
    let path = vault_path();
    let store = KeychainSecretStore::new();
    let entry = set_secret_with_store(&path, &store, name, env_var, secret_value)?;
    let mut cache = referenced_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let key = (path, entry.name.clone());
    if let Some(slot) = cache.get_mut(&key) {
        *slot = secret_value.to_string();
    }
    Ok(entry)
}

pub fn delete_secret_with_store(
    path: &Path,
    store: &dyn SecretStore,
    name: &str,
) -> Result<bool, String> {
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err("secret name must not be empty".to_string());
    }

    let mut entries = list_entries_from_path(path);
    let before = entries.len();
    entries.retain(|e| e.name != clean_name);
    let removed_from_index = entries.len() < before;

    let removed_from_store = store.delete(clean_name)?;
    if removed_from_index {
        save_entries_to_path(path, &entries)?;
    }

    Ok(removed_from_index || removed_from_store)
}

pub fn delete_secret(name: &str) -> Result<bool, String> {
    let path = vault_path();
    let store = KeychainSecretStore::new();
    let deleted = delete_secret_with_store(&path, &store, name)?;
    let clean_name = name.trim();
    if !clean_name.is_empty() {
        let mut cache = referenced_cache()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.remove(&(path, clean_name.to_string()));
    }
    Ok(deleted)
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_escaped_by_backslash(bytes: &[u8], idx: usize) -> bool {
    let mut escaped = false;
    let mut pos = idx;
    while pos > 0 && bytes[pos - 1] == b'\\' {
        escaped = !escaped;
        pos -= 1;
    }
    escaped
}

fn find_whole_token_spans(text: &str, token: &str) -> Vec<(usize, usize)> {
    if token.is_empty() || text.len() < token.len() {
        return Vec::new();
    }
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut search_from = 0usize;
    while let Some(rel) = text[search_from..].find(token) {
        let start = search_from + rel;
        let end = start + token.len();
        let left_ok = start == 0 || !is_ident_byte(bytes[start - 1]);
        let right_ok = end == bytes.len() || !is_ident_byte(bytes[end]);
        if left_ok && right_ok {
            spans.push((start, end));
            search_from = end;
        } else {
            let step = text[start..].chars().next().map_or(1, char::len_utf8);
            search_from = start + step;
        }
    }
    spans
}

fn references_dollar_env_var(cmd: &str, env_var: &str) -> bool {
    if env_var.is_empty() || !cmd.contains('$') {
        return false;
    }
    let bytes = cmd.as_bytes();
    let var = env_var.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'$' {
            i += 1;
            continue;
        }
        if is_escaped_by_backslash(bytes, i) {
            i += 1;
            continue;
        }
        // `$$` is the shell PID; consume both bytes so `$$VAR` is not misread as `$VAR`.
        if i + 1 < bytes.len() && bytes[i + 1] == b'$' {
            i += 2;
            continue;
        }
        let after_dollar = i + 1;
        if after_dollar >= bytes.len() {
            break;
        }
        if bytes[after_dollar] == b'{' {
            let mut name_start = after_dollar + 1;
            let is_length_op = name_start < bytes.len() && bytes[name_start] == b'#';
            if is_length_op {
                name_start += 1;
            }
            let name_end = name_start + var.len();
            if name_end < bytes.len() && &bytes[name_start..name_end] == var {
                let delim = bytes[name_end];
                if delim == b'}' {
                    return true;
                }
                if !is_length_op
                    && matches!(
                        delim,
                        b':' | b'-' | b'+' | b'?' | b'=' | b'#' | b'%' | b'/' | b'^' | b','
                    )
                    && bytes[name_end + 1..].contains(&b'}')
                {
                    return true;
                }
            }
        } else {
            let name_end = after_dollar + var.len();
            if name_end <= bytes.len() && &bytes[after_dollar..name_end] == var {
                let right_ok = name_end == bytes.len() || !is_ident_byte(bytes[name_end]);
                if right_ok {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

fn extract_command_segments(cmd: &str) -> Vec<Vec<String>> {
    let chars: Vec<char> = cmd.chars().collect();
    let mut segments: Vec<Vec<String>> = Vec::new();
    let mut stack: Vec<(Vec<String>, String, bool)> = vec![(Vec::new(), String::new(), false)];
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0usize;

    let flush_token = |tokens: &mut Vec<String>, cur: &mut String| {
        if !cur.is_empty() {
            tokens.push(std::mem::take(cur));
        }
    };

    while i < chars.len() {
        let c = chars[i];
        if in_single {
            if c == '\'' {
                in_single = false;
            } else if let Some((_, cur, _)) = stack.last_mut() {
                cur.push(c);
            }
            i += 1;
            continue;
        }
        if in_double {
            if c == '\\' && i + 1 < chars.len() {
                if let Some((_, cur, _)) = stack.last_mut() {
                    cur.push(chars[i + 1]);
                }
                i += 2;
                continue;
            }
            if c == '"' {
                in_double = false;
                i += 1;
                continue;
            }
            if c == '$' && i + 1 < chars.len() && chars[i + 1] == '(' {
                in_double = false;
                stack.push((Vec::new(), String::new(), true));
                i += 2;
                continue;
            }
            if c == '`' {
                if let Some(end_rel) = chars[i + 1..].iter().position(|&ch| ch == '`') {
                    let inner: String = chars[i + 1..i + 1 + end_rel].iter().collect();
                    segments.extend(extract_command_segments(&inner));
                    i = i + 2 + end_rel;
                    continue;
                }
            }
            if let Some((_, cur, _)) = stack.last_mut() {
                cur.push(c);
            }
            i += 1;
            continue;
        }

        match c {
            '\\' if i + 1 < chars.len() => {
                if let Some((_, cur, _)) = stack.last_mut() {
                    cur.push(chars[i + 1]);
                }
                i += 2;
            }
            '\'' => {
                in_single = true;
                i += 1;
            }
            '"' => {
                in_double = true;
                i += 1;
            }
            '$' if i + 1 < chars.len() && chars[i + 1] == '(' => {
                if let Some((tokens, cur, _)) = stack.last_mut() {
                    flush_token(tokens, cur);
                }
                stack.push((Vec::new(), String::new(), false));
                i += 2;
            }
            '`' => {
                if let Some((tokens, cur, _)) = stack.last_mut() {
                    flush_token(tokens, cur);
                }
                if let Some(end_rel) = chars[i + 1..].iter().position(|&ch| ch == '`') {
                    let inner: String = chars[i + 1..i + 1 + end_rel].iter().collect();
                    segments.extend(extract_command_segments(&inner));
                    i = i + 2 + end_rel;
                } else {
                    i += 1;
                }
            }
            ';' | '|' | '&' | '\n' => {
                if let Some((tokens, cur, _)) = stack.last_mut() {
                    flush_token(tokens, cur);
                    if !tokens.is_empty() {
                        segments.push(std::mem::take(tokens));
                    }
                }
                i += 1;
            }
            '(' => {
                if let Some((tokens, cur, _)) = stack.last_mut() {
                    flush_token(tokens, cur);
                    if !tokens.is_empty() {
                        segments.push(std::mem::take(tokens));
                    }
                }
                stack.push((Vec::new(), String::new(), false));
                i += 1;
            }
            ')' => {
                let popped = if stack.len() > 1 { stack.pop() } else { None };
                if let Some((mut tokens, mut cur, resume_dq)) = popped {
                    flush_token(&mut tokens, &mut cur);
                    if !tokens.is_empty() {
                        segments.push(tokens);
                    }
                    in_double = resume_dq;
                } else if let Some((tokens, cur, _)) = stack.last_mut() {
                    flush_token(tokens, cur);
                    if !tokens.is_empty() {
                        segments.push(std::mem::take(tokens));
                    }
                }
                i += 1;
            }
            ch if ch.is_whitespace() => {
                if let Some((tokens, cur, _)) = stack.last_mut() {
                    flush_token(tokens, cur);
                }
                i += 1;
            }
            _ => {
                if let Some((_, cur, _)) = stack.last_mut() {
                    cur.push(c);
                }
                i += 1;
            }
        }
    }

    while let Some((mut tokens, mut cur, _)) = stack.pop() {
        flush_token(&mut tokens, &mut cur);
        if !tokens.is_empty() {
            segments.push(tokens);
        }
    }
    segments
}

fn is_env_assignment(tok: &str) -> bool {
    tok.split_once('=')
        .is_some_and(|(k, _)| is_valid_env_var(k))
}

fn is_printenv_verb(tok: &str) -> bool {
    tok.rsplit('/').next() == Some("printenv")
}

fn is_posix_shell_verb(tok: &str) -> bool {
    matches!(
        tok.rsplit('/').next(),
        Some("sh" | "bash" | "zsh" | "dash" | "ksh")
    )
}

fn segments_reference_printenv(segments: &[Vec<String>], env_var: &str) -> bool {
    segments_reference_printenv_depth(segments, env_var, 0)
}

fn segments_reference_printenv_depth(
    segments: &[Vec<String>],
    env_var: &str,
    depth: u8,
) -> bool {
    if env_var.is_empty() || segments.is_empty() || depth > 4 {
        return false;
    }
    for seg in segments {
        let mut idx = 0usize;
        while idx < seg.len() {
            let tok = seg[idx].as_str();
            if is_env_assignment(tok)
                || matches!(tok, "command" | "env" | "time" | "exec" | "nohup")
            {
                idx += 1;
            } else {
                break;
            }
        }
        let Some(verb) = seg.get(idx) else {
            continue;
        };
        if is_printenv_verb(verb) {
            let mut after_double_dash = false;
            for arg in &seg[idx + 1..] {
                if !after_double_dash && arg == "--" {
                    after_double_dash = true;
                    continue;
                }
                if !after_double_dash && arg.starts_with('-') {
                    continue;
                }
                if arg == env_var {
                    return true;
                }
            }
        } else if is_posix_shell_verb(verb) {
            let mut arg_idx = idx + 1;
            while arg_idx < seg.len() {
                let flag = seg[arg_idx].as_str();
                if flag == "--" {
                    break;
                }
                if flag
                    .strip_prefix('-')
                    .is_some_and(|f| !f.starts_with('-') && f.contains('c'))
                {
                    let Some(script) = seg.get(arg_idx + 1) else {
                        break;
                    };
                    if script.contains("printenv")
                        && segments_reference_printenv_depth(
                            &extract_command_segments(script),
                            env_var,
                            depth + 1,
                        )
                    {
                        return true;
                    }
                    break;
                }
                arg_idx += 1;
            }
        }
    }
    false
}

fn apply_span_replacements(cmd: &str, mut replacements: Vec<(usize, usize, String)>) -> String {
    if replacements.is_empty() {
        return cmd.to_string();
    }
    replacements.sort_by_key(|(start, _, _)| *start);
    let mut out = String::with_capacity(cmd.len());
    let mut cursor = 0usize;
    for (start, end, val) in replacements {
        if start < cursor || end > cmd.len() {
            continue;
        }
        out.push_str(&cmd[cursor..start]);
        out.push_str(&val);
        cursor = end;
    }
    out.push_str(&cmd[cursor..]);
    out
}

pub fn resolve_for_command_with_store(
    path: &Path,
    store: &dyn SecretStore,
    cmd: &str,
) -> VaultResolution {
    let mut entries = list_entries_from_path(path);
    if entries.is_empty() || cmd.is_empty() {
        return VaultResolution::unchanged(cmd);
    }

    let printenv_segments = if cmd.contains("printenv") {
        extract_command_segments(cmd)
    } else {
        Vec::new()
    };

    let mut replacements: Vec<(usize, usize, String)> = Vec::new();
    let mut injected_env: Vec<(String, String)> = Vec::new();
    let mut redact_pairs: Vec<(String, String)> = Vec::new();
    let mut used_names: Vec<String> = Vec::new();
    let mut now_ms: Option<u64> = None;

    for entry in &mut entries {
        let handle_spans = find_whole_token_spans(cmd, &entry.handle);
        let env_hit = references_dollar_env_var(cmd, &entry.env_var)
            || segments_reference_printenv(&printenv_segments, &entry.env_var);

        if handle_spans.is_empty() && !env_hit {
            continue;
        }

        let real_value = match store.get(&entry.name) {
            Ok(Some(v)) if !v.is_empty() => v,
            _ => continue,
        };

        for (start, end) in handle_spans {
            replacements.push((start, end, real_value.clone()));
        }
        injected_env.push((entry.env_var.clone(), real_value.clone()));
        redact_pairs.push((entry.name.clone(), real_value));
        used_names.push(entry.name.clone());

        let ts = *now_ms.get_or_insert_with(metrics::now_unix_ms);
        entry.use_count = entry.use_count.saturating_add(1);
        entry.last_used_ms = Some(ts);
    }

    if used_names.is_empty() {
        return VaultResolution::unchanged(cmd);
    }

    let _ = save_entries_to_path(path, &entries);
    let rewritten_cmd = apply_span_replacements(cmd, replacements);

    VaultResolution {
        rewritten_cmd,
        injected_env,
        redact_pairs,
        used_names,
    }
}

pub fn resolve_for_command(cmd: &str) -> VaultResolution {
    let path = vault_path();
    let store = KeychainSecretStore::new();
    let resolution = resolve_for_command_with_store(&path, &store, cmd);
    if !resolution.redact_pairs.is_empty() {
        let mut cache = referenced_cache()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (name, secret) in &resolution.redact_pairs {
            cache.insert((path.clone(), name.clone()), secret.clone());
        }
    }
    resolution
}

#[allow(dead_code)]
pub fn all_redact_pairs_with_store(path: &Path, store: &dyn SecretStore) -> Vec<(String, String)> {
    let entries = list_entries_from_path(path);
    if entries.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for entry in entries {
        if entry.use_count == 0 {
            continue;
        }
        match store.get(&entry.name) {
            Ok(Some(secret)) if !secret.is_empty() => out.push((entry.name, secret)),
            _ => {}
        }
    }
    out
}

#[allow(dead_code)]
pub fn all_redact_pairs() -> Vec<(String, String)> {
    let path = vault_path();
    let entries = list_entries_from_path(&path);
    if entries.is_empty() {
        return Vec::new();
    }
    let referenced: Vec<VaultEntry> = entries
        .into_iter()
        .filter(|e| e.use_count > 0)
        .collect();
    if referenced.is_empty() {
        return Vec::new();
    }

    let store = KeychainSecretStore::new();
    let mut out = Vec::with_capacity(referenced.len());
    for entry in referenced {
        let cached = {
            let cache = referenced_cache()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cache.get(&(path.clone(), entry.name.clone())).cloned()
        };
        match cached {
            Some(secret) if !secret.is_empty() => {
                out.push((entry.name, secret));
                continue;
            }
            Some(_) => continue,
            None => {}
        }
        match store.get(&entry.name) {
            Ok(Some(secret)) if !secret.is_empty() => {
                let mut cache = referenced_cache()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                cache.insert((path.clone(), entry.name.clone()), secret.clone());
                out.push((entry.name, secret));
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

    fn temp_vault_dir(label: &str) -> PathBuf {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "airlock_vault_test_{label}_{}_{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn raw_secret_never_appears_in_vault_json() {
        let dir = temp_vault_dir("no_raw_secret");
        let path = dir.join("vault.json");
        let store = MemorySecretStore::new();
        let raw_secret = "sk_live_never_persist_this_9876543210";

        let entry =
            set_secret_with_store(&path, &store, "Stripe Prod", "STRIPE_API_KEY", raw_secret)
                .unwrap();
        assert_eq!(entry.name, "Stripe Prod");
        assert_eq!(entry.env_var, "STRIPE_API_KEY");
        assert!(entry.handle.starts_with("airlock_ghost_stripe_prod_"));
        assert_eq!(entry.use_count, 0);
        assert_eq!(entry.last_used_ms, None);

        let disk_json = fs::read_to_string(&path).unwrap();
        assert!(
            !disk_json.contains(raw_secret),
            "vault.json must NEVER contain raw secret values"
        );
        assert!(disk_json.contains(&entry.handle));

        let listed = list_entries_from_path(&path);
        assert_eq!(listed, vec![entry]);
        assert_eq!(store.total_fetches(), 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ghost_handle_is_deterministic_and_well_formatted() {
        let h1 = generate_ghost_handle("Stripe Prod!", "STRIPE_API_KEY", 1_700_000_000_000);
        let h2 = generate_ghost_handle("Stripe Prod!", "STRIPE_API_KEY", 1_700_000_000_000);
        assert_eq!(h1, h2);
        assert!(h1.starts_with("airlock_ghost_stripe_prod_"));
        let hex = h1.strip_prefix("airlock_ghost_stripe_prod_").unwrap();
        assert_eq!(hex.len(), 8);
        assert!(hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));

        let h_diff_time =
            generate_ghost_handle("Stripe Prod!", "STRIPE_API_KEY", 1_700_000_000_001);
        let h_diff_env = generate_ghost_handle("Stripe Prod!", "STRIPE_TEST_KEY", 1_700_000_000_000);
        assert_ne!(h1, h_diff_time);
        assert_ne!(h1, h_diff_env);
    }

    #[test]
    fn handle_substitution_and_env_var_injection_work() {
        let dir = temp_vault_dir("handle_and_env");
        let path = dir.join("vault.json");
        let store = MemorySecretStore::new();

        let stripe = set_secret_with_store(
            &path,
            &store,
            "stripe_live",
            "STRIPE_API_KEY",
            "sk_live_abc123xyz789",
        )
        .unwrap();
        let openai = set_secret_with_store(
            &path,
            &store,
            "openai_prod",
            "OPENAI_API_KEY",
            "sk-proj-999888777666",
        )
        .unwrap();

        // 1. Multiple occurrences of handle + braced env var in one command
        let cmd = format!(
            "curl -H \"X-Key: {}\" -H \"X-Backup: {}\" -H \"X-OpenAI: ${{OPENAI_API_KEY}}\" https://api.example.com",
            stripe.handle, stripe.handle
        );
        let res = resolve_for_command_with_store(&path, &store, &cmd);
        assert_eq!(
            res.rewritten_cmd,
            "curl -H \"X-Key: sk_live_abc123xyz789\" -H \"X-Backup: sk_live_abc123xyz789\" -H \"X-OpenAI: ${OPENAI_API_KEY}\" https://api.example.com"
        );
        assert_eq!(
            res.injected_env,
            vec![
                ("STRIPE_API_KEY".to_string(), "sk_live_abc123xyz789".to_string()),
                ("OPENAI_API_KEY".to_string(), "sk-proj-999888777666".to_string()),
            ]
        );
        assert_eq!(
            res.redact_pairs,
            vec![
                ("stripe_live".to_string(), "sk_live_abc123xyz789".to_string()),
                ("openai_prod".to_string(), "sk-proj-999888777666".to_string()),
            ]
        );
        assert_eq!(res.used_names, vec!["stripe_live", "openai_prod"]);

        // Usage counters persisted to vault.json without leaking secrets
        let updated = list_entries_from_path(&path);
        assert_eq!(updated.len(), 2);
        assert_eq!(updated[0].use_count, 1);
        assert!(updated[0].last_used_ms.is_some());
        assert_eq!(updated[1].use_count, 1);
        assert!(updated[1].last_used_ms.is_some());
        let raw_json = fs::read_to_string(&path).unwrap();
        assert!(!raw_json.contains("sk_live_abc123xyz789"));
        assert!(!raw_json.contains("sk-proj-999888777666"));

        // 2. Bare $ENV_VAR and printenv forms
        let res_dollar =
            resolve_for_command_with_store(&path, &store, "curl -H \"Bearer $STRIPE_API_KEY\"");
        assert_eq!(res_dollar.used_names, vec!["stripe_live"]);
        assert_eq!(res_dollar.rewritten_cmd, "curl -H \"Bearer $STRIPE_API_KEY\"");

        let res_printenv = resolve_for_command_with_store(
            &path,
            &store,
            "curl -H \"Bearer $(printenv OPENAI_API_KEY)\" https://api.openai.com",
        );
        assert_eq!(res_printenv.used_names, vec!["openai_prod"]);

        let res_abs_printenv = resolve_for_command_with_store(
            &path,
            &store,
            "/usr/bin/printenv -0 STRIPE_API_KEY | wc -c",
        );
        assert_eq!(res_abs_printenv.used_names, vec!["stripe_live"]);

        let res_default_exp = resolve_for_command_with_store(
            &path,
            &store,
            "echo \"${OPENAI_API_KEY:-fallback}\"",
        );
        assert_eq!(res_default_exp.used_names, vec!["openai_prod"]);

        let res_sh_printenv = resolve_for_command_with_store(
            &path,
            &store,
            "sh -c 'printenv OPENAI_API_KEY'",
        );
        assert_eq!(res_sh_printenv.used_names, vec!["openai_prod"]);

        // 3. Same entry referenced by both handle and $ENV_VAR is fetched once and deduplicated
        let before_fetches = store.fetch_count("openai_prod");
        let combined_cmd = format!("echo {} \"$OPENAI_API_KEY\"", openai.handle);
        let res_combined = resolve_for_command_with_store(&path, &store, &combined_cmd);
        assert_eq!(
            res_combined.rewritten_cmd,
            "echo sk-proj-999888777666 \"$OPENAI_API_KEY\""
        );
        assert_eq!(res_combined.used_names, vec!["openai_prod"]);
        assert_eq!(res_combined.injected_env.len(), 1);
        assert_eq!(res_combined.redact_pairs.len(), 1);
        assert_eq!(store.fetch_count("openai_prod"), before_fetches + 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unused_secrets_are_never_fetched() {
        let dir = temp_vault_dir("lazy_fetch");
        let path = dir.join("vault.json");
        let store = MemorySecretStore::new();

        set_secret_with_store(&path, &store, "stripe", "STRIPE_KEY", "sk_live_1111111111")
            .unwrap();
        set_secret_with_store(&path, &store, "openai", "OPENAI_KEY", "sk-proj-2222222222")
            .unwrap();
        set_secret_with_store(&path, &store, "db", "DATABASE_URL", "postgres://u:p@h/db")
            .unwrap();

        // Command with no references fetches nothing
        let empty_res = resolve_for_command_with_store(&path, &store, "git status && rg TODO src/");
        assert_eq!(empty_res.rewritten_cmd, "git status && rg TODO src/");
        assert!(empty_res.injected_env.is_empty());
        assert!(empty_res.redact_pairs.is_empty());
        assert!(empty_res.used_names.is_empty());
        assert_eq!(store.total_fetches(), 0);

        // all_redact_pairs_with_store also fetches nothing while all entries are unused
        assert!(all_redact_pairs_with_store(&path, &store).is_empty());
        assert_eq!(store.total_fetches(), 0);

        // Command referencing only STRIPE_KEY fetches only stripe
        let res = resolve_for_command_with_store(&path, &store, "curl -H \"Bearer $STRIPE_KEY\"");
        assert_eq!(res.used_names, vec!["stripe"]);
        assert_eq!(store.fetch_count("stripe"), 1);
        assert_eq!(store.fetch_count("openai"), 0);
        assert_eq!(store.fetch_count("db"), 0);
        assert_eq!(store.total_fetches(), 1);

        // all_redact_pairs_with_store fetches ONLY the previously referenced secret
        let pairs = all_redact_pairs_with_store(&path, &store);
        assert_eq!(
            pairs,
            vec![("stripe".to_string(), "sk_live_1111111111".to_string())]
        );
        assert_eq!(store.fetch_count("openai"), 0);
        assert_eq!(store.fetch_count("db"), 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn word_boundary_and_case_sensitivity_are_enforced() {
        let dir = temp_vault_dir("boundaries");
        let path = dir.join("vault.json");
        let store = MemorySecretStore::new();

        let entry =
            set_secret_with_store(&path, &store, "api", "API_KEY", "secret_val_999999").unwrap();

        let non_matching_cmds = [
            "echo $API_KEY_V2".to_string(),
            "echo $API_KEY2".to_string(),
            "echo ${API_KEY_V2}".to_string(),
            "echo $api_key".to_string(),
            "echo ${api_key}".to_string(),
            "echo \\$API_KEY".to_string(),
            "echo $$API_KEY".to_string(),
            "echo printenv API_KEY".to_string(),
            "echo \"printenv API_KEY\"".to_string(),
            "printenv API_KEY_V2".to_string(),
            "printenv api_key".to_string(),
            "myprintenv API_KEY".to_string(),
            format!("echo {}_suffix", entry.handle),
            format!("echo prefix_{}", entry.handle),
        ];

        for cmd in &non_matching_cmds {
            let res = resolve_for_command_with_store(&path, &store, cmd);
            assert!(
                res.used_names.is_empty(),
                "expected no match for command: {cmd}"
            );
            assert_eq!(res.rewritten_cmd, *cmd);
        }
        assert_eq!(store.total_fetches(), 0);

        // Escaped backslash before `$` (`\\$API_KEY`) IS a real `$API_KEY` reference
        let res_escaped_bs = resolve_for_command_with_store(&path, &store, "echo \\\\$API_KEY");
        assert_eq!(res_escaped_bs.used_names, vec!["api"]);

        // Length expansion `${#API_KEY}` IS a real reference
        let res_len = resolve_for_command_with_store(&path, &store, "echo ${#API_KEY}");
        assert_eq!(res_len.used_names, vec!["api"]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_vault_fast_path_returns_unchanged_command() {
        let dir = temp_vault_dir("empty_fast");
        let path = dir.join("missing_vault.json");
        let store = MemorySecretStore::new();

        let res = resolve_for_command_with_store(&path, &store, "echo $ANY_KEY");
        assert_eq!(res.rewritten_cmd, "echo $ANY_KEY");
        assert!(res.injected_env.is_empty());
        assert!(res.redact_pairs.is_empty());
        assert!(res.used_names.is_empty());
        assert_eq!(store.total_fetches(), 0);
        assert!(!path.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_invalid_names_env_vars_and_empty_secrets() {
        let dir = temp_vault_dir("validation");
        let path = dir.join("vault.json");
        let store = MemorySecretStore::new();

        for bad_name in ["", "   ", "bad\nname", "bad\0name", "---", "!!!"] {
            assert!(
                set_secret_with_store(&path, &store, bad_name, "VALID_VAR", "secret_123456")
                    .is_err(),
                "expected invalid name '{bad_name:?}' to fail"
            );
        }

        for bad_env in [
            "",
            "123_VAR",
            "FOO-BAR",
            "FOO BAR",
            " FOO",
            "FOO ",
            "$FOO",
            "FOO=1",
            "FOO.BAR",
        ] {
            assert!(
                set_secret_with_store(&path, &store, "valid", bad_env, "secret_123456").is_err(),
                "expected invalid env_var '{bad_env}' to fail"
            );
        }

        for bad_secret in ["", "   ", "abc\0def"] {
            assert!(
                set_secret_with_store(&path, &store, "valid", "VALID_VAR", bad_secret).is_err(),
                "expected invalid secret '{bad_secret:?}' to fail"
            );
        }

        assert!(store.is_empty());
        assert!(list_entries_from_path(&path).is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotate_and_delete_secret_lifecycle() {
        let dir = temp_vault_dir("lifecycle");
        let path = dir.join("vault.json");
        let store = MemorySecretStore::new();

        let v1 = set_secret_with_store(
            &path,
            &store,
            "github",
            "GITHUB_TOKEN",
            "ghp_old_111111111111",
        )
        .unwrap();
        let r1 = resolve_for_command_with_store(&path, &store, "echo $GITHUB_TOKEN");
        assert_eq!(
            r1.injected_env,
            vec![("GITHUB_TOKEN".to_string(), "ghp_old_111111111111".to_string())]
        );

        // Rotate secret value; handle and use_count stay intact
        let v2 = set_secret_with_store(
            &path,
            &store,
            "github",
            "GITHUB_TOKEN",
            "ghp_new_222222222222",
        )
        .unwrap();
        assert_eq!(v2.handle, v1.handle);
        assert_eq!(v2.created_ms, v1.created_ms);
        assert_eq!(v2.use_count, 1);

        let r2 = resolve_for_command_with_store(&path, &store, &format!("curl {}", v2.handle));
        assert_eq!(r2.rewritten_cmd, "curl ghp_new_222222222222");

        assert!(delete_secret_with_store(&path, &store, "github").unwrap());
        assert!(!delete_secret_with_store(&path, &store, "github").unwrap());
        assert!(list_entries_from_path(&path).is_empty());
        assert!(store.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_secret_store_roundtrip_and_isolation() {
        let dir = temp_vault_dir("file_store");
        let vault_file = dir.join("vault.json");
        let secret_file = dir.join("secrets.store.json");
        let store = FileSecretStore::new(&secret_file);

        let entry = set_secret_with_store(
            &vault_file,
            &store,
            "anthropic",
            "ANTHROPIC_API_KEY",
            "sk-ant-test-value-999999",
        )
        .unwrap();
        assert_eq!(store.path(), secret_file.as_path());

        let vault_raw = fs::read_to_string(&vault_file).unwrap();
        assert!(!vault_raw.contains("sk-ant-test-value-999999"));

        let res =
            resolve_for_command_with_store(&vault_file, &store, &format!("echo {}", entry.handle));
        assert_eq!(res.rewritten_cmd, "echo sk-ant-test-value-999999");

        assert!(delete_secret_with_store(&vault_file, &store, "anthropic").unwrap());
        assert_eq!(store.get("anthropic").unwrap(), None);

        let _ = fs::remove_dir_all(&dir);
    }
}
