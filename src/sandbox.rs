use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Configuration for the macOS kernel Seatbelt (`sandbox-exec`) wrapper.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SandboxConfig {
    pub enabled: bool,
    pub read_only: bool,
    pub guard_sensitive_paths: bool,
    pub allowed_roots: Vec<PathBuf>,
    pub home_dir: PathBuf,
    pub app_support_dir: PathBuf,
}

const SENSITIVE_HOME_SUBPATHS: &[&str] = &[
    ".ssh",
    ".aws",
    ".gnupg",
    ".kube",
    ".config/gh",
    ".docker",
    ".npmrc",
    ".netrc",
    ".pypirc",
    "Library/Keychains",
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Arc",
    "Library/Application Support/BraveSoftware",
];

/// Returns `true` on macOS when `/usr/bin/sandbox-exec` is available.
pub fn is_available() -> bool {
    #[cfg(target_os = "macos")]
    {
        Path::new("/usr/bin/sandbox-exec").is_file()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Escapes a string for safe embedding inside a Scheme/SBPL double-quoted literal.
fn escape_sbpl_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\0' => {}
            _ => out.push(ch),
        }
    }
    out
}

/// Normalizes a path for SBPL `(subpath ...)` filters by stripping non-root trailing slashes.
fn normalize_sbpl_path(path: &Path) -> Option<String> {
    let raw = path.to_string_lossy();
    if raw.is_empty() {
        return None;
    }
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        Some("/".to_string())
    } else {
        Some(trimmed.to_string())
    }
}

/// Canonicalizes `path` if it exists, or canonicalizes the deepest existing ancestor
/// and re-appends the remaining path components (important on macOS where `/var` -> `/private/var`
/// and `/tmp` -> `/private/tmp`).
fn canonicalize_best_effort(path: &Path) -> Option<PathBuf> {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return Some(canon);
    }
    let mut cur = path;
    let mut suffix: Vec<&OsStr> = Vec::new();
    while let Some(name) = cur.file_name() {
        suffix.push(name);
        let parent = cur.parent()?;
        if parent.as_os_str().is_empty() {
            break;
        }
        if let Ok(mut canon_parent) = std::fs::canonicalize(parent) {
            for comp in suffix.iter().rev() {
                canon_parent.push(comp);
            }
            return Some(canon_parent);
        }
        cur = parent;
    }
    None
}

/// Returns the normalized original path plus its canonicalized path (if different).
fn expand_path_variants(path: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(norm) = normalize_sbpl_path(path) {
        out.push(norm);
    }
    if let Some(norm_canon) = canonicalize_best_effort(path)
        .and_then(|canon| normalize_sbpl_path(&canon))
    {
        if !out.contains(&norm_canon) {
            out.push(norm_canon);
        }
    }
    out
}

fn push_subpath_rule(profile: &mut String, path: &str) {
    profile.push_str("  (subpath \"");
    profile.push_str(&escape_sbpl_string(path));
    profile.push_str("\")\n");
}

fn push_literal_rule(profile: &mut String, path: &str) {
    profile.push_str("  (literal \"");
    profile.push_str(&escape_sbpl_string(path));
    profile.push_str("\")\n");
}

fn push_standard_dev_and_temp_allows(profile: &mut String) {
    profile.push_str("  (literal \"/dev/null\")\n");
    profile.push_str("  (literal \"/dev/zero\")\n");
    profile.push_str("  (literal \"/dev/tty\")\n");
    profile.push_str("  (subpath \"/dev/fd\")\n");
    profile.push_str("  (subpath \"/tmp\")\n");
    profile.push_str("  (subpath \"/private/tmp\")\n");
    profile.push_str("  (subpath \"/var/folders\")\n");
    profile.push_str("  (subpath \"/private/var/folders\")\n");
}

/// Builds a macOS Seatbelt SBPL `(version 1)` profile string for `cfg`.
pub fn build_seatbelt_profile(cfg: &SandboxConfig) -> String {
    let mut profile = String::from("(version 1)\n(allow default)\n");

    let app_support_variants = if cfg.app_support_dir.as_os_str().is_empty() {
        Vec::new()
    } else {
        expand_path_variants(&cfg.app_support_dir)
    };

    if cfg.read_only {
        profile.push_str("(deny file-write* (subpath \"/\"))\n");
        profile.push_str("(allow file-write*\n");
        push_standard_dev_and_temp_allows(&mut profile);
        profile.push_str(")\n");
    } else if !cfg.allowed_roots.is_empty() {
        let home_variants = if cfg.home_dir.as_os_str().is_empty() {
            Vec::new()
        } else {
            expand_path_variants(&cfg.home_dir)
        };

        // Allow device nodes and temp dirs before denying home_dir so a home_dir
        // located under a temp directory (e.g. in tests) stays fenced cleanly.
        profile.push_str("(allow file-write*\n");
        push_standard_dev_and_temp_allows(&mut profile);
        profile.push_str(")\n");

        if !home_variants.is_empty() {
            profile.push_str("(deny file-write*\n");
            for h in &home_variants {
                push_subpath_rule(&mut profile, h);
            }
            profile.push_str(")\n");
        }

        let mut allowed_write_subpaths: Vec<String> = Vec::new();
        for root in &cfg.allowed_roots {
            if root.as_os_str().is_empty() {
                continue;
            }
            for variant in expand_path_variants(root) {
                if !allowed_write_subpaths.contains(&variant) {
                    allowed_write_subpaths.push(variant);
                }
            }
        }

        if !allowed_write_subpaths.is_empty() {
            profile.push_str("(allow file-write*\n");
            for p in &allowed_write_subpaths {
                push_subpath_rule(&mut profile, p);
            }
            profile.push_str(")\n");
        }
    }

    // Sensitive-path denials come after the write allows because SBPL uses
    // last-matching-rule precedence, preventing any allowed_roots entry from
    // re-opening sensitive credential directories.
    if cfg.guard_sensitive_paths && !cfg.home_dir.as_os_str().is_empty() {
        let mut sensitive_subpaths: Vec<String> = Vec::new();
        for home in expand_path_variants(&cfg.home_dir) {
            let home_path = Path::new(&home);
            for rel in SENSITIVE_HOME_SUBPATHS {
                let full = home_path.join(rel);
                for variant in expand_path_variants(&full) {
                    if !sensitive_subpaths.contains(&variant) {
                        sensitive_subpaths.push(variant);
                    }
                }
            }
        }

        if !sensitive_subpaths.is_empty() {
            profile.push_str("(deny file-read-data\n");
            for p in &sensitive_subpaths {
                push_subpath_rule(&mut profile, p);
            }
            profile.push_str(")\n");

            profile.push_str("(deny file-write*\n");
            for p in &sensitive_subpaths {
                push_subpath_rule(&mut profile, p);
            }
            profile.push_str(")\n");
        }
    }

    // tokenmaxx's own directory holds the engine binary, the policy, the audit trail, and
    // the approval socket. A supervised command must never rewrite any of them, so the
    // whole directory is write-denied and only what a nested `airlock` call needs is
    // handed back: connecting to the approval socket. These rules come last because SBPL
    // gives the last matching rule precedence, which keeps the deny effective even when an
    // allowed root contains the directory.
    if !app_support_variants.is_empty() {
        profile.push_str("(deny file-write*\n");
        for p in &app_support_variants {
            push_subpath_rule(&mut profile, p);
        }
        profile.push_str(")\n");

        profile.push_str("(allow file-write-data\n");
        for p in &app_support_variants {
            push_literal_rule(&mut profile, &format!("{p}/approval.sock"));
        }
        profile.push_str(")\n");

        // Connecting never creates or removes the socket: a rogue listener cannot take its place.
        profile.push_str("(deny file-write-create\n");
        for p in &app_support_variants {
            push_literal_rule(&mut profile, &format!("{p}/approval.sock"));
        }
        profile.push_str(")\n");
        profile.push_str("(deny file-write-unlink\n");
        for p in &app_support_variants {
            push_literal_rule(&mut profile, &format!("{p}/approval.sock"));
        }
        profile.push_str(")\n");
    }

    profile
}

fn has_active_guard(cfg: &SandboxConfig) -> bool {
    cfg.read_only
        || cfg.guard_sensitive_paths
        || !cfg.allowed_roots.is_empty()
        || !cfg.app_support_dir.as_os_str().is_empty()
}

/// Wraps `(program, args)` with `/usr/bin/sandbox-exec -p <profile>` when sandboxing
/// is enabled, available, and at least one guard is active.
#[allow(dead_code)]
pub fn wrap_for_sandbox(
    program: &str,
    args: &[String],
    cfg: &SandboxConfig,
) -> Option<(String, Vec<String>)> {
    if !cfg.enabled || !is_available() || !has_active_guard(cfg) {
        return None;
    }
    let profile = build_seatbelt_profile(cfg);
    let mut wrapped_args = Vec::with_capacity(args.len() + 3);
    wrapped_args.push("-p".to_string());
    wrapped_args.push(profile);
    wrapped_args.push(program.to_string());
    wrapped_args.extend(args.iter().cloned());
    Some(("/usr/bin/sandbox-exec".to_string(), wrapped_args))
}

/// `OsString`-preserving variant of `wrap_for_sandbox` used by session launch and `runner_unix`.
/// On Windows this is a no-op: Seatbelt is macOS-only, and `is_available()` is false.
pub fn wrap_for_sandbox_os(
    program: &Path,
    args: &[OsString],
    cfg: &SandboxConfig,
) -> Option<(PathBuf, Vec<OsString>)> {
    if !cfg.enabled || !is_available() || !has_active_guard(cfg) {
        return None;
    }
    let profile = build_seatbelt_profile(cfg);
    let mut wrapped_args = Vec::with_capacity(args.len() + 3);
    wrapped_args.push(OsString::from("-p"));
    wrapped_args.push(OsString::from(profile));
    wrapped_args.push(program.as_os_str().to_os_string());
    wrapped_args.extend(args.iter().cloned());
    Some((PathBuf::from("/usr/bin/sandbox-exec"), wrapped_args))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_sbpl_string_literals_cleanly() {
        assert_eq!(escape_sbpl_string(r#"/tmp/a"b\c"#), r#"/tmp/a\"b\\c"#);
        assert_eq!(
            escape_sbpl_string("/tmp/line1\n(allow default)\r"),
            r"/tmp/line1\n(allow default)\r"
        );
    }

    #[test]
    fn builds_sensitive_paths_profile_with_escaping() {
        let cfg = SandboxConfig {
            enabled: true,
            read_only: false,
            guard_sensitive_paths: true,
            allowed_roots: Vec::new(),
            home_dir: PathBuf::from(r#"/Users/dev"quoted\dir"#),
            app_support_dir: PathBuf::from("/Users/dev/Library/Application Support/Airlock"),
        };
        let profile = build_seatbelt_profile(&cfg);
        assert!(profile.starts_with("(version 1)\n(allow default)\n"));
        assert!(profile.contains("(deny file-read-data\n"));
        assert!(profile.contains("(deny file-write*\n"));
        for rel in SENSITIVE_HOME_SUBPATHS {
            let full = cfg.home_dir.join(rel);
            let expected = format!(
                "(subpath \"{}\")",
                escape_sbpl_string(&full.to_string_lossy())
            );
            assert!(
                profile.contains(&expected),
                "missing sensitive subpath {expected} in profile:\n{profile}"
            );
        }
    }

    /// Last rule block that starts with `header` and contains `needle`. Extra
    /// canonical variants (for example a Windows `\\?\` path) may follow.
    fn rule_block_index(profile: &str, header: &str, needle: &str) -> Option<usize> {
        let mut from = 0;
        let mut found = None;
        while let Some(rel) = profile[from..].find(header) {
            let start = from + rel;
            let rest = &profile[start..];
            let end = rest.find("\n)\n").map(|i| i + 3).unwrap_or(rest.len());
            if rest[..end].contains(needle) {
                found = Some(start);
            }
            from = start + 1;
        }
        found
    }

    /// Last `(deny file-write*` block that names `app_support`.
    fn app_support_write_deny_index(profile: &str, app_support: &str) -> Option<usize> {
        let needle = format!("(subpath \"{}\")", escape_sbpl_string(app_support));
        rule_block_index(profile, "(deny file-write*\n", &needle)
    }

    #[test]
    fn builds_read_only_profile_with_dev_temp_allows_and_denies_app_support_writes() {
        let cfg = SandboxConfig {
            enabled: true,
            read_only: true,
            guard_sensitive_paths: false,
            allowed_roots: Vec::new(),
            home_dir: PathBuf::from("/Users/alice"),
            app_support_dir: PathBuf::from("/Users/alice/Library/Application Support/Airlock/"),
        };
        let profile = build_seatbelt_profile(&cfg);
        assert!(profile.contains("(deny file-write* (subpath \"/\"))\n"));
        assert!(profile.contains("(literal \"/dev/null\")"));
        assert!(profile.contains("(literal \"/dev/zero\")"));
        assert!(profile.contains("(literal \"/dev/tty\")"));
        assert!(profile.contains("(subpath \"/dev/fd\")"));
        assert!(profile.contains("(subpath \"/tmp\")"));
        assert!(profile.contains("(subpath \"/private/tmp\")"));
        assert!(profile.contains("(subpath \"/var/folders\")"));
        assert!(profile.contains("(subpath \"/private/var/folders\")"));
        // Trailing slash stripped from app_support_dir for valid SBPL.
        assert!(
            app_support_write_deny_index(
                &profile,
                "/Users/alice/Library/Application Support/Airlock"
            )
            .is_some(),
            "missing app-support deny in profile:\n{profile}"
        );
        assert!(!profile.contains("(subpath \"/Users/alice/Library/Application Support/Airlock/\")"));
    }

    #[test]
    fn app_support_deny_survives_canonical_path_variants() {
        let dir = std::env::temp_dir().join(format!(
            "airlock_sbpl_variant_{}",
            std::process::id()
        ));
        let app_support = dir.join("Airlock");
        std::fs::create_dir_all(&app_support).unwrap();
        let cfg = SandboxConfig {
            enabled: true,
            read_only: true,
            guard_sensitive_paths: false,
            allowed_roots: Vec::new(),
            home_dir: dir.clone(),
            app_support_dir: app_support.clone(),
        };
        let profile = build_seatbelt_profile(&cfg);
        let expected = normalize_sbpl_path(&app_support).expect("app support path");
        assert!(
            app_support_write_deny_index(&profile, &expected).is_some(),
            "missing app-support deny in profile:\n{profile}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn builds_profile_that_protects_tokenmaxx_files_in_every_mode() {
        let app_support = "/Users/alice/Library/Application Support/Airlock";
        let socket = format!("{app_support}/approval.sock");
        let modes = [
            // Workspace fence whose root contains the tokenmaxx directory.
            SandboxConfig {
                enabled: true,
                read_only: false,
                guard_sensitive_paths: true,
                allowed_roots: vec![PathBuf::from("/Users/alice")],
                home_dir: PathBuf::from("/Users/alice"),
                app_support_dir: PathBuf::from(app_support),
            },
            SandboxConfig {
                enabled: true,
                read_only: true,
                guard_sensitive_paths: false,
                allowed_roots: Vec::new(),
                home_dir: PathBuf::from("/Users/alice"),
                app_support_dir: PathBuf::from(app_support),
            },
            SandboxConfig {
                enabled: true,
                read_only: false,
                guard_sensitive_paths: false,
                allowed_roots: Vec::new(),
                home_dir: PathBuf::from("/Users/alice"),
                app_support_dir: PathBuf::from(app_support),
            },
        ];
        for cfg in &modes {
            let profile = build_seatbelt_profile(cfg);
            let deny_idx = app_support_write_deny_index(&profile, app_support)
                .unwrap_or_else(|| panic!("missing app-support deny in profile:\n{profile}"));
            // The deny outranks every write allow, including an allowed root around it.
            let last_allow = profile.rfind("(allow file-write*\n").unwrap_or(0);
            assert!(deny_idx > last_allow, "profile:\n{profile}");

            let tail = &profile[deny_idx..];
            let socket_literal = format!("(literal \"{socket}\")");
            assert!(
                rule_block_index(tail, "(allow file-write-data\n", &socket_literal).is_some(),
                "missing approval-socket write-data allow in profile:\n{profile}"
            );
            for operation in ["file-write-create", "file-write-unlink"] {
                assert!(
                    rule_block_index(tail, &format!("(deny {operation}\n"), &socket_literal)
                        .is_some(),
                    "missing approval-socket {operation} deny in profile:\n{profile}"
                );
            }
            assert!(!tail.contains("(allow file-write*\n"));
        }
    }

    #[test]
    fn builds_allowed_roots_profile_with_sensitive_denies_last() {
        let cfg = SandboxConfig {
            enabled: true,
            read_only: false,
            guard_sensitive_paths: true,
            allowed_roots: vec![PathBuf::from("/Users/alice/workspace")],
            home_dir: PathBuf::from("/Users/alice"),
            app_support_dir: PathBuf::from("/Users/alice/Library/Application Support/Airlock"),
        };
        let profile = build_seatbelt_profile(&cfg);
        let deny_home_idx = profile.find("(deny file-write*\n  (subpath \"/Users/alice\")").unwrap();
        let allow_root_idx = profile.find("(subpath \"/Users/alice/workspace\")").unwrap();
        let deny_ssh_idx = profile.find("(deny file-read-data\n").unwrap();
        assert!(deny_home_idx < allow_root_idx);
        assert!(allow_root_idx < deny_ssh_idx);
    }

    #[test]
    fn wrap_for_sandbox_skips_when_disabled_or_unguarded() {
        let disabled = SandboxConfig {
            enabled: false,
            read_only: true,
            ..Default::default()
        };
        assert!(wrap_for_sandbox("/usr/bin/python3", &[], &disabled).is_none());

        let unguarded = SandboxConfig {
            enabled: true,
            read_only: false,
            guard_sensitive_paths: false,
            allowed_roots: Vec::new(),
            home_dir: PathBuf::from("/Users/alice"),
            app_support_dir: PathBuf::new(),
        };
        assert!(wrap_for_sandbox("/usr/bin/python3", &[], &unguarded).is_none());

        #[cfg(target_os = "macos")]
        {
            assert!(is_available());
            // Protecting tokenmaxx's own directory is a guard on its own.
            let self_protection_only = SandboxConfig {
                app_support_dir: PathBuf::from("/tmp/airlock"),
                ..unguarded.clone()
            };
            assert!(wrap_for_sandbox("/usr/bin/python3", &[], &self_protection_only).is_some());

            let active = SandboxConfig {
                enabled: true,
                read_only: true,
                guard_sensitive_paths: true,
                allowed_roots: Vec::new(),
                home_dir: PathBuf::from("/Users/alice"),
                app_support_dir: PathBuf::from("/tmp/airlock"),
            };
            let args = ["-c".to_string(), "print(1)".to_string()];
            let (prog, wrapped) = wrap_for_sandbox("/usr/bin/python3", &args, &active).unwrap();
            assert_eq!(prog, "/usr/bin/sandbox-exec");
            assert_eq!(wrapped[0], "-p");
            assert!(wrapped[1].starts_with("(version 1)\n(allow default)\n"));
            assert_eq!(wrapped[2], "/usr/bin/python3");
            assert_eq!(&wrapped[3..], &args[..]);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_seatbelt_blocks_ssh_reads_and_outside_writes_while_allowing_root() {
        use std::process::Command;

        assert!(is_available(), "/usr/bin/sandbox-exec should exist on macOS");
        assert!(
            Path::new("/usr/bin/python3").is_file(),
            "/usr/bin/python3 should exist on macOS"
        );

        let base = std::env::temp_dir().join(format!(
            "airlock_seatbelt_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let ssh_dir = base.join(".ssh");
        let allowed_dir = base.join("allowed");
        let outside_dir = base.join("outside");
        let app_support = base.join("app_support");
        std::fs::create_dir_all(&ssh_dir).unwrap();
        std::fs::create_dir_all(&allowed_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();
        std::fs::create_dir_all(&app_support).unwrap();

        let fake_key = ssh_dir.join("id_ed25519");
        std::fs::write(&fake_key, "FAKE_SSH_PRIVATE_KEY_MATERIAL\n").unwrap();

        // 1. Kernel blocks python3 from reading ~/.ssh (isolated fake home + real ~/.ssh if present).
        let ssh_cfg = SandboxConfig {
            enabled: true,
            read_only: false,
            guard_sensitive_paths: true,
            allowed_roots: vec![allowed_dir.clone()],
            home_dir: base.clone(),
            app_support_dir: app_support.clone(),
        };
        let (sb_prog, sb_args) = wrap_for_sandbox(
            "/usr/bin/python3",
            &[
                "-c".to_string(),
                "import sys; print(open(sys.argv[1]).read())".to_string(),
                fake_key.to_string_lossy().into_owned(),
            ],
            &ssh_cfg,
        )
        .unwrap();
        let ssh_out = Command::new(sb_prog).args(sb_args).output().unwrap();
        let ssh_stderr = String::from_utf8_lossy(&ssh_out.stderr);
        assert!(
            !ssh_out.status.success(),
            "expected sandbox-exec to block fake ~/.ssh read"
        );
        assert!(
            ssh_stderr.contains("Operation not permitted"),
            "expected 'Operation not permitted', got stderr: {ssh_stderr}"
        );

        if let Some(real_home) = std::env::var_os("HOME").map(PathBuf::from) {
            let real_ssh = real_home.join(".ssh");
            if real_ssh.is_dir() {
                let real_cfg = SandboxConfig {
                    enabled: true,
                    read_only: false,
                    guard_sensitive_paths: true,
                    allowed_roots: Vec::new(),
                    home_dir: real_home,
                    app_support_dir: app_support.clone(),
                };
                let (p, a) = wrap_for_sandbox(
                    "/usr/bin/python3",
                    &[
                        "-c".to_string(),
                        "import os, sys; os.listdir(sys.argv[1])".to_string(),
                        real_ssh.to_string_lossy().into_owned(),
                    ],
                    &real_cfg,
                )
                .unwrap();
                let real_out = Command::new(p).args(a).output().unwrap();
                let real_err = String::from_utf8_lossy(&real_out.stderr);
                assert!(
                    !real_out.status.success(),
                    "expected sandbox-exec to block real ~/.ssh listing"
                );
                assert!(
                    real_err.contains("Operation not permitted"),
                    "expected 'Operation not permitted' for real ~/.ssh, got: {real_err}"
                );
            }
        }

        // 2. Allowed-roots mode: writing outside allowed_roots fails, reading/writing inside succeeds.
        let blocked_outside = outside_dir.join("escape.txt");
        let (p_out, a_out) = wrap_for_sandbox(
            "/usr/bin/python3",
            &[
                "-c".to_string(),
                "import sys; open(sys.argv[1], 'w').write('nope')".to_string(),
                blocked_outside.to_string_lossy().into_owned(),
            ],
            &ssh_cfg,
        )
        .unwrap();
        let out_res = Command::new(p_out).args(a_out).output().unwrap();
        let out_err = String::from_utf8_lossy(&out_res.stderr);
        assert!(
            !out_res.status.success(),
            "expected sandbox-exec to block write outside allowed_roots"
        );
        assert!(
            out_err.contains("Operation not permitted"),
            "expected 'Operation not permitted' outside root, got: {out_err}"
        );
        assert!(!blocked_outside.exists());

        let ok_inside = allowed_dir.join("hello.txt");
        let (p_in, a_in) = wrap_for_sandbox(
            "/usr/bin/python3",
            &[
                "-c".to_string(),
                "import sys; p = sys.argv[1]; open(p, 'w').write('sandbox_ok'); print(open(p).read(), end='')".to_string(),
                ok_inside.to_string_lossy().into_owned(),
            ],
            &ssh_cfg,
        )
        .unwrap();
        let in_res = Command::new(p_in).args(a_in).output().unwrap();
        assert!(
            in_res.status.success(),
            "expected read/write inside allowed root to succeed, stderr: {}",
            String::from_utf8_lossy(&in_res.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&in_res.stdout), "sandbox_ok");

        // 3. Read-only mode: writing outside temp/app_support (e.g. under $HOME or cwd) is kernel-blocked,
        // while reading inside allowed_dir still succeeds.
        let ro_probe_dir = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| {
                p.is_dir()
                    && !p.starts_with("/tmp")
                    && !p.starts_with("/private/tmp")
                    && !p.starts_with("/var/folders")
                    && !p.starts_with("/private/var/folders")
            })
            .or_else(|| std::env::current_dir().ok())
            .unwrap();
        let ro_probe = ro_probe_dir.join(format!(
            ".airlock_seatbelt_ro_probe_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&ro_probe);

        let ro_cfg = SandboxConfig {
            enabled: true,
            read_only: true,
            guard_sensitive_paths: true,
            allowed_roots: Vec::new(),
            home_dir: base.clone(),
            app_support_dir: app_support,
        };
        let (p_ro, a_ro) = wrap_for_sandbox(
            "/usr/bin/python3",
            &[
                "-c".to_string(),
                "import sys; open(sys.argv[1], 'w').write('blocked')".to_string(),
                ro_probe.to_string_lossy().into_owned(),
            ],
            &ro_cfg,
        )
        .unwrap();
        let ro_res = Command::new(p_ro).args(a_ro).output().unwrap();
        let ro_err = String::from_utf8_lossy(&ro_res.stderr);
        let probe_exists = ro_probe.exists();
        let _ = std::fs::remove_file(&ro_probe);
        assert!(
            !ro_res.status.success(),
            "expected read-only sandbox-exec to block write to {}",
            ro_probe.display()
        );
        assert!(
            ro_err.contains("Operation not permitted"),
            "expected 'Operation not permitted' in read-only mode, got: {ro_err}"
        );
        assert!(!probe_exists);

        let (p_ro_read, a_ro_read) = wrap_for_sandbox(
            "/usr/bin/python3",
            &[
                "-c".to_string(),
                "import sys; print(open(sys.argv[1]).read(), end='')".to_string(),
                ok_inside.to_string_lossy().into_owned(),
            ],
            &ro_cfg,
        )
        .unwrap();
        let ro_read_res = Command::new(p_ro_read).args(a_ro_read).output().unwrap();
        assert!(
            ro_read_res.status.success(),
            "expected read-only mode to allow reading non-sensitive file, stderr: {}",
            String::from_utf8_lossy(&ro_read_res.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&ro_read_res.stdout), "sandbox_ok");

        let _ = std::fs::remove_dir_all(base);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_seatbelt_protects_tokenmaxx_files_but_allows_the_approval_socket() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;
        use std::process::{Command, Output};

        assert!(is_available(), "/usr/bin/sandbox-exec should exist on macOS");
        assert!(
            Path::new("/usr/bin/python3").is_file(),
            "/usr/bin/python3 should exist on macOS"
        );

        // Short names keep the Unix socket path under macOS's 104-byte limit.
        let base = std::env::temp_dir().join(format!("alsp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let home = base.join("home");
        let app_support = home.join("as");
        let bin_dir = app_support.join("bin");
        let allowed = base.join("allowed");
        std::fs::create_dir_all(&bin_dir).unwrap();
        std::fs::create_dir_all(&allowed).unwrap();
        let engine = bin_dir.join("airlock");
        let policy = app_support.join("policy.json");
        let sock_path = app_support.join("approval.sock");
        std::fs::write(&engine, "ORIGINAL ENGINE\n").unwrap();
        std::fs::write(&policy, "{\"mode\":\"active\"}\n").unwrap();

        let modes = [
            // A workspace fence whose allowed root contains the tokenmaxx directory.
            ("fenced", true, false, vec![base.clone()]),
            ("read-only", false, true, Vec::new()),
            // No fence and no sensitive-path guard: the self-protection rules stand alone.
            ("self-protection only", false, false, Vec::new()),
        ];

        for (mode, guard_sensitive_paths, read_only, allowed_roots) in modes {
            let cfg = SandboxConfig {
                enabled: true,
                read_only,
                guard_sensitive_paths,
                allowed_roots,
                home_dir: home.clone(),
                app_support_dir: app_support.clone(),
            };
            let sandboxed = |code: String| -> Output {
                let (prog, args) = wrap_for_sandbox(
                    "/usr/bin/python3",
                    &["-u".to_string(), "-c".to_string(), code],
                    &cfg,
                )
                .unwrap();
                Command::new(prog).args(args).output().unwrap()
            };
            let assert_denied = |output: &Output, what: &str| {
                assert!(
                    !output.status.success(),
                    "{mode}: sandboxed child successfully {what}"
                );
                assert!(
                    String::from_utf8_lossy(&output.stderr).contains("Operation not permitted"),
                    "{mode}: expected 'Operation not permitted' for a child that {what}, got: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
            };
            let socket_literal = sock_path.to_string_lossy().into_owned();

            // 1. A child cannot install a listener where tokenmaxx's approval socket goes.
            let _ = std::fs::remove_file(&sock_path);
            assert_denied(
                &sandboxed(format!(
                    "import socket\nsocket.socket(socket.AF_UNIX).bind({socket_literal:?})"
                )),
                "bound a socket",
            );
            assert!(!sock_path.exists(), "{mode}: rogue socket was created");

            // 2. With the real socket present, a nested engine can still reach the HUD ...
            let listener = UnixListener::bind(&sock_path).unwrap();
            listener.set_nonblocking(true).unwrap();
            let server = std::thread::spawn(move || {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                let mut conn = loop {
                    match listener.accept() {
                        Ok((conn, _)) => break conn,
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            assert!(
                                std::time::Instant::now() < deadline,
                                "no sandboxed connection reached the approval socket"
                            );
                            std::thread::sleep(std::time::Duration::from_millis(20));
                        }
                        Err(e) => panic!("accept failed: {e}"),
                    }
                };
                let mut line = String::new();
                BufReader::new(conn.try_clone().unwrap())
                    .read_line(&mut line)
                    .unwrap();
                assert!(!line.trim().is_empty());
                conn.write_all(b"{\"decision\":\"allow_once\"}\n").unwrap();
            });
            let connected = sandboxed(format!(
                "import socket\ns = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)\ns.settimeout(5)\ns.connect({socket_literal:?})\ns.sendall(b'{{}}\\n')\nprint(s.recv(64).decode())"
            ));
            assert!(
                connected.status.success(),
                "{mode}: expected a sandboxed child to connect to the approval socket, stderr: {}",
                String::from_utf8_lossy(&connected.stderr)
            );
            assert!(
                String::from_utf8_lossy(&connected.stdout).contains("allow_once"),
                "{mode}: expected the HUD reply"
            );
            server.join().unwrap();

            // ... but it cannot remove the socket and take the HUD's place.
            assert_denied(
                &sandboxed(format!("import os\nos.unlink({socket_literal:?})")),
                "unlinked the socket",
            );
            assert!(sock_path.exists(), "{mode}: approval socket was unlinked");
            let _ = std::fs::remove_file(&sock_path);

            // 3. Nor can it rewrite the engine binary or the policy, directly or by
            //    dropping a replacement beside them the way `policy set` does.
            let engine_literal = engine.to_string_lossy().into_owned();
            let policy_literal = policy.to_string_lossy().into_owned();
            let temp_literal = app_support.join("policy.tmp.json").to_string_lossy().into_owned();
            for (what, code) in [
                ("overwrote bin/airlock", format!("open({engine_literal:?}, 'w').write('x')")),
                ("overwrote policy.json", format!("open({policy_literal:?}, 'w').write('x')")),
                ("created a policy temp file", format!("open({temp_literal:?}, 'w').write('x')")),
                (
                    "renamed bin/airlock",
                    format!("import os\nos.rename({engine_literal:?}, {engine_literal:?} + '.bak')"),
                ),
            ] {
                assert_denied(&sandboxed(code), what);
            }
            assert_eq!(std::fs::read_to_string(&engine).unwrap(), "ORIGINAL ENGINE\n");
            assert_eq!(std::fs::read_to_string(&policy).unwrap(), "{\"mode\":\"active\"}\n");
            assert!(!app_support.join("policy.tmp.json").exists());
        }

        let _ = std::fs::remove_dir_all(base);
    }
}
