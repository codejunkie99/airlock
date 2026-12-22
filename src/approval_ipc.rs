use std::path::{Path, PathBuf};
#[cfg(unix)]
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

/// Checks that the process at the other end of `stream` is running signed code that
/// satisfies `requirement`. The check is made on the live process, identified by its audit
/// token, so nothing swapped on disk afterwards can stand in for it.
#[cfg(target_os = "macos")]
pub fn responder_satisfies(stream: &std::os::unix::net::UnixStream, requirement: &str) -> Result<(), String> {
    use core_foundation::base::TCFType;
    use core_foundation::data::CFData;
    use security_framework::os::macos::code_signing::{Flags, GuestAttributes, SecCode, SecRequirement};
    use std::os::unix::io::AsRawFd;
    use std::str::FromStr;

    let fd = stream.as_raw_fd();
    // SOL_LOCAL and LOCAL_PEERTOKEN (6) have no names in libc's macOS bindings. The audit
    // token stays with the process even after it ends, so it cannot be mistaken for another.
    let mut token = [0u8; 128];
    let mut size = token.len() as libc::socklen_t;
    let has_token = unsafe {
        libc::getsockopt(fd, 0, 0x0006, token.as_mut_ptr().cast(), &mut size)
    } == 0 && size > 0;
    let mut attributes = GuestAttributes::new();
    if has_token {
        attributes.set_audit_token(CFData::from_buffer(&token[..size as usize]).as_concrete_TypeRef());
    } else {
        // Older systems hand out the process id instead.
        let mut pid: libc::pid_t = 0;
        let mut pid_size = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
        let found = unsafe {
            libc::getsockopt(fd, 0, 0x0002, (&mut pid as *mut libc::pid_t).cast(), &mut pid_size)
        } == 0;
        if !found || pid <= 0 {
            return Err("the process that answered the approval socket could not be identified".to_string());
        }
        attributes.set_pid(pid);
    }
    let requirement = SecRequirement::from_str(requirement)
        .map_err(|e| format!("tokenmaxx's own requirement is not valid: {e}"))?;
    let code = SecCode::copy_guest_with_attribues(None, &attributes, Flags::NONE).map_err(|err| {
        format!("the process that answered the approval socket is not signed code that could be checked ({err})")
    })?;
    code.check_validity(Flags::NONE, &requirement)
        .map_err(|err| format!("the process that answered the approval socket is not tokenmaxx ({err})"))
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
        let _ = (sock_path, req, trusted_responder_only);
        Err("Unix approval socket is unsupported on this OS".to_string())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::thread;

    #[cfg(target_os = "macos")]
    mod responder {
        use super::*;
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::{UnixListener, UnixStream};
        use std::path::PathBuf;

        const MADE_UP: &str = "identifier \"com.airlock.mac.test\"";
        const HELPER_SOCKET: &str = "AIRLOCK_TEST_RESPONDER_SOCKET";
        const HELPER_TEST: &str = "approval_ipc::tests::responder::responder_helper_serves_approvals";

        /// Run only as a helper started by the tests below: answers every approval with "allow".
        #[test]
        #[ignore]
        fn responder_helper_serves_approvals() {
            let Ok(path) = std::env::var(HELPER_SOCKET) else { return };
            let listener = UnixListener::bind(&path).unwrap();
            // More than one connection: a test first waits for the socket, then talks to it.
            for _ in 0..20 {
                let Ok((mut stream, _)) = listener.accept() else { return };
                // A connection that carries no request is the test waiting for the socket.
                let mut line = String::new();
                let read = BufReader::new(stream.try_clone().unwrap()).read_line(&mut line);
                if !read.is_ok_and(|n| n > 0) {
                    continue;
                }
                let _ = stream.write_all(b"{\"decision\":\"allow_once\"}\n");
            }
        }

        /// A copy of this test program, ad-hoc signed under a made-up identity and started as a
        /// socket server. It is a program built here, not a system tool, so it runs on every Mac.
        struct SignedResponder {
            child: std::process::Child,
            socket: PathBuf,
            dir: PathBuf,
        }

        impl SignedResponder {
            fn start() -> Self {
                // Each test gets its own folder: the tests run side by side.
                static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
                let nth = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let dir = std::env::temp_dir().join(format!("airlock-responder-{}-{nth}", std::process::id()));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                let program = dir.join("responder");
                std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
                let output = std::process::Command::new("/usr/bin/codesign")
                    .args(["--force", "--sign", "-", "--identifier", "com.airlock.mac.test"])
                    .arg(&program)
                    .output()
                    .expect("codesign is part of macOS");
                assert!(
                    output.status.success(),
                    "codesign failed: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                let socket = dir.join("approval.sock");
                let child = std::process::Command::new(&program)
                    .args(["--exact", HELPER_TEST, "--ignored", "--nocapture", "--test-threads", "1"])
                    .env(HELPER_SOCKET, &socket)
                    .spawn()
                    .unwrap();
                let responder = Self { child, socket, dir };
                responder.wait_for_socket();
                responder
            }

            fn wait_for_socket(&self) {
                for _ in 0..200 {
                    if UnixStream::connect(&self.socket).is_ok() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                panic!("the stand-in app did not start listening");
            }

            fn answer_to(&self, requirement: &str) -> (Result<ApprovalResponse, String>, Result<(), String>) {
                let mut stream = UnixStream::connect(&self.socket).unwrap();
                let identity = responder_satisfies(&stream, requirement);
                let answer = (|| {
                    stream.write_all(b"{\"id\":\"r1\"}\n").map_err(|e| e.to_string())?;
                    let mut line = String::new();
                    BufReader::new(stream).read_line(&mut line).map_err(|e| e.to_string())?;
                    serde_json::from_str::<ApprovalResponse>(&line).map_err(|e| e.to_string())
                })();
                (answer, identity)
            }
        }

        impl Drop for SignedResponder {
            fn drop(&mut self) {
                let _ = self.child.kill();
                let _ = self.child.wait();
                let _ = std::fs::remove_dir_all(&self.dir);
            }
        }

        #[test]
        fn an_answer_counts_only_from_code_that_meets_the_requirement() {
            let responder = SignedResponder::start();
            let (answer, identity) = responder.answer_to(MADE_UP);
            assert_eq!(identity, Ok(()));
            assert_eq!(answer.unwrap().decision, ApprovalDecision::AllowOnce);
        }

        #[test]
        fn an_ad_hoc_signature_cannot_stand_in_for_the_app() {
            // The stand-in answers "allow", but it is not the signed app, so its answer is refused.
            let responder = SignedResponder::start();
            let (_, identity) = responder.answer_to(TOKENMAXX_REQUIREMENT);
            let refusal = identity.expect_err("an ad-hoc signature must not satisfy the app's requirement");
            assert!(refusal.contains("not tokenmaxx"), "{refusal}");
        }

        #[test]
        fn this_test_binary_is_not_the_app() {
            let path = std::env::temp_dir().join(format!("airlock-self-{}.sock", std::process::id()));
            let _ = std::fs::remove_file(&path);
            let listener = UnixListener::bind(&path).unwrap();
            let server = std::thread::spawn(move || listener.accept().unwrap());
            let stream = UnixStream::connect(&path).unwrap();
            let _peer = server.join().unwrap();
            assert!(responder_satisfies(&stream, TOKENMAXX_REQUIREMENT).is_err());
            let _ = std::fs::remove_file(&path);
        }
    }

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
