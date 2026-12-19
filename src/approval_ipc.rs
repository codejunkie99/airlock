use std::path::PathBuf;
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
    if std::env::var("AIRLOCK_NO_IPC")
        .ok()
        .map(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"))
        .unwrap_or(false)
    {
        return Err("IPC disabled by AIRLOCK_NO_IPC".to_string());
    }

    #[cfg(unix)]
    {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixStream;

        let sock_path = approval_socket_path();
        let mut stream = UnixStream::connect(&sock_path)
            .map_err(|e| format!("tokenmaxx HUD socket unavailable ({}): {e}", sock_path.display()))?;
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
        let _ = req;
        Err("Unix approval socket is unsupported on this OS".to_string())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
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
    }
}
