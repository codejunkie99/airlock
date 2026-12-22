use std::collections::{BTreeSet, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::metrics;
use crate::output;
use crate::policy;
use crate::redact;

pub const MAX_MCP_TEXT_BYTES: usize = 16_384;
const MAX_ARGS_PREVIEW_CHARS: usize = 160;
const MAX_PENDING_ENTRIES: usize = 4_096;
const PENDING_STALE_SECS: u64 = 600;

static MCP_EVENT_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpTrafficEvent {
    pub id: String,
    pub ts: u64,
    pub server: String,
    pub tool: String,
    pub client: String,
    pub action: String,
    pub latency_ms: u64,
    pub raw_bytes: u64,
    pub sent_bytes: u64,
    pub secrets_scrubbed: usize,
    pub args_preview: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone)]
struct PendingToolCall {
    tool: String,
    client: String,
    args_preview: String,
    started: Instant,
}

#[derive(Debug)]
enum ClientDecision {
    ForwardUpstream(String),
    RespondBlocked {
        response_line: String,
        event: McpTrafficEvent,
    },
    DropBlocked {
        event: McpTrafficEvent,
    },
}

struct UpstreamInterceptOutcome {
    output_line: String,
    event: Option<McpTrafficEvent>,
    redaction_categories: Vec<String>,
}

pub fn mcp_events_path() -> PathBuf {
    if let Ok(p) = std::env::var("AIRLOCK_MCP_EVENTS_PATH") {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    metrics::app_support_dir().join("mcp_events.jsonl")
}

pub fn make_mcp_event_id() -> String {
    let ts = metrics::now_unix_ms();
    let seq = MCP_EVENT_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("mcp_{ts}_{seq}")
}

pub fn append_mcp_event(ev: &McpTrafficEvent) {
    let path = mcp_events_path();
    append_mcp_event_to(&path, ev);
}

pub fn append_mcp_event_to(path: &Path, ev: &McpTrafficEvent) {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    let Ok(line) = serde_json::to_string(ev) else {
        return;
    };
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

pub fn load_recent_mcp_events(limit: usize) -> Vec<McpTrafficEvent> {
    load_recent_mcp_events_from(&mcp_events_path(), limit)
}

pub fn load_recent_mcp_events_from(path: &Path, limit: usize) -> Vec<McpTrafficEvent> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut events: Vec<McpTrafficEvent> = raw
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                None
            } else {
                serde_json::from_str::<McpTrafficEvent>(trimmed).ok()
            }
        })
        .collect();
    // Reverse first so same-millisecond ties keep newest-first ordering after stable sort.
    events.reverse();
    events.sort_by_key(|ev| std::cmp::Reverse(ev.ts));
    if events.len() > limit {
        events.truncate(limit);
    }
    events
}

fn json_rpc_id_key(id: &Value) -> Option<String> {
    match id {
        Value::Number(n) => Some(format!("n:{n}")),
        Value::String(s) => Some(format!("s:{s}")),
        _ => None,
    }
}

fn scrubbed_args_preview(args: &Value) -> String {
    let is_empty = match args {
        Value::Null => true,
        Value::Object(m) => m.is_empty(),
        _ => false,
    };
    if is_empty {
        return "{}".to_string();
    }
    let compact = serde_json::to_string(args).unwrap_or_else(|_| "{}".to_string());
    let scrubbed = redact::redact_secrets(&compact).text;
    let single_line = scrubbed.replace(['\r', '\n'], " ");
    if single_line.chars().count() > MAX_ARGS_PREVIEW_CHARS {
        let trunc: String = single_line
            .chars()
            .take(MAX_ARGS_PREVIEW_CHARS - 3)
            .collect();
        format!("{trunc}...")
    } else {
        single_line
    }
}

fn build_blocked_jsonrpc_response(id: &Value, block_msg: &str) -> String {
    let payload = json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "content": [
                {
                    "type": "text",
                    "text": block_msg
                }
            ],
            "isError": true
        }
    });
    let mut line = serde_json::to_string(&payload).unwrap_or_else(|_| {
        "{\"jsonrpc\":\"2.0\",\"id\":null,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"blocked by tokenmaxx\"}],\"isError\":true}}".to_string()
    });
    line.push('\n');
    line
}

fn prune_stale_pending(pending: &mut HashMap<String, PendingToolCall>) {
    if pending.len() <= MAX_PENDING_ENTRIES {
        return;
    }
    let cutoff = Duration::from_secs(PENDING_STALE_SECS);
    pending.retain(|_, v| v.started.elapsed() < cutoff);
}

fn intercept_client_line<F>(
    raw_line: &str,
    server_name: &str,
    client_name: &Mutex<String>,
    pending: &Mutex<HashMap<String, PendingToolCall>>,
    evaluate_policy: F,
) -> ClientDecision
where
    F: FnOnce(&str, &str, &str, &Value) -> Result<policy::PolicyEnforcement, String>,
{
    let trimmed = raw_line.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return ClientDecision::ForwardUpstream(raw_line.to_string());
    }
    let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
        return ClientDecision::ForwardUpstream(raw_line.to_string());
    };
    let Some(method) = val.get("method").and_then(Value::as_str) else {
        return ClientDecision::ForwardUpstream(raw_line.to_string());
    };

    if method == "initialize" {
        if let Some(raw_client) = val
            .get("params")
            .and_then(|p| p.get("clientInfo"))
            .and_then(|ci| ci.get("name"))
            .and_then(Value::as_str)
        {
            let resolved = metrics::resolve_mcp_client(raw_client);
            if let Ok(mut guard) = client_name.lock() {
                *guard = resolved;
            }
        }
        return ClientDecision::ForwardUpstream(raw_line.to_string());
    }

    if method != "tools/call" {
        return ClientDecision::ForwardUpstream(raw_line.to_string());
    }

    let params = val.get("params");
    let tool_name = params
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let default_args = Value::Object(Map::new());
    let args = params
        .and_then(|p| p.get("arguments"))
        .unwrap_or(&default_args);
    let args_preview = scrubbed_args_preview(args);
    let client = client_name
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| metrics::resolve_mcp_client(""));

    match evaluate_policy(&client, server_name, tool_name, args) {
        Ok(_) => {
            if let Some(id_val) = val.get("id") {
                if let Some(id_key) = json_rpc_id_key(id_val) {
                    if let Ok(mut map) = pending.lock() {
                        prune_stale_pending(&mut map);
                        map.insert(
                            id_key,
                            PendingToolCall {
                                tool: tool_name.to_string(),
                                client,
                                args_preview,
                                started: Instant::now(),
                            },
                        );
                    }
                }
            }
            ClientDecision::ForwardUpstream(raw_line.to_string())
        }
        Err(block_msg) => {
            let event = McpTrafficEvent {
                id: make_mcp_event_id(),
                ts: metrics::now_unix_ms(),
                server: server_name.to_string(),
                tool: tool_name.to_string(),
                client,
                action: "blocked".to_string(),
                latency_ms: 0,
                raw_bytes: 0,
                sent_bytes: block_msg.len() as u64,
                secrets_scrubbed: 0,
                args_preview,
                reason: Some(block_msg.clone()),
            };
            if let Some(id_val) = val.get("id").filter(|id| !id.is_null()) {
                let response_line = build_blocked_jsonrpc_response(id_val, &block_msg);
                ClientDecision::RespondBlocked {
                    response_line,
                    event,
                }
            } else {
                ClientDecision::DropBlocked { event }
            }
        }
    }
}

fn intercept_upstream_line(
    raw_line: &str,
    server_name: &str,
    pending: &Mutex<HashMap<String, PendingToolCall>>,
    redact_enabled: bool,
    max_text_bytes: usize,
) -> UpstreamInterceptOutcome {
    let passthrough = || UpstreamInterceptOutcome {
        output_line: raw_line.to_string(),
        event: None,
        redaction_categories: Vec::new(),
    };

    let trimmed = raw_line.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return passthrough();
    }
    let Ok(mut msg) = serde_json::from_str::<Value>(trimmed) else {
        return passthrough();
    };
    // Server-initiated requests or notifications have a "method" field; forward transparently.
    if msg.get("method").is_some() {
        return passthrough();
    }
    let Some(id_key) = msg.get("id").and_then(json_rpc_id_key) else {
        return passthrough();
    };
    let call = match pending.lock() {
        Ok(mut map) => map.remove(&id_key),
        Err(_) => None,
    };
    let Some(call) = call else {
        return passthrough();
    };

    let latency_ms = call.started.elapsed().as_millis() as u64;
    let mut raw_bytes = 0u64;
    let mut sent_bytes = 0u64;
    let mut saw_text_block = false;
    let mut secrets_scrubbed = 0usize;
    let mut did_compress = false;
    let mut categories = BTreeSet::new();
    let mut modified = false;

    if let Some(content_arr) = msg
        .get_mut("result")
        .and_then(|r| r.get_mut("content"))
        .and_then(Value::as_array_mut)
    {
        for item in content_arr {
            let is_text_item = item
                .get("type")
                .and_then(Value::as_str)
                .is_none_or(|t| t == "text");
            if !is_text_item {
                continue;
            }
            let Some(orig_text) = item.get("text").and_then(Value::as_str) else {
                continue;
            };
            saw_text_block = true;
            raw_bytes += orig_text.len() as u64;
            let mut text = orig_text.to_string();
            let mut item_changed = false;

            // 1. Scrub secrets BEFORE spilling/compressing so raw secrets never touch temp files.
            //    Escape sequences go first so a secret split by them cannot be reassembled later.
            //    The text without them is kept whether or not a secret matched: one hidden
            //    inside an escape sequence is gone once the sequences are removed.
            if redact_enabled {
                let rep = redact::redact_visible_text(&text, &[]);
                item_changed |= text != rep.text;
                text = rep.text;
                if rep.count > 0 {
                    secrets_scrubbed += rep.count as usize;
                    categories.extend(rep.categories);
                }
            }

            // 2. Compress oversized payloads with head+tail truncation and spill-to-temp notice.
            if max_text_bytes > 0 && text.len() > max_text_bytes {
                text = output::cap_mcp_output(text, max_text_bytes);
                did_compress = true;
                item_changed = true;
            }

            sent_bytes += text.len() as u64;
            if item_changed {
                if let Some(obj) = item.as_object_mut() {
                    obj.insert("text".to_string(), Value::String(text));
                    modified = true;
                }
            }
        }
    }

    // Also scrub secrets from JSON-RPC error messages (e.g., DB connection URLs in upstream errors).
    if redact_enabled {
        if let Some(err_obj) = msg.get_mut("error").and_then(Value::as_object_mut) {
            if let Some(err_msg) = err_obj.get("message").and_then(Value::as_str) {
                // As with the text blocks, the message without escape sequences is kept
                // whether or not a secret matched.
                let rep = redact::redact_visible_text(err_msg, &[]);
                if rep.text != err_msg {
                    err_obj.insert("message".to_string(), Value::String(rep.text));
                    modified = true;
                }
                if rep.count > 0 {
                    secrets_scrubbed += rep.count as usize;
                    categories.extend(rep.categories);
                }
            }
        }
    }

    let output_line = if modified {
        match serde_json::to_string(&msg) {
            Ok(mut serialized) => {
                serialized.push('\n');
                serialized
            }
            Err(_) => raw_line.to_string(),
        }
    } else {
        raw_line.to_string()
    };

    if !saw_text_block {
        raw_bytes = trimmed.len() as u64;
        sent_bytes = output_line.trim_end_matches(['\r', '\n']).len() as u64;
    }

    let action = if secrets_scrubbed > 0 {
        "redacted".to_string()
    } else {
        "allowed".to_string()
    };
    let reason = if secrets_scrubbed > 0 && did_compress {
        Some(format!(
            "Scrubbed {secrets_scrubbed} secret(s) and compressed {raw_bytes}B -> {sent_bytes}B"
        ))
    } else if secrets_scrubbed > 0 {
        Some(format!("Scrubbed {secrets_scrubbed} secret(s)"))
    } else if did_compress {
        Some(format!(
            "Compressed oversized payload {raw_bytes}B -> {sent_bytes}B"
        ))
    } else {
        None
    };

    let event = McpTrafficEvent {
        id: make_mcp_event_id(),
        ts: metrics::now_unix_ms(),
        server: server_name.to_string(),
        tool: call.tool,
        client: call.client,
        action,
        latency_ms,
        raw_bytes,
        sent_bytes,
        secrets_scrubbed,
        args_preview: call.args_preview,
        reason,
    };

    UpstreamInterceptOutcome {
        output_line,
        event: Some(event),
        redaction_categories: categories.into_iter().collect(),
    }
}

fn read_line_lossy<R: BufRead>(reader: &mut R, buf: &mut Vec<u8>) -> io::Result<Option<String>> {
    buf.clear();
    let n = reader.read_until(b'\n', buf)?;
    if n == 0 {
        return Ok(None);
    }
    let line = match String::from_utf8(std::mem::take(buf)) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    };
    Ok(Some(line))
}

/// Runs a transparent stdio JSON-RPC proxy in front of an upstream MCP server,
/// enforcing tokenmaxx MCP tool policies, scrubbing secrets from tool outputs,
/// compressing oversized payloads, and logging every tool call to `mcp_events.jsonl`.
pub fn run_mcp_proxy(
    server_name: &str,
    upstream_cmd: &str,
    upstream_args: &[String],
) -> Result<(), String> {
    let mut child = Command::new(upstream_cmd)
        .args(upstream_args)
        // The upstream server acts on agent tool calls, so a nested engine started from
        // it is a supervised child and refuses administrative subcommands.
        .env(policy::CHILD_ENV_VAR, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("failed to spawn upstream MCP server '{upstream_cmd}': {e}"))?;

    let mut child_stdin = child
        .stdin
        .take()
        .ok_or_else(|| "failed to acquire stdin pipe for upstream MCP server".to_string())?;
    let child_stdout = child
        .stdout
        .take()
        .ok_or_else(|| "failed to acquire stdout pipe for upstream MCP server".to_string())?;

    let cwd = std::env::current_dir().ok();
    let pending: Arc<Mutex<HashMap<String, PendingToolCall>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let client_name: Arc<Mutex<String>> =
        Arc::new(Mutex::new(metrics::resolve_mcp_client("")));
    let client_stdout: Arc<Mutex<io::Stdout>> = Arc::new(Mutex::new(io::stdout()));

    // Upstream -> Client thread
    let up_server = server_name.to_string();
    let up_pending = Arc::clone(&pending);
    let up_stdout = Arc::clone(&client_stdout);
    let up_cwd = cwd.clone();
    let upstream_thread = thread::spawn(move || {
        let mut reader = BufReader::new(child_stdout);
        let mut buf = Vec::new();
        while let Ok(Some(line)) = read_line_lossy(&mut reader, &mut buf) {
            let redact_enabled =
                policy::load_policy().secret_redaction && !redact::redaction_env_disabled();
            let outcome = intercept_upstream_line(
                &line,
                &up_server,
                &up_pending,
                redact_enabled,
                MAX_MCP_TEXT_BYTES,
            );
            if let Some(ref ev) = outcome.event {
                append_mcp_event(ev);
                if ev.secrets_scrubbed > 0 {
                    policy::record_redaction_audit(
                        &ev.client,
                        up_cwd.as_deref(),
                        &format!("mcp://{}/{}", ev.server, ev.tool),
                        ev.secrets_scrubbed as u32,
                        &outcome.redaction_categories,
                    );
                }
            }
            if let Ok(mut out) = up_stdout.lock() {
                if out.write_all(outcome.output_line.as_bytes()).is_err()
                    || out.flush().is_err()
                {
                    break;
                }
            }
        }
    });

    // Client -> Upstream loop on current thread
    {
        let stdin = io::stdin();
        let mut reader = BufReader::new(stdin.lock());
        let mut buf = Vec::new();
        while let Ok(Some(line)) = read_line_lossy(&mut reader, &mut buf) {
            let decision = intercept_client_line(
                &line,
                server_name,
                &client_name,
                &pending,
                |client, srv, tool, args| {
                    policy::enforce_mcp_tool_policy(client, srv, tool, args, cwd.as_deref())
                },
            );
            match decision {
                ClientDecision::ForwardUpstream(fwd) => {
                    if child_stdin.write_all(fwd.as_bytes()).is_err()
                        || child_stdin.flush().is_err()
                    {
                        break;
                    }
                }
                ClientDecision::RespondBlocked {
                    response_line,
                    event,
                } => {
                    append_mcp_event(&event);
                    if let Ok(mut out) = client_stdout.lock() {
                        if out.write_all(response_line.as_bytes()).is_err()
                            || out.flush().is_err()
                        {
                            break;
                        }
                    }
                }
                ClientDecision::DropBlocked { event } => {
                    append_mcp_event(&event);
                }
            }
        }
    }

    // Close upstream stdin so upstream exits cleanly, then drain upstream stdout.
    drop(child_stdin);
    let _ = upstream_thread.join();
    let _ = child.wait();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_denied_tool_call_with_jsonrpc_is_error_true() {
        let client_name = Mutex::new("claude-code".to_string());
        let pending = Mutex::new(HashMap::new());
        let req = r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"query","arguments":{"sql":"DROP TABLE users;"}}}"#;

        let decision = intercept_client_line(
            &format!("{req}\n"),
            "postgres",
            &client_name,
            &pending,
            |_client, _srv, _tool, _args| {
                Err("[blocked by tokenmaxx MCP firewall: DROP TABLE denied]".to_string())
            },
        );

        match decision {
            ClientDecision::RespondBlocked {
                response_line,
                event,
            } => {
                let parsed: Value = serde_json::from_str(response_line.trim()).unwrap();
                assert_eq!(parsed["jsonrpc"], "2.0");
                assert_eq!(parsed["id"], 7);
                assert_eq!(parsed["result"]["isError"], true);
                assert_eq!(parsed["result"]["content"][0]["type"], "text");
                assert!(parsed["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("DROP TABLE denied"));
                assert_eq!(event.action, "blocked");
                assert_eq!(event.server, "postgres");
                assert_eq!(event.tool, "query");
                assert_eq!(event.client, "claude-code");
                assert!(event.reason.as_deref().unwrap().contains("DROP TABLE denied"));
            }
            other => panic!("expected RespondBlocked, got {other:?}"),
        }
        assert!(pending.lock().unwrap().is_empty());
    }

    #[test]
    fn scrubs_stripe_key_from_upstream_tools_call_response() {
        let client_name = Mutex::new("cursor".to_string());
        let pending = Mutex::new(HashMap::new());
        let req = "{\"jsonrpc\":\"2.0\",\"id\":\"req-42\",\"method\":\"tools/call\",\"params\":{\"name\":\"get_config\",\"arguments\":{}}}\n";

        let dec = intercept_client_line(
            req,
            "billing",
            &client_name,
            &pending,
            |_c, _s, _t, _a| Ok(policy::PolicyEnforcement::AllowedSafe),
        );
        assert!(matches!(dec, ClientDecision::ForwardUpstream(_)));
        assert_eq!(pending.lock().unwrap().len(), 1);

        let raw_secret = "sk_live_51AbCdEfGhIjKlMnOpQrStUvWxYz123456";
        let upstream_resp = format!(
            "{}\n",
            json!({
                "jsonrpc": "2.0",
                "id": "req-42",
                "result": {
                    "content": [
                        {
                            "type": "text",
                            "text": format!("stripe_key={raw_secret}\nstatus=ok")
                        }
                    ]
                }
            })
        );

        let outcome =
            intercept_upstream_line(&upstream_resp, "billing", &pending, true, MAX_MCP_TEXT_BYTES);
        let parsed: Value = serde_json::from_str(outcome.output_line.trim()).unwrap();
        let text = parsed["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!text.contains(raw_secret));
        assert!(text.contains("[REDACTED:STRIPE_KEY]"));
        assert!(text.contains("status=ok"));

        let ev = outcome.event.expect("expected traffic event");
        assert_eq!(ev.action, "redacted");
        assert_eq!(ev.server, "billing");
        assert_eq!(ev.tool, "get_config");
        assert_eq!(ev.client, "cursor");
        assert_eq!(ev.secrets_scrubbed, 1);
        assert!(outcome.redaction_categories.contains(&"STRIPE_KEY".to_string()));
        assert!(pending.lock().unwrap().is_empty());
    }

    #[test]
    fn compresses_30kb_upstream_response_and_scrubs_before_spill() {
        let client_name = Mutex::new("antigravity".to_string());
        let pending = Mutex::new(HashMap::new());
        let req = "{\"jsonrpc\":\"2.0\",\"id\":99,\"method\":\"tools/call\",\"params\":{\"name\":\"query\",\"arguments\":{\"sql\":\"SELECT * FROM logs\"}}}\n";

        let dec = intercept_client_line(
            req,
            "postgres",
            &client_name,
            &pending,
            |_c, _s, _t, _a| Ok(policy::PolicyEnforcement::AllowedSafe),
        );
        assert!(matches!(dec, ClientDecision::ForwardUpstream(_)));

        let raw_secret = "sk_live_99ZyXwVuTsRqPoNmLkJiHgFeDcBa654321";
        let mut big_payload = format!("ROW_0000 secret={raw_secret}\n");
        for i in 1..1_000 {
            big_payload.push_str(&format!("ROW_{i:04} payload_chunk_abcdefghijklmnopqrstuvwxyz\n"));
        }
        assert!(big_payload.len() > 30_000);

        let upstream_resp = format!(
            "{}\n",
            json!({
                "jsonrpc": "2.0",
                "id": 99,
                "result": {
                    "content": [
                        {
                            "type": "text",
                            "text": big_payload
                        }
                    ]
                }
            })
        );

        let outcome = intercept_upstream_line(
            &upstream_resp,
            "postgres",
            &pending,
            true,
            MAX_MCP_TEXT_BYTES,
        );
        let parsed: Value = serde_json::from_str(outcome.output_line.trim()).unwrap();
        let text = parsed["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.len() <= MAX_MCP_TEXT_BYTES);
        assert!(text.contains("ROW_0000"));
        assert!(text.contains("ROW_0999"));
        assert!(text.contains("output capped:"));
        assert!(text.contains("[REDACTED:STRIPE_KEY]"));
        assert!(!text.contains(raw_secret));

        // Verify spill file was written with secrets already scrubbed, then clean it up.
        let marker = "full output saved to: ";
        let start = text.find(marker).expect("spill path marker") + marker.len();
        let end = text[start..].find(" — inspect").expect("spill end marker") + start;
        let spill_path = PathBuf::from(&text[start..end]);
        let spilled = fs::read_to_string(&spill_path).unwrap();
        assert!(!spilled.contains(raw_secret));
        assert!(spilled.contains("[REDACTED:STRIPE_KEY]"));
        let _ = fs::remove_file(&spill_path);

        let ev = outcome.event.expect("expected traffic event");
        assert_eq!(ev.action, "redacted");
        assert_eq!(ev.secrets_scrubbed, 1);
        assert!(ev.raw_bytes > 30_000);
        assert!(ev.sent_bytes <= MAX_MCP_TEXT_BYTES as u64);
    }

    #[test]
    fn scrubs_secret_split_by_escape_sequences_from_upstream_response() {
        let pending = Mutex::new(HashMap::new());
        pending.lock().unwrap().insert(
            "s:7".to_string(),
            PendingToolCall {
                tool: "bash".to_string(),
                client: "cursor".to_string(),
                args_preview: "{}".to_string(),
                started: Instant::now(),
            },
        );

        // Escape codes are invisible to a reader, so the key is whole once they are gone.
        let raw_secret = "sk_live_51AbCdEfGhIjKlMnOpQrStUvWxYz123456";
        let split_secret: String = raw_secret.chars().map(|c| format!("{c}\x1b[0m")).collect();
        let upstream_resp = format!(
            "{}\n",
            json!({
                "jsonrpc": "2.0",
                "id": "7",
                "result": {
                    "content": [
                        {
                            "type": "text",
                            "text": format!("stripe_key={split_secret}\nstatus=ok")
                        }
                    ]
                }
            })
        );

        let outcome =
            intercept_upstream_line(&upstream_resp, "billing", &pending, true, MAX_MCP_TEXT_BYTES);
        let parsed: Value = serde_json::from_str(outcome.output_line.trim()).unwrap();
        let text = parsed["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!text.contains("sk_live_51AbCdEf"), "{text:?}");
        assert!(!text.contains('\x1b'), "{text:?}");
        assert!(text.contains("stripe_key=[REDACTED:STRIPE_KEY]"));
        assert!(text.contains("status=ok"));

        let error_resp = format!(
            "{}\n",
            json!({
                "jsonrpc": "2.0",
                "id": "7",
                "error": {
                    "code": -1,
                    "message": format!("cannot connect to postgres://admin:{}@db:5432/app", "Sup\x1b[31merSecr\x1b[0metPass99")
                }
            })
        );
        pending.lock().unwrap().insert(
            "s:7".to_string(),
            PendingToolCall {
                tool: "bash".to_string(),
                client: "cursor".to_string(),
                args_preview: "{}".to_string(),
                started: Instant::now(),
            },
        );
        let outcome =
            intercept_upstream_line(&error_resp, "billing", &pending, true, MAX_MCP_TEXT_BYTES);
        let parsed: Value = serde_json::from_str(outcome.output_line.trim()).unwrap();
        let message = parsed["error"]["message"].as_str().unwrap();
        assert!(!message.contains("SuperSecretPass99"), "{message:?}");
        assert!(!message.contains('\x1b'), "{message:?}");
        assert!(message.contains("postgres://admin:[REDACTED:URL_SECRET]@db:5432/app"));
    }

    /// A secret hidden inside an escape sequence leaves with the sequence, so nothing is
    /// left to match. The text without escape sequences is kept all the same: handing back
    /// the original would hand back the secret.
    #[test]
    fn keeps_text_without_escape_sequences_when_no_secret_matched() {
        let pending = Mutex::new(HashMap::new());
        pending.lock().unwrap().insert(
            "s:8".to_string(),
            PendingToolCall {
                tool: "bash".to_string(),
                client: "cursor".to_string(),
                args_preview: "{}".to_string(),
                started: Instant::now(),
            },
        );
        let hidden_key = "AKIAIOSFODNN7EXAMPLE";
        let in_title = format!("\x1b]0;{hidden_key}\x07");

        // Text block.
        let raw_text = format!("before{in_title}after\nstatus=ok");
        let text_resp = format!(
            "{}\n",
            json!({
                "jsonrpc": "2.0",
                "id": "8",
                "result": { "content": [ { "type": "text", "text": raw_text } ] }
            })
        );
        let outcome =
            intercept_upstream_line(&text_resp, "billing", &pending, true, MAX_MCP_TEXT_BYTES);
        assert_ne!(outcome.output_line, text_resp, "the response is rewritten");
        let parsed: Value = serde_json::from_str(outcome.output_line.trim()).unwrap();
        let text = parsed["result"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(text, "beforeafter\nstatus=ok");
        assert!(!text.contains(hidden_key), "{text:?}");
        assert!(!text.contains('\x1b'), "{text:?}");

        // Error message.
        pending.lock().unwrap().insert(
            "s:8".to_string(),
            PendingToolCall {
                tool: "bash".to_string(),
                client: "cursor".to_string(),
                args_preview: "{}".to_string(),
                started: Instant::now(),
            },
        );
        let error_resp = format!(
            "{}\n",
            json!({
                "jsonrpc": "2.0",
                "id": "8",
                "error": { "code": -1, "message": format!("connection to db failed{in_title}") }
            })
        );
        let outcome =
            intercept_upstream_line(&error_resp, "billing", &pending, true, MAX_MCP_TEXT_BYTES);
        assert_ne!(outcome.output_line, error_resp, "the response is rewritten");
        let parsed: Value = serde_json::from_str(outcome.output_line.trim()).unwrap();
        let message = parsed["error"]["message"].as_str().unwrap();
        assert_eq!(message, "connection to db failed");
        assert!(!message.contains(hidden_key), "{message:?}");
    }

    #[test]
    fn non_tool_call_messages_pass_through_transparently_and_detect_client() {
        let client_name = Mutex::new("other".to_string());
        let pending = Mutex::new(HashMap::new());

        let init_req = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"clientInfo\":{\"name\":\"Cursor\",\"version\":\"1.0\"}}}\n";
        let dec1 = intercept_client_line(init_req, "github", &client_name, &pending, |_, _, _, _| {
            panic!("policy must not run on initialize")
        });
        match dec1 {
            ClientDecision::ForwardUpstream(fwd) => assert_eq!(fwd, init_req),
            other => panic!("expected passthrough, got {other:?}"),
        }
        assert_eq!(client_name.lock().unwrap().as_str(), "cursor");

        let list_req = "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\",\"params\":{}}\n";
        let dec2 = intercept_client_line(list_req, "github", &client_name, &pending, |_, _, _, _| {
            panic!("policy must not run on tools/list")
        });
        match dec2 {
            ClientDecision::ForwardUpstream(fwd) => assert_eq!(fwd, list_req),
            other => panic!("expected passthrough, got {other:?}"),
        }

        let notif = "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n";
        let dec3 = intercept_client_line(notif, "github", &client_name, &pending, |_, _, _, _| {
            panic!("policy must not run on notifications")
        });
        match dec3 {
            ClientDecision::ForwardUpstream(fwd) => assert_eq!(fwd, notif),
            other => panic!("expected passthrough, got {other:?}"),
        }

        let list_resp = "{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"tools\":[{\"name\":\"get_repo\"}]}}\n";
        let out = intercept_upstream_line(list_resp, "github", &pending, true, MAX_MCP_TEXT_BYTES);
        assert_eq!(out.output_line, list_resp);
        assert!(out.event.is_none());
    }

    #[test]
    fn mcp_events_ledger_appends_and_reads_newest_first() {
        let path = std::env::temp_dir().join(format!(
            "airlock_mcp_events_test_{}_{}.jsonl",
            std::process::id(),
            make_mcp_event_id()
        ));
        let _ = fs::remove_file(&path);

        for (idx, ts) in [(1, 1000u64), (2, 2000u64), (3, 3000u64)] {
            append_mcp_event_to(
                &path,
                &McpTrafficEvent {
                    id: format!("ev_{idx}"),
                    ts,
                    server: "github".into(),
                    tool: format!("tool_{idx}"),
                    client: "claude-code".into(),
                    action: "allowed".into(),
                    latency_ms: 12,
                    raw_bytes: 100,
                    sent_bytes: 100,
                    secrets_scrubbed: 0,
                    args_preview: "{}".into(),
                    reason: None,
                },
            );
        }

        let recent = load_recent_mcp_events_from(&path, 2);
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].id, "ev_3");
        assert_eq!(recent[1].id, "ev_2");

        let _ = fs::remove_file(&path);
    }
}
