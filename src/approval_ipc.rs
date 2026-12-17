use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::metrics;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub id: String,
    pub client: String,
    pub cmd: String,
    pub raw_cmd: String,
    pub cwd: String,
    pub project: String,
    pub risk_level: String,
    pub reasons: Vec<String>,
    pub suggested_pattern: String,
    pub timeout_ms: u64,
    pub ts: u64,
    #[serde(default)]
    pub requires_touch_id: bool,
    /// The command that asks changes tokenmaxx's own protection settings. The app answers
    /// such a request itself when it started the engine that asks; any other engine gets
    /// the regular prompt.
    #[serde(default)]
    pub changes_settings: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    AllowOnce,
    AllowRepo,
    Deny,
    LockReadOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalResponse {
    pub decision: ApprovalDecision,
    #[serde(default)]
    pub pattern: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

pub fn approval_socket_path() -> PathBuf {
    if let Ok(p) = std::env::var("AIRLOCK_APPROVAL_SOCK") {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    metrics::app_support_dir().join("approval.sock")
}

pub fn is_hud_connected() -> bool {
    #[cfg(unix)]
    {
        let sock = approval_socket_path();
        sock.exists() && std::os::unix::net::UnixStream::connect(&sock).is_ok()
    }
    #[cfg(not(unix))]
    {
        false
    }
}

pub fn request_approval(req: &ApprovalRequest) -> Result<ApprovalResponse, String> {
    if ipc_disabled_by(std::env::var("AIRLOCK_NO_IPC").ok().as_deref()) {
        return Err("IPC disabled by AIRLOCK_NO_IPC".to_string());
    }
    send_request(&approval_socket_path(), req, false)
}

/// Asks the app to approve `req`, and nothing in the engine's environment skips the
/// question. `AIRLOCK_NO_IPC` only turns prompts off; it never spares the engine an
/// approval it needs before it changes its own settings.
pub fn request_required_approval(req: &ApprovalRequest) -> Result<ApprovalResponse, String> {
    // A release build takes an answer from tokenmaxx itself and from nobody else. Anything that
    // controls this process could otherwise point it at a socket of its own that says yes.
    send_request(&approval_socket_path(), req, crate::license::ENFORCED)
}

/// What the process that answers an approval has to be: the tokenmaxx app, signed by its
/// developer with a certificate issued by Apple. An ad-hoc signature, or one made with a
/// self-issued certificate that merely names the developer's team, is not enough.
#[cfg(target_os = "macos")]
const TOKENMAXX_REQUIREMENT: &str = "anchor apple generic and identifier \"com.airlock.mac\" and certificate leaf[subject.OU] = \"Z4TS3CNN32\"";

/// Checks that the process at the other end of `stream` is signed code that satisfies
/// `requirement`. `None` when the peer cannot be identified.
#[cfg(target_os = "macos")]
pub fn responder_satisfies(stream: &std::os::unix::net::UnixStream, requirement: &str) -> Result<(), String> {
    use std::os::unix::io::AsRawFd;

    let mut pid: libc::pid_t = 0;
    let mut size = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
    // SOL_LOCAL (0) and LOCAL_PEERPID (2) have no names in libc's macOS bindings.
    let found = unsafe {
        libc::getsockopt(stream.as_raw_fd(), 0, 0x0002, (&mut pid as *mut libc::pid_t).cast(), &mut size)
    } == 0;
    if !found || pid <= 0 {
        return Err("the process that answered the approval socket could not be identified".to_string());
    }
    code_satisfies(pid, requirement)
}

/// Checks that the running process `pid` is signed code that satisfies `requirement`.
///
/// The check is made on the program file the process was started from, not on the running
/// process itself: asking the system about a running process by its id failed on some macOS
/// versions, and a refusal there would have locked every setting.
#[cfg(target_os = "macos")]
pub fn code_satisfies(pid: libc::pid_t, requirement: &str) -> Result<(), String> {
    use core_foundation::url::CFURL;
    use security_framework::os::macos::code_signing::{Flags, SecRequirement, SecStaticCode};
    use std::str::FromStr;

    let program = executable_path(pid)?;
    let requirement = SecRequirement::from_str(requirement)
        .map_err(|e| format!("tokenmaxx's own requirement is not valid: {e}"))?;
    let code = SecStaticCode::from_path(&CFURL::from_path(program, false).ok_or("invalid path")?, Flags::NONE)
        .map_err(|err| format!("the process that answered the approval socket runs code that could not be checked ({err})"))?;
    code.check_validity(Flags::NONE, &requirement)
        .map_err(|err| format!("the process that answered the approval socket is not tokenmaxx ({err})"))
}

/// The program file that the process `pid` was started from.
#[cfg(target_os = "macos")]
fn executable_path(pid: libc::pid_t) -> Result<std::path::PathBuf, String> {
    use std::os::unix::ffi::OsStringExt;

    let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let len = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    if len <= 0 {
        return Err("the program of the process that answered the approval socket could not be found".to_string());
    }
    buffer.truncate(len as usize);
    Ok(std::path::PathBuf::from(std::ffi::OsString::from_vec(buffer)))
}

fn ipc_disabled_by(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"))
}

fn send_request(
    sock_path: &Path,
    req: &ApprovalRequest,
    trusted_responder_only: bool,
) -> Result<ApprovalResponse, String> {
    #[cfg(unix)]
    {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixStream;

        let mut stream = UnixStream::connect(sock_path)
            .map_err(|e| format!("tokenmaxx HUD socket unavailable ({}): {e}", sock_path.display()))?;
        #[cfg(target_os = "macos")]
        if trusted_responder_only {
            responder_satisfies(&stream, TOKENMAXX_REQUIREMENT)?;
        }
        #[cfg(not(target_os = "macos"))]
        let _ = trusted_responder_only;
        let timeout = Duration::from_millis(req.timeout_ms.clamp(1_000, 120_000));
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

        let payload = serde_json::to_string(req)
            .map_err(|e| format!("failed to serialize approval request: {e}"))?;
        stream
            .write_all(format!("{payload}\n").as_bytes())
            .map_err(|e| format!("failed to send approval request: {e}"))?;
        let _ = stream.flush();

        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("approval request timed out or failed: {e}"))?;
        if n == 0 {
            return Err("tokenmaxx HUD closed connection without a decision".to_string());
        }
        serde_json::from_str::<ApprovalResponse>(line.trim())
            .map_err(|e| format!("invalid approval response JSON: {e}"))
    }

    #[cfg(not(unix))]
    {
        let _ = (sock_path, req);
        Err("Unix approval socket is unsupported on this OS".to_string())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    mod responder {
        use super::*;

        /// A copy of a system tool, ad-hoc signed under a made-up identity, started by this test.
        fn signed_process(identifier: &str) -> (std::process::Child, std::path::PathBuf) {
            let dir = std::env::temp_dir().join(format!(
                "airlock-responder-{}-{}",
                std::process::id(),
                identifier.rsplit('.').next().unwrap_or(identifier)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let program = dir.join("helper");
            std::fs::copy("/bin/sleep", &program).unwrap();
            let output = std::process::Command::new("/usr/bin/codesign")
                .args(["--force", "--sign", "-", "--identifier", identifier])
                .arg(&program)
                .output()
                .expect("codesign is part of macOS");
            assert!(
                output.status.success(),
                "codesign failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let child = std::process::Command::new(&program).arg("60").spawn().unwrap();
            (child, dir)
        }

        #[test]
        fn an_answer_counts_only_from_code_that_meets_the_requirement() {
            const MADE_UP: &str = "identifier \"com.airlock.mac.test\"";
            let (mut child, dir) = signed_process("com.airlock.mac.test");
            let result = code_satisfies(child.id() as libc::pid_t, MADE_UP);
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_dir_all(&dir);
            result.expect("a process signed for the requirement satisfies it");
        }

        #[test]
        fn an_ad_hoc_signature_cannot_stand_in_for_the_app() {
            // Signed with the app's own identifier, but ad hoc: anyone can do that.
            let (mut child, dir) = signed_process("com.airlock.mac");
            let result = code_satisfies(child.id() as libc::pid_t, TOKENMAXX_REQUIREMENT);
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_dir_all(&dir);
            assert!(result.is_err());
        }

        /// Run by hand with `--ignored`: shows whether a process this test did not start can
        /// be checked on this version of macOS, which is the app's situation.
        #[test]
        #[ignore]
        fn a_process_that_is_not_a_child_can_be_checked() {
            let finder = std::process::Command::new("pgrep").args(["-x", "Finder"]).output().unwrap();
            let pid: libc::pid_t = String::from_utf8_lossy(&finder.stdout).trim().parse().unwrap();
            let result = code_satisfies(pid, "anchor apple and identifier \"com.apple.finder\"");
            eprintln!("Finder {pid}: {result:?}");
            result.expect("Finder is Apple-signed code");
        }

        #[test]
        fn this_test_binary_is_not_the_app() {
            assert!(code_satisfies(std::process::id() as libc::pid_t, TOKENMAXX_REQUIREMENT).is_err());
        }
    }
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::thread;

    #[test]
    fn unix_socket_approval_roundtrip_works() {
        let sock_path = std::env::temp_dir().join(format!(
            "airlock_ipc_test_{}.sock",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&sock_path);
        let listener = UnixListener::bind(&sock_path).unwrap();

        let server = thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(conn.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let req: ApprovalRequest = serde_json::from_str(line.trim()).unwrap();
            assert_eq!(req.client, "claude-code");
            assert_eq!(req.risk_level, "critical");
            assert!(req.requires_touch_id);
            let resp = ApprovalResponse {
                decision: ApprovalDecision::AllowOnce,
                pattern: None,
                reason: Some("test approved".into()),
            };
            let out = serde_json::to_string(&resp).unwrap();
            conn.write_all(format!("{out}\n").as_bytes()).unwrap();
        });

        let mut stream = std::os::unix::net::UnixStream::connect(&sock_path).unwrap();
        let req = ApprovalRequest {
            id: "req_1".into(),
            client: "claude-code".into(),
            cmd: "rm -rf ./dist".into(),
            raw_cmd: "rm -rf ./dist".into(),
            cwd: "/tmp/demo".into(),
            project: "demo".into(),
            risk_level: "critical".into(),
            reasons: vec!["Recursive file deletion".into()],
            suggested_pattern: "rm -rf".into(),
            timeout_ms: 5_000,
            ts: 1,
            requires_touch_id: true,
            changes_settings: false,
        };
        let payload = serde_json::to_string(&req).unwrap();
        stream.write_all(format!("{payload}\n").as_bytes()).unwrap();
        let mut reader = BufReader::new(stream);
        let mut resp_line = String::new();
        reader.read_line(&mut resp_line).unwrap();
        let resp: ApprovalResponse = serde_json::from_str(resp_line.trim()).unwrap();
        assert_eq!(resp.decision, ApprovalDecision::AllowOnce);

        server.join().unwrap();
        let _ = std::fs::remove_file(&sock_path);
    }

    #[test]
    fn legacy_approval_request_json_defaults_touch_id_to_false() {
        let legacy = r#"{"id":"r1","client":"cursor","cmd":"rm -rf x","raw_cmd":"rm -rf x","cwd":"/tmp","project":"demo","risk_level":"critical","reasons":[],"suggested_pattern":"rm -rf","timeout_ms":5000,"ts":1}"#;
        let parsed: ApprovalRequest = serde_json::from_str(legacy).unwrap();
        assert!(!parsed.requires_touch_id);
        assert!(!parsed.changes_settings);
    }

    #[test]
    fn only_an_explicit_setting_turns_ipc_off() {
        assert!(!ipc_disabled_by(None));
        assert!(!ipc_disabled_by(Some("")));
        assert!(!ipc_disabled_by(Some("0")));
        assert!(ipc_disabled_by(Some("1")));
        assert!(ipc_disabled_by(Some(" true ")));
    }

    /// A settings change request carries its mark on the wire, and the app's answer
    /// comes back as sent.
    #[cfg(unix)]
    #[test]
    fn a_settings_change_request_reaches_the_app_and_its_answer_comes_back() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;
        use std::thread;

        let sock_path = std::env::temp_dir().join(format!(
            "airlock_ipc_required_{}.sock",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&sock_path);
        let listener = UnixListener::bind(&sock_path).unwrap();
        let server = thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(conn.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            let req: ApprovalRequest = serde_json::from_str(line.trim()).unwrap();
            assert!(req.changes_settings);
            conn.write_all(b"{\"decision\":\"deny\",\"reason\":\"not now\"}\n")
                .unwrap();
        });

        let req = ApprovalRequest {
            id: "req_2".into(),
            client: "cli".into(),
            cmd: "airlock policy set --mode paused".into(),
            raw_cmd: "airlock policy set --mode paused".into(),
            cwd: "/tmp".into(),
            project: "demo".into(),
            risk_level: "critical".into(),
            reasons: vec!["Changes tokenmaxx's own protection settings".into()],
            suggested_pattern: String::new(),
            timeout_ms: 5_000,
            ts: 1,
            requires_touch_id: true,
            changes_settings: true,
        };
        // The socket is addressed directly, so the process environment stays untouched
        // while other tests run.
        let resp = send_request(&sock_path, &req, false).unwrap();
        server.join().unwrap();
        let _ = std::fs::remove_file(&sock_path);
        assert_eq!(resp.decision, ApprovalDecision::Deny);
        assert_eq!(resp.reason.as_deref(), Some("not now"));
    }

    #[cfg(unix)]
    #[test]
    fn an_unreachable_app_is_an_error_not_an_approval() {
        let req = ApprovalRequest {
            id: "req_3".into(),
            client: "cli".into(),
            cmd: "airlock policy set".into(),
            raw_cmd: "airlock policy set".into(),
            cwd: "/tmp".into(),
            project: "demo".into(),
            risk_level: "critical".into(),
            reasons: Vec::new(),
            suggested_pattern: String::new(),
            timeout_ms: 5_000,
            ts: 1,
            requires_touch_id: true,
            changes_settings: true,
        };
        let missing = std::env::temp_dir().join("airlock_ipc_missing_socket_9f3c4b16.sock");
        let _ = std::fs::remove_file(&missing);
        let err = send_request(&missing, &req, false).unwrap_err();
        assert!(err.contains("HUD socket unavailable"), "{err}");
    }
}
