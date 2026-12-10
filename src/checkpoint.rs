use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::metrics;
use crate::policy;

const MAX_CHECKPOINTS: usize = 25;
const MAX_FILE_BYTES: u64 = 25 * 1024 * 1024;
const MAX_FILES_PER_CHECKPOINT: usize = 4_000;

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

#[cfg(target_os = "macos")]
const CLONE_NOFOLLOW: u32 = 0x0001;
#[cfg(target_os = "macos")]
const CLONE_NOOWNERCOPY: u32 = 0x0002;

const SKIPPED_NAMES: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    ".build",
    "dist",
    ".next",
    ".nuxt",
    ".venv",
    "venv",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".cache",
    "Pods",
    "DerivedData",
    ".DS_Store",
];

static CHECKPOINT_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckpointRecord {
    pub id: String,
    pub ts: u64,
    pub client: String,
    pub project: String,
    pub cwd: String,
    pub cmd: String,
    pub file_count: usize,
    pub total_bytes: u64,
    pub apfs_cloned: bool,
    #[serde(default)]
    pub restored: bool,
    #[serde(default)]
    pub restored_ts: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckpointDiff {
    pub id: String,
    pub project: String,
    pub cwd: String,
    pub added: Vec<String>,
    pub modified: Vec<String>,
    pub deleted: Vec<String>,
    pub unchanged_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RewindResult {
    pub id: String,
    pub restored_files: usize,
    pub deleted_new_files: usize,
    pub safety_checkpoint_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CheckpointFileEntry {
    path: String,
    size: u64,
    #[allow(dead_code)]
    mtime_ms: u64,
    fnv1a_64: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CheckpointManifest {
    record: CheckpointRecord,
    #[serde(default)]
    files: Vec<CheckpointFileEntry>,
}

#[derive(Debug, Deserialize)]
struct ManifestRecordOnly {
    record: CheckpointRecord,
}

struct WalkedFile {
    rel_path: String,
    abs_path: PathBuf,
    size: u64,
    mtime_ms: u64,
}

pub fn checkpoints_dir() -> PathBuf {
    let env_override = std::env::var("AIRLOCK_CHECKPOINTS_DIR").ok();
    resolve_checkpoints_dir(env_override.as_deref(), &metrics::app_support_dir())
}

fn resolve_checkpoints_dir(env_override: Option<&str>, app_support: &Path) -> PathBuf {
    if let Some(raw) = env_override {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    app_support.join("checkpoints")
}

/// Captures a point-in-time snapshot of `cwd` using zero-copy APFS clones on macOS
/// (falling back cleanly to standard file copies on cross-volume or non-APFS filesystems).
pub fn create_checkpoint(cwd: &Path, client: &str, cmd: &str) -> Result<CheckpointRecord, String> {
    create_checkpoint_in(&checkpoints_dir(), cwd, client, cmd)
}

/// Lists stored checkpoints newest-first, capped at `limit`.
pub fn list_checkpoints(limit: usize) -> Vec<CheckpointRecord> {
    list_checkpoints_in(&checkpoints_dir(), limit)
}

/// Computes the exact added, modified, deleted, and unchanged file summary between
/// checkpoint `id` and the current workspace on disk.
pub fn diff_checkpoint(id: &str) -> Result<CheckpointDiff, String> {
    diff_checkpoint_in(&checkpoints_dir(), id)
}

/// Rewinds the workspace back to checkpoint `id` after taking a reversible safety checkpoint,
/// restoring modified/deleted files, removing newly created tracked files, marking the
/// checkpoint restored, and recording a `"rewound"` audit event.
pub fn rewind_checkpoint(id: &str) -> Result<RewindResult, String> {
    rewind_checkpoint_in(&checkpoints_dir(), id, None)
}

fn create_checkpoint_in(
    root: &Path,
    cwd: &Path,
    client: &str,
    cmd: &str,
) -> Result<CheckpointRecord, String> {
    create_checkpoint_internal(root, cwd, client, cmd, None)
}

fn create_checkpoint_internal(
    root: &Path,
    cwd: &Path,
    client: &str,
    cmd: &str,
    protected_id: Option<&str>,
) -> Result<CheckpointRecord, String> {
    let cwd_meta = fs::metadata(cwd)
        .map_err(|e| format!("failed to inspect workspace '{}': {e}", cwd.display()))?;
    if !cwd_meta.is_dir() {
        return Err(format!(
            "checkpoint cwd '{}' is not a directory",
            cwd.display()
        ));
    }

    let canonical_cwd = fs::canonicalize(cwd)
        .map_err(|e| format!("failed to canonicalize '{}': {e}", cwd.display()))?;

    fs::create_dir_all(root).map_err(|e| {
        format!(
            "failed to create checkpoints root '{}': {e}",
            root.display()
        )
    })?;
    let canonical_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());

    let ts = metrics::now_unix_ms();
    let id = make_checkpoint_id(ts);
    let cp_dir = root.join(&id);
    let files_dir = cp_dir.join("files");

    fs::create_dir_all(&files_dir).map_err(|e| {
        format!(
            "failed to create checkpoint directory '{}': {e}",
            files_dir.display()
        )
    })?;

    let build_result = populate_checkpoint_dir(
        &cp_dir,
        &files_dir,
        &canonical_cwd,
        &canonical_root,
        &id,
        ts,
        client,
        cmd,
    );

    match build_result {
        Ok(record) => {
            prune_checkpoints_in(root, MAX_CHECKPOINTS, protected_id);
            Ok(record)
        }
        Err(err) => {
            let _ = fs::remove_dir_all(&cp_dir);
            Err(err)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn populate_checkpoint_dir(
    cp_dir: &Path,
    files_dir: &Path,
    canonical_cwd: &Path,
    canonical_root: &Path,
    id: &str,
    ts: u64,
    client: &str,
    cmd: &str,
) -> Result<CheckpointRecord, String> {
    let walked = walk_workspace(canonical_cwd, Some(canonical_root))?;
    let mut entries = Vec::with_capacity(walked.len());
    let mut total_bytes = 0u64;
    let mut cloned_files = 0usize;

    for item in walked {
        let hash = match hash_file_fnv1a(&item.abs_path) {
            Ok(h) => h,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                return Err(format!(
                    "failed to hash '{}': {e}",
                    item.abs_path.display()
                ));
            }
        };

        let dst = join_safe_rel_path(files_dir, &item.rel_path)?;
        match clone_or_copy_file(&item.abs_path, &dst) {
            Ok(true) => cloned_files += 1,
            Ok(false) => {}
            Err(_) if is_not_found_err(&item.abs_path) => continue,
            Err(e) => return Err(e),
        }

        total_bytes = total_bytes.saturating_add(item.size);
        entries.push(CheckpointFileEntry {
            path: item.rel_path,
            size: item.size,
            mtime_ms: item.mtime_ms,
            fnv1a_64: hash,
        });
    }

    let client_label = {
        let trimmed = client.trim();
        if trimmed.is_empty() {
            "unknown".to_string()
        } else {
            trimmed.to_string()
        }
    };

    let record = CheckpointRecord {
        id: id.to_string(),
        ts,
        client: client_label,
        project: policy::project_label_from_cwd(Some(canonical_cwd)),
        cwd: canonical_cwd.to_string_lossy().into_owned(),
        cmd: policy::scrubbed_preview(cmd),
        file_count: entries.len(),
        total_bytes,
        apfs_cloned: !entries.is_empty() && cloned_files > 0,
        restored: false,
        restored_ts: None,
    };

    let manifest = CheckpointManifest {
        record: record.clone(),
        files: entries,
    };
    write_manifest_atomic(cp_dir, &manifest)?;
    Ok(record)
}

fn list_checkpoints_in(root: &Path, limit: usize) -> Vec<CheckpointRecord> {
    if limit == 0 {
        return Vec::new();
    }
    let Ok(read_dir) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for entry_res in read_dir {
        let Ok(entry) = entry_res else {
            continue;
        };
        if !entry.file_type().is_ok_and(|ft| ft.is_dir()) {
            continue;
        }
        if let Ok(rec) = load_record_only(&entry.path()) {
            records.push(rec);
        }
    }
    records.sort_by(|a, b| b.ts.cmp(&a.ts).then_with(|| b.id.cmp(&a.id)));
    if records.len() > limit {
        records.truncate(limit);
    }
    records
}

fn diff_checkpoint_in(root: &Path, id: &str) -> Result<CheckpointDiff, String> {
    validate_checkpoint_id(id)?;
    let manifest = load_manifest(&root.join(id), id)?;
    diff_checkpoint_with_manifest(root, &manifest)
}

fn diff_checkpoint_with_manifest(
    root: &Path,
    manifest: &CheckpointManifest,
) -> Result<CheckpointDiff, String> {
    let cwd = PathBuf::from(&manifest.record.cwd);
    if !fs::metadata(&cwd).is_ok_and(|m| m.is_dir()) {
        return Err(format!(
            "checkpoint workspace '{}' does not exist or is not a directory",
            cwd.display()
        ));
    }

    let canonical_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let walked = walk_workspace(&cwd, Some(&canonical_root))?;

    let mut current_files: BTreeMap<String, (PathBuf, u64)> = BTreeMap::new();
    for item in walked {
        current_files.insert(item.rel_path, (item.abs_path, item.size));
    }

    let mut manifest_map: BTreeMap<&str, &CheckpointFileEntry> = BTreeMap::new();
    for entry in &manifest.files {
        manifest_map.insert(entry.path.as_str(), entry);
    }

    let mut added = Vec::new();
    let mut modified = Vec::new();
    let mut deleted = Vec::new();
    let mut unchanged_count = 0usize;

    for (&rel, &entry) in &manifest_map {
        if let Some((abs_path, cur_size)) = current_files.get(rel) {
            if *cur_size != entry.size {
                modified.push(rel.to_string());
            } else if hash_file_fnv1a(abs_path).is_ok_and(|h| h == entry.fnv1a_64) {
                unchanged_count += 1;
            } else {
                modified.push(rel.to_string());
            }
        } else {
            // Re-check disk directly in case the file grew past MAX_FILE_BYTES, was replaced
            // by a symlink/directory, or was pushed past MAX_FILES_PER_CHECKPOINT.
            let disk_path = join_safe_rel_path(&cwd, rel)?;
            match fs::symlink_metadata(&disk_path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    deleted.push(rel.to_string());
                }
                Err(_) => {
                    modified.push(rel.to_string());
                }
                Ok(meta) => {
                    if !meta.file_type().is_file() || meta.len() != entry.size {
                        modified.push(rel.to_string());
                    } else if hash_file_fnv1a(&disk_path).is_ok_and(|h| h == entry.fnv1a_64) {
                        unchanged_count += 1;
                    } else {
                        modified.push(rel.to_string());
                    }
                }
            }
        }
    }

    for rel in current_files.keys() {
        if !manifest_map.contains_key(rel.as_str()) {
            added.push(rel.clone());
        }
    }

    added.sort();
    modified.sort();
    deleted.sort();

    Ok(CheckpointDiff {
        id: manifest.record.id.clone(),
        project: manifest.record.project.clone(),
        cwd: manifest.record.cwd.clone(),
        added,
        modified,
        deleted,
        unchanged_count,
    })
}

fn rewind_checkpoint_in(
    root: &Path,
    id: &str,
    audit_path_override: Option<&Path>,
) -> Result<RewindResult, String> {
    validate_checkpoint_id(id)?;
    let cp_dir = root.join(id);
    let mut manifest = load_manifest(&cp_dir, id)?;

    let cwd = PathBuf::from(&manifest.record.cwd);
    if !fs::metadata(&cwd).is_ok_and(|m| m.is_dir()) {
        return Err(format!(
            "checkpoint workspace '{}' does not exist or is not a directory",
            cwd.display()
        ));
    }

    let files_dir = cp_dir.join("files");
    if manifest.record.file_count > 0 && !fs::metadata(&files_dir).is_ok_and(|m| m.is_dir()) {
        return Err(format!(
            "checkpoint '{id}' file archive '{}' is missing",
            files_dir.display()
        ));
    }

    // Create a reversible safety checkpoint of the pre-rewind workspace while protecting
    // the target checkpoint `id` from auto-pruning.
    let safety_cmd = format!("pre-rewind safety snapshot before restoring {id}");
    let safety_checkpoint_id = create_checkpoint_internal(
        root,
        &cwd,
        "airlock-rewind",
        &safety_cmd,
        Some(id),
    )
    .ok()
    .map(|rec| rec.id);

    let diff = diff_checkpoint_with_manifest(root, &manifest)?;

    let mut restored_files = 0usize;
    for rel in diff.modified.iter().chain(diff.deleted.iter()) {
        let src = join_safe_rel_path(&files_dir, rel)?;
        if !fs::symlink_metadata(&src).is_ok_and(|m| m.file_type().is_file()) {
            return Err(format!(
                "checkpoint '{id}' is missing archived file '{rel}'"
            ));
        }
        ensure_safe_parent_dirs(&cwd, rel)?;
        let dst = join_safe_rel_path(&cwd, rel)?;
        restore_file_atomically(&src, &dst)?;
        restored_files += 1;
    }

    let mut deleted_new_files = 0usize;
    for rel in &diff.added {
        let target = join_safe_rel_path(&cwd, rel)?;
        if fs::symlink_metadata(&target).is_ok_and(|m| m.file_type().is_file()) {
            fs::remove_file(&target).map_err(|e| {
                format!(
                    "failed to remove newly added file '{}' during rewind: {e}",
                    target.display()
                )
            })?;
            remove_empty_parent_dirs(&cwd, &target);
            deleted_new_files += 1;
        }
    }

    let now = metrics::now_unix_ms();
    manifest.record.restored = true;
    manifest.record.restored_ts = Some(now);
    write_manifest_atomic(&cp_dir, &manifest)?;

    let audit_ev = policy::AuditEvent {
        id: policy::make_audit_id(),
        ts: now,
        action: "rewound".to_string(),
        client: manifest.record.client.clone(),
        project: manifest.record.project.clone(),
        risk_level: "mutating".to_string(),
        command_preview: policy::scrubbed_preview(&format!(
            "rewind {id} ({})",
            manifest.record.cmd
        )),
        reasons: vec![format!(
            "Rewound checkpoint {id}: restored {restored_files} file(s), removed {deleted_new_files} new file(s)"
        )],
        categories: Vec::new(),
        secret_count: 0,
    };
    match audit_path_override {
        Some(path) => policy::append_audit_event_to(path, &audit_ev),
        None => policy::append_audit_event(&audit_ev),
    }

    Ok(RewindResult {
        id: id.to_string(),
        restored_files,
        deleted_new_files,
        safety_checkpoint_id,
    })
}

fn make_checkpoint_id(ts: u64) -> String {
    let seq = CHECKPOINT_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    format!("chk_{ts}_{pid}_{seq:06}")
}

fn validate_checkpoint_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(format!("invalid checkpoint id '{id}'"));
    }
    Ok(())
}

fn validate_rel_path(rel: &str) -> Result<(), String> {
    if rel.is_empty()
        || rel.starts_with('/')
        || rel.ends_with('/')
        || rel.contains('\\')
        || rel.contains('\0')
    {
        return Err(format!("invalid relative checkpoint path '{rel}'"));
    }
    for part in rel.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(format!("invalid relative checkpoint path '{rel}'"));
        }
    }
    Ok(())
}

fn join_safe_rel_path(base: &Path, rel: &str) -> Result<PathBuf, String> {
    validate_rel_path(rel)?;
    let mut out = base.to_path_buf();
    for part in rel.split('/') {
        out.push(part);
    }
    Ok(out)
}

fn relative_unix_path(base: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(base).ok()?;
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_str()?;
                if s.is_empty() || s.contains('/') || s.contains('\\') || s.contains('\0') {
                    return None;
                }
                parts.push(s);
            }
            _ => return None,
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn should_skip_name(name: &str) -> bool {
    SKIPPED_NAMES.contains(&name)
}

fn walk_workspace(
    root_dir: &Path,
    skip_abs_dir: Option<&Path>,
) -> Result<Vec<WalkedFile>, String> {
    let mut files = Vec::new();
    walk_dir_recursive(root_dir, root_dir, skip_abs_dir, &mut files)?;
    Ok(files)
}

fn walk_dir_recursive(
    base: &Path,
    dir: &Path,
    skip_abs_dir: Option<&Path>,
    out: &mut Vec<WalkedFile>,
) -> Result<(), String> {
    if out.len() >= MAX_FILES_PER_CHECKPOINT {
        return Ok(());
    }

    let read_dir = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if dir == base => {
            return Err(format!("failed to read workspace '{}': {e}", dir.display()));
        }
        Err(_) => return Ok(()),
    };

    let mut entries: Vec<(String, PathBuf, fs::FileType)> = Vec::new();
    for entry_res in read_dir {
        let Ok(entry) = entry_res else {
            continue;
        };
        let file_name = entry.file_name();
        let Some(name_str) = file_name.to_str() else {
            continue;
        };
        if should_skip_name(name_str) {
            continue;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        // Never follow or archive symbolic links.
        if ft.is_symlink() {
            continue;
        }
        entries.push((name_str.to_string(), entry.path(), ft));
    }

    entries.sort_by(|a, b| a.0.cmp(&b.0));

    for (_, path, ft) in entries {
        if out.len() >= MAX_FILES_PER_CHECKPOINT {
            break;
        }
        if ft.is_dir() {
            if skip_abs_dir.is_some_and(|skip| path == skip) {
                continue;
            }
            walk_dir_recursive(base, &path, skip_abs_dir, out)?;
        } else if ft.is_file() {
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                continue;
            }
            let size = meta.len();
            if size > MAX_FILE_BYTES {
                continue;
            }
            let Some(rel_path) = relative_unix_path(base, &path) else {
                continue;
            };
            out.push(WalkedFile {
                rel_path,
                abs_path: path,
                size,
                mtime_ms: metadata_mtime_ms(&meta),
            });
        }
    }

    Ok(())
}

fn metadata_mtime_ms(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn hash_file_fnv1a(path: &Path) -> Result<u64, std::io::Error> {
    let mut file = File::open(path)?;
    let mut hash = FNV_OFFSET_BASIS;
    let mut buf = [0u8; 32 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
    }
    Ok(hash)
}

#[cfg(target_os = "macos")]
fn try_apfs_clone_file(src: &Path, dst: &Path) -> Result<bool, std::io::Error> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let c_src = CString::new(src.as_os_str().as_bytes()).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "source path contains NUL byte",
        )
    })?;
    let c_dst = CString::new(dst.as_os_str().as_bytes()).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "destination path contains NUL byte",
        )
    })?;

    // SAFETY: `c_src` and `c_dst` are valid NUL-terminated C strings.
    let rc = unsafe {
        libc::clonefile(
            c_src.as_ptr(),
            c_dst.as_ptr(),
            CLONE_NOFOLLOW | CLONE_NOOWNERCOPY,
        )
    };
    if rc == 0 {
        return Ok(true);
    }

    let err = std::io::Error::last_os_error();
    match err.raw_os_error() {
        Some(
            libc::EXDEV
            | libc::ENOTSUP
            | libc::EOPNOTSUPP
            | libc::EINVAL
            | libc::ENOSYS
            | libc::EPERM,
        ) => Ok(false),
        _ => Err(err),
    }
}

fn clone_or_copy_file(src: &Path, dst: &Path) -> Result<bool, String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }

    #[cfg(target_os = "macos")]
    {
        match try_apfs_clone_file(src, dst) {
            Ok(true) => return Ok(true),
            Ok(false) => {}
            Err(e) => {
                return Err(format!(
                    "failed to clone '{}' -> '{}': {e}",
                    src.display(),
                    dst.display()
                ));
            }
        }
    }

    fs::copy(src, dst).map_err(|e| {
        format!(
            "failed to copy '{}' -> '{}': {e}",
            src.display(),
            dst.display()
        )
    })?;
    Ok(false)
}

fn is_not_found_err(path: &Path) -> bool {
    matches!(
        fs::symlink_metadata(path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound
    )
}

fn ensure_safe_parent_dirs(cwd: &Path, rel: &str) -> Result<(), String> {
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.len() <= 1 {
        return Ok(());
    }

    let mut cur = cwd.to_path_buf();
    for part in &parts[..parts.len() - 1] {
        cur.push(part);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_dir() {
                    continue;
                }
                if let Err(e) = fs::remove_file(&cur) {
                    if fs::remove_dir(&cur).is_err() {
                        return Err(format!(
                            "failed to remove non-directory path '{}' before restoring '{rel}': {e}",
                            cur.display()
                        ));
                    }
                }
                fs::create_dir(&cur).map_err(|e| {
                    format!("failed to create directory '{}': {e}", cur.display())
                })?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&cur).map_err(|e| {
                    format!("failed to create directory '{}': {e}", cur.display())
                })?;
            }
            Err(e) => {
                return Err(format!("failed to inspect '{}': {e}", cur.display()));
            }
        }
    }

    Ok(())
}

fn restore_file_atomically(src: &Path, dst: &Path) -> Result<(), String> {
    if fs::symlink_metadata(dst).is_ok_and(|m| m.file_type().is_dir()) {
        fs::remove_dir_all(dst).map_err(|e| {
            format!(
                "failed to remove directory '{}' obstructing file restore: {e}",
                dst.display()
            )
        })?;
    }

    let parent = dst
        .parent()
        .ok_or_else(|| format!("destination '{}' has no parent directory", dst.display()))?;
    let seq = CHECKPOINT_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(
        ".airlock_rewind_{}_{seq}.tmp",
        std::process::id()
    ));

    if let Err(e) = clone_or_copy_file(src, &tmp) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }

    #[cfg(windows)]
    if fs::symlink_metadata(dst).is_ok() {
        let _ = fs::remove_file(dst);
    }

    if let Err(e) = fs::rename(&tmp, dst) {
        let _ = fs::remove_file(&tmp);
        return Err(format!(
            "failed to replace '{}' during rewind: {e}",
            dst.display()
        ));
    }

    Ok(())
}

fn remove_empty_parent_dirs(cwd: &Path, removed_file: &Path) {
    let mut cur = removed_file.parent();
    while let Some(dir) = cur {
        if dir == cwd || !dir.starts_with(cwd) {
            break;
        }
        let is_real_dir = fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_dir());
        if !is_real_dir || fs::remove_dir(dir).is_err() {
            break;
        }
        cur = dir.parent();
    }
}

fn load_record_only(cp_dir: &Path) -> Result<CheckpointRecord, String> {
    let manifest_path = cp_dir.join("manifest.json");
    let raw = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("failed to read '{}': {e}", manifest_path.display()))?;
    let parsed: ManifestRecordOnly = serde_json::from_str(&raw)
        .map_err(|e| format!("failed to parse '{}': {e}", manifest_path.display()))?;
    Ok(parsed.record)
}

fn load_manifest(cp_dir: &Path, id: &str) -> Result<CheckpointManifest, String> {
    let manifest_path = cp_dir.join("manifest.json");
    let raw = fs::read_to_string(&manifest_path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("checkpoint '{id}' not found")
        } else {
            format!("failed to read checkpoint '{id}': {e}")
        }
    })?;
    serde_json::from_str(&raw)
        .map_err(|e| format!("failed to parse manifest for checkpoint '{id}': {e}"))
}

fn write_manifest_atomic(cp_dir: &Path, manifest: &CheckpointManifest) -> Result<(), String> {
    let json = serde_json::to_string_pretty(manifest)
        .map_err(|e| format!("failed to serialize checkpoint manifest: {e}"))?;
    let seq = CHECKPOINT_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = cp_dir.join(format!("manifest.tmp.{}.{seq}.json", std::process::id()));
    let manifest_path = cp_dir.join("manifest.json");
    fs::write(&tmp_path, format!("{json}\n"))
        .map_err(|e| format!("failed to write '{}': {e}", tmp_path.display()))?;

    #[cfg(windows)]
    if manifest_path.exists() {
        let _ = fs::remove_file(&manifest_path);
    }

    fs::rename(&tmp_path, &manifest_path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("failed to replace '{}': {e}", manifest_path.display())
    })
}

fn prune_checkpoints_in(root: &Path, max_keep: usize, protected_id: Option<&str>) {
    let Ok(read_dir) = fs::read_dir(root) else {
        return;
    };
    let mut entries: Vec<(u64, String, PathBuf)> = Vec::new();
    for entry_res in read_dir {
        let Ok(entry) = entry_res else {
            continue;
        };
        if !entry.file_type().is_ok_and(|ft| ft.is_dir()) {
            continue;
        }
        let path = entry.path();
        if let Ok(rec) = load_record_only(&path) {
            entries.push((rec.ts, rec.id, path));
        }
    }
    if entries.len() <= max_keep {
        return;
    }

    // Sort newest first so reversing iterates oldest first.
    entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));

    let mut excess = entries.len() - max_keep;
    for (_, id, path) in entries.into_iter().rev() {
        if excess == 0 {
            break;
        }
        if protected_id.is_some_and(|p| p == id) {
            continue;
        }
        let _ = fs::remove_dir_all(&path);
        excess -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(label: &str) -> Self {
            let seq = CHECKPOINT_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "airlock_checkpoint_test_{label}_{}_{seq}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create test temp dir");
            Self { path }
        }

        fn child(&self, rel: &str) -> PathBuf {
            self.path.join(rel)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn write_test_file(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(path, content).expect("write test file");
    }

    #[test]
    fn create_list_and_skip_ephemeral_dirs() {
        let sandbox = TestDir::new("create_list");
        let ws = sandbox.child("my_project");
        let root = sandbox.child("checkpoints");

        write_test_file(&ws.join("src/main.rs"), "fn main() {}\n");
        write_test_file(&ws.join("README.md"), "# Airlock\n");
        write_test_file(&ws.join(".git/HEAD"), "ref: refs/heads/main\n");
        write_test_file(&ws.join("node_modules/pkg/index.js"), "module.exports = 1;\n");
        write_test_file(&ws.join("target/debug/app"), "binary");
        write_test_file(&ws.join(".DS_Store"), "finder");

        let cp1 = create_checkpoint_in(&root, &ws, "claude-code", "rm -rf ./tmp").unwrap();
        assert_eq!(cp1.project, "my_project");
        assert_eq!(cp1.client, "claude-code");
        assert_eq!(cp1.file_count, 2);
        assert_eq!(cp1.total_bytes, ("fn main() {}\n".len() + "# Airlock\n".len()) as u64);
        assert!(!cp1.restored);
        assert!(cp1.restored_ts.is_none());

        #[cfg(target_os = "macos")]
        {
            if let (Some((m1, _, is_apfs1)), Some((m2, _, is_apfs2))) = (
                crate::runner_win::inspect_volume(&ws),
                crate::runner_win::inspect_volume(&root),
            ) {
                if is_apfs1 && is_apfs2 && m1 == m2 {
                    assert!(cp1.apfs_cloned, "expected zero-copy APFS clone on same APFS volume");
                }
            }
        }

        let cp2 = create_checkpoint_in(
            &root,
            &ws,
            "cursor",
            "curl -H 'Authorization: Bearer ghp_1234567890abcdef1234567890abcdef1234' https://api.github.com",
        )
        .unwrap();
        assert!(!cp2.cmd.contains("ghp_1234567890abcdef1234567890abcdef1234"));

        let list = list_checkpoints_in(&root, 10);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, cp2.id);
        assert_eq!(list[1].id, cp1.id);

        let limited = list_checkpoints_in(&root, 1);
        assert_eq!(limited.len(), 1);
        assert_eq!(limited[0].id, cp2.id);
    }

    #[test]
    fn diff_detects_added_modified_same_size_and_deleted() {
        let sandbox = TestDir::new("diff_accuracy");
        let ws = sandbox.child("repo");
        let root = sandbox.child("checkpoints");

        write_test_file(&ws.join("keep.txt"), "stay the same");
        write_test_file(&ws.join("same_size.txt"), "hello");
        write_test_file(&ws.join("grow.txt"), "short");
        write_test_file(&ws.join("nested/gone.txt"), "bye");
        write_test_file(&ws.join(".git/config"), "[core]\n");

        let cp = create_checkpoint_in(&root, &ws, "codex", "sed -i 's/a/b/g' *").unwrap();
        assert_eq!(cp.file_count, 4);

        // Mutate workspace: same-size edit, size-changing edit, delete, add, and skipped-dir write.
        write_test_file(&ws.join("same_size.txt"), "world");
        write_test_file(&ws.join("grow.txt"), "much longer content now");
        fs::remove_file(ws.join("nested/gone.txt")).unwrap();
        write_test_file(&ws.join("brand_new.txt"), "fresh");
        write_test_file(&ws.join("new_dir/sub.txt"), "nested fresh");
        write_test_file(&ws.join(".git/index"), "ignored");
        write_test_file(&ws.join("node_modules/a/b.js"), "ignored");

        let diff = diff_checkpoint_in(&root, &cp.id).unwrap();
        assert_eq!(diff.id, cp.id);
        assert_eq!(diff.project, "repo");
        assert_eq!(diff.unchanged_count, 1);
        assert_eq!(diff.added, vec!["brand_new.txt", "new_dir/sub.txt"]);
        assert_eq!(diff.modified, vec!["grow.txt", "same_size.txt"]);
        assert_eq!(diff.deleted, vec!["nested/gone.txt"]);
    }

    #[test]
    fn rewind_restores_workspace_creates_safety_checkpoint_and_logs_audit() {
        let sandbox = TestDir::new("rewind_full");
        let ws = sandbox.child("app");
        let root = sandbox.child("checkpoints");
        let audit_path = sandbox.child("audit.jsonl");

        write_test_file(&ws.join("keep.txt"), "constant");
        write_test_file(&ws.join("config.json"), "{\"v\":1}");
        write_test_file(&ws.join("src/lib.rs"), "pub fn ok() -> bool { true }\n");
        write_test_file(&ws.join(".git/HEAD"), "ref: refs/heads/main\n");

        let cp = create_checkpoint_in(&root, &ws, "antigravity", "rm -rf src").unwrap();

        // Destructively mutate workspace.
        write_test_file(&ws.join("config.json"), "{\"v\":9}");
        fs::remove_dir_all(ws.join("src")).unwrap();
        write_test_file(&ws.join("rogue.txt"), "created by agent");
        write_test_file(&ws.join("rogue_dir/nested/file.txt"), "nested junk");
        write_test_file(&ws.join(".git/new_ref"), "must stay intact");

        let rewind = rewind_checkpoint_in(&root, &cp.id, Some(&audit_path)).unwrap();
        assert_eq!(rewind.id, cp.id);
        assert_eq!(rewind.restored_files, 2);
        assert_eq!(rewind.deleted_new_files, 2);
        let safety_id = rewind
            .safety_checkpoint_id
            .expect("rewind must create a reversible safety checkpoint");
        assert_ne!(safety_id, cp.id);

        // Verify workspace matches original checkpoint exactly.
        assert_eq!(fs::read_to_string(ws.join("keep.txt")).unwrap(), "constant");
        assert_eq!(fs::read_to_string(ws.join("config.json")).unwrap(), "{\"v\":1}");
        assert_eq!(
            fs::read_to_string(ws.join("src/lib.rs")).unwrap(),
            "pub fn ok() -> bool { true }\n"
        );
        assert!(!ws.join("rogue.txt").exists());
        assert!(!ws.join("rogue_dir").exists());
        assert_eq!(
            fs::read_to_string(ws.join(".git/new_ref")).unwrap(),
            "must stay intact"
        );

        let clean_diff = diff_checkpoint_in(&root, &cp.id).unwrap();
        assert!(clean_diff.added.is_empty());
        assert!(clean_diff.modified.is_empty());
        assert!(clean_diff.deleted.is_empty());
        assert_eq!(clean_diff.unchanged_count, 3);

        // Verify checkpoint record updated to restored=true + restored_ts.
        let list = list_checkpoints_in(&root, 10);
        let rewound_rec = list.iter().find(|r| r.id == cp.id).unwrap();
        assert!(rewound_rec.restored);
        assert!(rewound_rec.restored_ts.is_some());

        // Verify audit log recorded the rewind event.
        let events = policy::read_audit_events_from(&audit_path, 10);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].action, "rewound");
        assert_eq!(events[0].project, "app");
        assert!(events[0].command_preview.contains(&cp.id));

        // Verify rewind itself is reversible via the safety checkpoint.
        let undo_rewind = rewind_checkpoint_in(&root, &safety_id, Some(&audit_path)).unwrap();
        assert_eq!(undo_rewind.id, safety_id);
        assert_eq!(fs::read_to_string(ws.join("config.json")).unwrap(), "{\"v\":9}");
        assert!(!ws.join("src/lib.rs").exists());
        assert_eq!(
            fs::read_to_string(ws.join("rogue.txt")).unwrap(),
            "created by agent"
        );
        assert_eq!(
            fs::read_to_string(ws.join("rogue_dir/nested/file.txt")).unwrap(),
            "nested junk"
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_never_traversed_or_mutated() {
        use std::os::unix::fs::symlink;

        let sandbox = TestDir::new("symlinks");
        let ws = sandbox.child("ws");
        let outside = sandbox.child("outside");
        let root = sandbox.child("checkpoints");
        let audit_path = sandbox.child("audit.jsonl");

        write_test_file(&outside.join("secret.txt"), "do_not_touch");
        write_test_file(&ws.join("real.txt"), "original_real");
        symlink(outside.join("secret.txt"), ws.join("link_file.txt")).unwrap();
        symlink(&outside, ws.join("link_dir")).unwrap();

        let cp = create_checkpoint_in(&root, &ws, "claude-code", "ln -s").unwrap();
        assert_eq!(cp.file_count, 1);

        // Replace the tracked regular file with a symlink to the external file!
        fs::remove_file(ws.join("real.txt")).unwrap();
        symlink(outside.join("secret.txt"), ws.join("real.txt")).unwrap();

        let diff = diff_checkpoint_in(&root, &cp.id).unwrap();
        assert!(diff.added.is_empty());
        assert_eq!(diff.modified, vec!["real.txt"]);
        assert!(diff.deleted.is_empty());

        let rewind = rewind_checkpoint_in(&root, &cp.id, Some(&audit_path)).unwrap();
        assert_eq!(rewind.restored_files, 1);
        assert_eq!(rewind.deleted_new_files, 0);

        // `real.txt` must be restored as a real regular file without clobbering `outside/secret.txt`.
        let real_meta = fs::symlink_metadata(ws.join("real.txt")).unwrap();
        assert!(real_meta.file_type().is_file());
        assert!(!real_meta.file_type().is_symlink());
        assert_eq!(fs::read_to_string(ws.join("real.txt")).unwrap(), "original_real");
        assert_eq!(
            fs::read_to_string(outside.join("secret.txt")).unwrap(),
            "do_not_touch"
        );
    }

    #[test]
    fn prunes_oldest_checkpoints_past_25_and_protects_rewind_target() {
        let sandbox = TestDir::new("prune_25");
        let ws = sandbox.child("proj");
        let root = sandbox.child("checkpoints");
        let audit_path = sandbox.child("audit.jsonl");

        write_test_file(&ws.join("a.txt"), "initial");

        let mut created_ids = Vec::new();
        for i in 0..30 {
            write_test_file(&ws.join("a.txt"), &format!("rev_{i}"));
            let rec = create_checkpoint_in(&root, &ws, "cli", &format!("step {i}")).unwrap();
            created_ids.push(rec.id);
        }

        let listed = list_checkpoints_in(&root, 100);
        assert_eq!(listed.len(), MAX_CHECKPOINTS);

        // Oldest 5 must be pruned from both listing and disk.
        for pruned_id in &created_ids[..5] {
            assert!(!listed.iter().any(|r| r.id == *pruned_id));
            assert!(!root.join(pruned_id).exists());
        }
        // Newest 25 must remain in newest-first order.
        let expected_newest: Vec<&str> = created_ids[5..].iter().rev().map(String::as_str).collect();
        let actual_ids: Vec<&str> = listed.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(actual_ids, expected_newest);

        // Rewinding the oldest surviving checkpoint at capacity must not prune the target itself.
        let oldest_surviving = created_ids[5].clone();
        let rewind = rewind_checkpoint_in(&root, &oldest_surviving, Some(&audit_path)).unwrap();
        assert_eq!(rewind.id, oldest_surviving);
        assert!(rewind.safety_checkpoint_id.is_some());
        assert_eq!(fs::read_to_string(ws.join("a.txt")).unwrap(), "rev_5");

        let after_rewind = list_checkpoints_in(&root, 100);
        assert_eq!(after_rewind.len(), MAX_CHECKPOINTS);
        let rewound = after_rewind
            .iter()
            .find(|r| r.id == oldest_surviving)
            .expect("rewound target checkpoint must still exist after safety snapshot prune");
        assert!(rewound.restored);
        assert!(rewound.restored_ts.is_some());
    }

    #[test]
    fn rejects_invalid_or_missing_ids_and_resolves_env_override() {
        let sandbox = TestDir::new("validation");
        let root = sandbox.child("checkpoints");
        fs::create_dir_all(&root).unwrap();

        for bad_id in ["", ".", "..", "../etc", "a/b", "a\\b", "bad id"] {
            assert!(diff_checkpoint_in(&root, bad_id).is_err());
            assert!(rewind_checkpoint_in(&root, bad_id, None).is_err());
        }
        assert!(diff_checkpoint_in(&root, "chk_does_not_exist").is_err());
        assert!(rewind_checkpoint_in(&root, "chk_does_not_exist", None).is_err());

        let app_dir = Path::new("/tmp/airlock_support");
        assert_eq!(
            resolve_checkpoints_dir(None, app_dir),
            PathBuf::from("/tmp/airlock_support/checkpoints")
        );
        assert_eq!(
            resolve_checkpoints_dir(Some("   "), app_dir),
            PathBuf::from("/tmp/airlock_support/checkpoints")
        );
        assert_eq!(
            resolve_checkpoints_dir(Some("/custom/cp"), app_dir),
            PathBuf::from("/custom/cp")
        );
    }
}
