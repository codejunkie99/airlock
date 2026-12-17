use std::collections::{HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, WaitTimeoutResult};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use deno_task_shell::parser::{self, CommandInner, PipelineInner, Sequence, Word, WordPart};
use grep_matcher::Matcher;
use grep_regex::{RegexMatcher, RegexMatcherBuilder};

use crate::output;
use crate::runner_win::{self, OwnedHandle};
use crate::shell::{self, BatchJob};
use crate::workspace_cache;

const MAX_SESSION_BUF_BYTES: usize = 1024 * 1024;
const EOF_DRAIN_GRACE_MS: u64 = 100;

fn lock_unpoisoned<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn wait_timeout_unpoisoned<'a, T>(
    cvar: &Condvar,
    guard: MutexGuard<'a, T>,
    dur: Duration,
) -> (MutexGuard<'a, T>, WaitTimeoutResult) {
    cvar.wait_timeout(guard, dur)
        .unwrap_or_else(|e| e.into_inner())
}

enum WaitForSpec {
    Port(u16),
    Regex(RegexMatcher),
}

enum SessionLaunch {
    Direct(PathBuf, Vec<OsString>),
    CmdRaw(String),
}

struct SessionOutputState {
    buf: VecDeque<u8>,
    exited: bool,
    exit_code: Option<i32>,
    stdout_eof: bool,
    stderr_eof: bool,
    generation: u64,
}

impl SessionOutputState {
    fn is_fully_finished(&self) -> bool {
        self.exited && self.stdout_eof && self.stderr_eof
    }

    fn push_bytes(&mut self, data: &[u8]) {
        if !data.is_empty() {
            self.generation = self.generation.wrapping_add(1);
        }
        for &b in data {
            if self.buf.len() >= MAX_SESSION_BUF_BYTES {
                self.buf.pop_front();
            }
            self.buf.push_back(b);
        }
    }

    fn snapshot_string(&self) -> String {
        if self.buf.is_empty() {
            return String::new();
        }
        let mut bytes = Vec::with_capacity(self.buf.len());
        let (a, b) = self.buf.as_slices();
        bytes.extend_from_slice(a);
        bytes.extend_from_slice(b);
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn drain_string(&mut self) -> String {
        if self.buf.is_empty() {
            return String::new();
        }
        let bytes: Vec<u8> = self.buf.drain(..).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

struct Session {
    pid: u32,
    job: OwnedHandle,
    stdin_write: Arc<Mutex<Option<OwnedHandle>>>,
    shared: Arc<(Mutex<SessionOutputState>, Condvar)>,
    threads: Vec<JoinHandle<()>>,
}

/// Manages long-running background sessions separately from one-shot `run` / `run_batch`.
pub struct SessionManager {
    sessions: Mutex<HashMap<String, Session>>,
    next_id: AtomicU64,
}

impl Default for SessionManager {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionManager {
    pub fn new() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        }
    }

    #[allow(dead_code)]
    pub fn start_with_root(
        &self,
        cmd: &str,
        cwd: Option<&str>,
        root: Option<&Path>,
    ) -> Result<String, String> {
        self.start_with_root_opts(cmd, cwd, root, None, None, None)
    }

    /// Starts a background process. `sandbox` is the kernel sandbox configuration `run`
    /// uses; when its guards are active the process starts under the same Seatbelt profile.
    pub fn start_with_root_opts(
        &self,
        cmd: &str,
        cwd: Option<&str>,
        root: Option<&Path>,
        wait_for: Option<&str>,
        timeout_ms: Option<u64>,
        sandbox: Option<&crate::sandbox::SandboxConfig>,
    ) -> Result<String, String> {
        let t0 = Instant::now();
        let resolved_cwd = match (root, cwd) {
            (Some(r), None) => shell::canonicalize_clean(r).unwrap_or_else(|_| r.to_path_buf()),
            (Some(r), Some(raw)) if raw.trim().is_empty() => {
                shell::canonicalize_clean(r).unwrap_or_else(|_| r.to_path_buf())
            }
            (Some(r), Some(raw)) => {
                let p = shell::normalize_windows_path(raw);
                let candidate = if p.is_absolute() { p } else { r.join(p) };
                shell::check_path_within_root(r, &candidate)?
            }
            (None, _) => shell::resolve_cwd(cwd).map_err(|e| e.to_string())?,
        };
        if !resolved_cwd.is_dir() {
            return Err(format!(
                "session cwd is not an existing directory: {}",
                resolved_cwd.display()
            ));
        }

        // Validate wait_for BEFORE spawning so an invalid regex or port:0 never leaks a child.
        let wait_spec = match wait_for {
            Some(pattern) => Some(parse_wait_for(pattern)?),
            None => None,
        };

        let env = runner_win::cached_process_env();
        let launch = resolve_session_command(cmd, &resolved_cwd, &env)?;

        let mut spawned = match launch {
            SessionLaunch::Direct(program, args) => {
                let (program, args) = sandbox
                    .and_then(|cfg| crate::sandbox::wrap_for_sandbox_os(&program, &args, cfg))
                    .unwrap_or((program, args));
                runner_win::spawn_isolated(&program, &args, &resolved_cwd, &env)?
            }
            SessionLaunch::CmdRaw(raw_cmd) => {
                runner_win::spawn_cmd_raw_sandboxed(&raw_cmd, &resolved_cwd, &env, sandbox)?
            }
        };
        let pid = spawned.pid;
        let stdout_h = spawned.stdout_read.take().expect("stdout_read");
        let stderr_h = spawned.stderr_read.take().expect("stderr_read");
        let stdin_h = spawned.stdin_write.take().expect("stdin_write");
        let process_h = spawned.process;

        let shared = Arc::new((
            Mutex::new(SessionOutputState {
                buf: VecDeque::with_capacity(4096),
                exited: false,
                exit_code: None,
                stdout_eof: false,
                stderr_eof: false,
                generation: 0,
            }),
            Condvar::new(),
        ));

        let out_thread = spawn_session_reader(stdout_h, shared.clone(), true);
        let err_thread = spawn_session_reader(stderr_h, shared.clone(), false);
        let shared_wait = shared.clone();
        let watch_thread = thread::spawn(move || {
            let code = runner_win::wait_process_exit(&process_h);
            let (lock, cvar) = &*shared_wait;
            let mut guard = lock_unpoisoned(lock);
            guard.exited = true;
            guard.exit_code = Some(code);
            guard.generation = guard.generation.wrapping_add(1);
            cvar.notify_all();
            drop(guard);
            drop(process_h);
        });

        let id = format!("s{}", self.next_id.fetch_add(1, Ordering::Relaxed));

        let (initial_output, exited, exit_code, matched) = if let Some(spec) = wait_spec.as_ref() {
            let cap_ms = timeout_ms.unwrap_or(10_000).clamp(50, 30_000);
            wait_for_session_condition(&shared, spec, cap_ms)
        } else {
            let cap_ms = timeout_ms.unwrap_or(50).min(5_000);
            wait_until_output_or_exit(&shared, cap_ms)
        };

        let session = Session {
            pid,
            job: spawned.job,
            stdin_write: Arc::new(Mutex::new(Some(stdin_h))),
            shared,
            threads: vec![out_thread, err_thread, watch_thread],
        };

        lock_unpoisoned(&self.sessions).insert(id.clone(), session);

        let ms = t0.elapsed().as_millis();
        let status = match (exited, exit_code, wait_for.is_some() && !matched) {
            (true, Some(code), _) => format!("exited {code}"),
            (_, _, true) => format!("pid {pid} · wait_for timed out"),
            _ => format!("pid {pid}"),
        };
        let header = format!("session {id} started (pid {pid})\n");
        let footer = format!("[{ms}ms · session {id} · {status}]");
        let max_bytes = output::configured_max_output_bytes(output::DEFAULT_RUN_MAX_OUTPUT_BYTES);
        let clean = if max_bytes == 0 {
            initial_output
        } else {
            output::cap_mcp_output(
                initial_output,
                max_bytes.saturating_sub(header.len() + footer.len() + 2).max(256),
            )
        };
        let mut out = header;
        if !clean.is_empty() {
            out.push_str(&clean);
            if !out.ends_with('\n') {
                out.push('\n');
            }
        }
        out.push_str(&footer);
        Ok(out)
    }

    #[allow(dead_code)]
    pub fn read(&self, id: &str, wait_ms: Option<u64>) -> Result<String, String> {
        self.read_opts(id, wait_ms, None, None)
    }

    pub fn read_opts(
        &self,
        id: &str,
        wait_ms: Option<u64>,
        wait_for: Option<&str>,
        timeout_ms: Option<u64>,
    ) -> Result<String, String> {
        let t0 = Instant::now();
        let wait_spec = match wait_for {
            Some(pattern) => Some(parse_wait_for(pattern)?),
            None => None,
        };
        let shared = {
            let guard = lock_unpoisoned(&self.sessions);
            let sess = guard
                .get(id)
                .ok_or_else(|| format!("unknown session '{id}'"))?;
            sess.shared.clone()
        };

        let (text, exited, exit_code, matched) = if let Some(spec) = wait_spec.as_ref() {
            let cap_ms = timeout_ms.or(wait_ms).unwrap_or(10_000).clamp(50, 30_000);
            wait_for_session_condition(&shared, spec, cap_ms)
        } else {
            let wait_cap = wait_ms.or(timeout_ms).unwrap_or(0).min(10_000);
            wait_until_output_or_exit(&shared, wait_cap)
        };

        let ms = t0.elapsed().as_millis();
        let status = match (exited, exit_code, wait_for.is_some() && !matched) {
            (true, Some(code), _) => format!("exited {code}"),
            (_, _, true) => "running · wait_for timed out".to_string(),
            _ => "running".to_string(),
        };
        let footer = format!("[{ms}ms · session {id} · {status}]");
        let max_bytes = output::configured_max_output_bytes(output::DEFAULT_RUN_MAX_OUTPUT_BYTES);
        let clean = if max_bytes == 0 {
            text
        } else {
            output::cap_mcp_output(
                text,
                max_bytes.saturating_sub(footer.len() + 2).max(256),
            )
        };
        let mut out = String::new();
        if !clean.is_empty() {
            out.push_str(&clean);
            if !out.ends_with('\n') {
                out.push('\n');
            }
        }
        out.push_str(&footer);
        Ok(out)
    }

    #[allow(dead_code)]
    pub fn write(&self, id: &str, input: &str) -> Result<String, String> {
        self.write_opts(id, input, None, None, None)
    }

    pub fn write_opts(
        &self,
        id: &str,
        input: &str,
        wait_ms: Option<u64>,
        wait_for: Option<&str>,
        timeout_ms: Option<u64>,
    ) -> Result<String, String> {
        let t0 = Instant::now();
        let wait_spec = match wait_for {
            Some(pattern) => Some(parse_wait_for(pattern)?),
            None => None,
        };
        let (stdin_arc, shared) = {
            let guard = lock_unpoisoned(&self.sessions);
            let sess = guard
                .get(id)
                .ok_or_else(|| format!("unknown session '{id}'"))?;
            (sess.stdin_write.clone(), sess.shared.clone())
        };
        {
            let stdin_guard = lock_unpoisoned(&stdin_arc);
            let stdin_h = stdin_guard
                .as_ref()
                .ok_or_else(|| format!("session '{id}' stdin is closed"))?;
            runner_win::write_all_handle(stdin_h, input.as_bytes())?;
        }

        if wait_for.is_none() && wait_ms.is_none() && timeout_ms.is_none() {
            let ms = t0.elapsed().as_millis();
            return Ok(format!(
                "wrote {} bytes to session {id}\n[{ms}ms · session {id} · wrote {} bytes]",
                input.len(),
                input.len()
            ));
        }

        let (text, exited, exit_code, matched) = if let Some(spec) = wait_spec.as_ref() {
            let cap_ms = timeout_ms.or(wait_ms).unwrap_or(10_000).clamp(50, 30_000);
            wait_for_session_condition(&shared, spec, cap_ms)
        } else {
            let wait_cap = wait_ms.or(timeout_ms).unwrap_or(200).min(10_000);
            wait_until_output_or_exit(&shared, wait_cap)
        };

        let ms = t0.elapsed().as_millis();
        let status = match (exited, exit_code, wait_for.is_some() && !matched) {
            (true, Some(code), _) => format!("exited {code}"),
            (_, _, true) => "running · wait_for timed out".to_string(),
            _ => "running".to_string(),
        };
        let footer = format!("[{ms}ms · session {id} · {status}]");
        let max_bytes = output::configured_max_output_bytes(output::DEFAULT_RUN_MAX_OUTPUT_BYTES);
        let clean = if max_bytes == 0 {
            text
        } else {
            output::cap_mcp_output(
                text,
                max_bytes.saturating_sub(footer.len() + 2).max(256),
            )
        };
        let mut out = String::new();
        if !clean.is_empty() {
            out.push_str(&clean);
            if !out.ends_with('\n') {
                out.push('\n');
            }
        }
        out.push_str(&footer);
        Ok(out)
    }

    pub fn kill(&self, id: &str) -> Result<String, String> {
        let t0 = Instant::now();
        let mut sess = {
            let mut guard = lock_unpoisoned(&self.sessions);
            guard
                .remove(id)
                .ok_or_else(|| format!("unknown session '{id}'"))?
        };

        let pid = sess.pid;
        // Terminate the job before taking stdin_write so any blocked WriteFile unblocks with ERROR_BROKEN_PIPE.
        runner_win::terminate_job(&sess.job, 1);
        drop(lock_unpoisoned(&sess.stdin_write).take());
        drop(sess.job);

        // Wait for reader/watcher threads to flush final bytes and exit
        for handle in sess.threads.drain(..) {
            let _ = handle.join();
        }

        let tail = {
            let (lock, _) = &*sess.shared;
            let mut guard = lock_unpoisoned(lock);
            guard.drain_string()
        };
        let ms = t0.elapsed().as_millis();
        let footer = format!("session {id} (pid {pid}) killed\n[{ms}ms · session {id} killed]");
        let max_bytes = output::configured_max_output_bytes(output::DEFAULT_RUN_MAX_OUTPUT_BYTES);
        let clean_tail = if max_bytes == 0 {
            tail
        } else {
            output::cap_mcp_output(
                tail,
                max_bytes.saturating_sub(footer.len() + 2).max(256),
            )
        };

        let mut out = String::new();
        if !clean_tail.is_empty() {
            out.push_str(&clean_tail);
            if !out.ends_with('\n') {
                out.push('\n');
            }
        }
        out.push_str(&footer);
        Ok(out)
    }
}

fn parse_wait_for(wait_for: &str) -> Result<WaitForSpec, String> {
    if let Some(port_str) = wait_for.strip_prefix("port:") {
        let port: u16 = port_str
            .trim()
            .parse()
            .map_err(|_| format!("invalid port in wait_for '{wait_for}'"))?;
        if port == 0 {
            return Err("invalid port 0 in wait_for".to_string());
        }
        return Ok(WaitForSpec::Port(port));
    }
    let matcher = RegexMatcherBuilder::new()
        .multi_line(true)
        .crlf(true)
        .size_limit(2 * 1024 * 1024)
        .dfa_size_limit(2 * 1024 * 1024)
        .build(wait_for)
        .map_err(|e| format!("invalid wait_for regex '{wait_for}': {e}"))?;
    Ok(WaitForSpec::Regex(matcher))
}

fn wait_until_output_or_exit(
    shared: &Arc<(Mutex<SessionOutputState>, Condvar)>,
    wait_cap_ms: u64,
) -> (String, bool, Option<i32>, bool) {
    let (lock, cvar) = &**shared;
    let mut guard = lock_unpoisoned(lock);
    if wait_cap_ms > 0 {
        let deadline = Instant::now() + Duration::from_millis(wait_cap_ms);
        while guard.buf.is_empty() && !guard.is_fully_finished() {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let (ng, wr) = wait_timeout_unpoisoned(cvar, guard, deadline.duration_since(now));
            guard = ng;
            if wr.timed_out() {
                break;
            }
        }
    }
    // If child already exited while pipe reader is closing, give a short drain grace.
    if guard.exited && !(guard.stdout_eof && guard.stderr_eof) {
        let drain_dl = Instant::now() + Duration::from_millis(EOF_DRAIN_GRACE_MS);
        while !(guard.stdout_eof && guard.stderr_eof) {
            let now = Instant::now();
            if now >= drain_dl {
                break;
            }
            let (ng, wr) = wait_timeout_unpoisoned(cvar, guard, drain_dl.duration_since(now));
            guard = ng;
            if wr.timed_out() {
                break;
            }
        }
    }
    (guard.drain_string(), guard.exited, guard.exit_code, true)
}

fn wait_for_session_condition(
    shared: &Arc<(Mutex<SessionOutputState>, Condvar)>,
    spec: &WaitForSpec,
    cap_ms: u64,
) -> (String, bool, Option<i32>, bool) {
    let deadline = Instant::now() + Duration::from_millis(cap_ms);
    let (lock, cvar) = &**shared;

    match spec {
        WaitForSpec::Port(port) => {
            let addr_v4 = SocketAddr::from((Ipv4Addr::LOCALHOST, *port));
            let addr_v6 = SocketAddr::from((Ipv6Addr::LOCALHOST, *port));
            let mut connected = false;
            loop {
                let rem = deadline.saturating_duration_since(Instant::now());
                let probe_timeout = rem.min(Duration::from_millis(60)).max(Duration::from_millis(1));
                if TcpStream::connect_timeout(&addr_v4, probe_timeout).is_ok()
                    || TcpStream::connect_timeout(&addr_v6, probe_timeout).is_ok()
                {
                    connected = true;
                    break;
                }
                let rem = deadline.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    break;
                }
                let mut guard = lock_unpoisoned(lock);
                if guard.exited {
                    break;
                }
                let wait_step = rem.min(Duration::from_millis(40));
                let (ng, _) = wait_timeout_unpoisoned(cvar, guard, wait_step);
                guard = ng;
                if guard.exited || Instant::now() >= deadline {
                    break;
                }
            }
            let mut guard = lock_unpoisoned(lock);
            if guard.exited && !(guard.stdout_eof && guard.stderr_eof) {
                let drain_dl = Instant::now() + Duration::from_millis(EOF_DRAIN_GRACE_MS);
                while !(guard.stdout_eof && guard.stderr_eof) {
                    let now = Instant::now();
                    if now >= drain_dl {
                        break;
                    }
                    let (ng, wr) = wait_timeout_unpoisoned(cvar, guard, drain_dl.duration_since(now));
                    guard = ng;
                    if wr.timed_out() {
                        break;
                    }
                }
            }
            (guard.drain_string(), guard.exited, guard.exit_code, connected)
        }
        WaitForSpec::Regex(matcher) => {
            let matched;
            let mut guard = lock_unpoisoned(lock);
            loop {
                let snap = guard.snapshot_string();
                let snap_gen = guard.generation;
                drop(guard);

                let cleaned = output::strip_ansi(&snap);
                if matcher.is_match(cleaned.as_bytes()).unwrap_or(false) {
                    matched = true;
                    guard = lock_unpoisoned(lock);
                    break;
                }

                guard = lock_unpoisoned(lock);
                if guard.generation != snap_gen {
                    continue;
                }
                if guard.is_fully_finished() {
                    matched = false;
                    break;
                }
                let now = Instant::now();
                if now >= deadline {
                    matched = false;
                    break;
                }
                let wait_step = deadline.saturating_duration_since(now);
                let (ng, _) = wait_timeout_unpoisoned(cvar, guard, wait_step);
                guard = ng;
            }
            (guard.drain_string(), guard.exited, guard.exit_code, matched)
        }
    }
}

impl Drop for SessionManager {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.sessions.lock() {
            for (_, sess) in guard.drain() {
                runner_win::terminate_job(&sess.job, 1);
                drop(lock_unpoisoned(&sess.stdin_write).take());
            }
        }
    }
}

fn spawn_session_reader(
    handle: OwnedHandle,
    shared: Arc<(Mutex<SessionOutputState>, Condvar)>,
    is_stdout: bool,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            let read_bytes = runner_win::read_handle_chunk(&handle, &mut buf);
            if read_bytes == 0 {
                break;
            }
            let (lock, cvar) = &*shared;
            if let Ok(mut guard) = lock.lock() {
                guard.push_bytes(&buf[..read_bytes]);
                cvar.notify_all();
            }
        }
        let (lock, cvar) = &*shared;
        if let Ok(mut guard) = lock.lock() {
            if is_stdout {
                guard.stdout_eof = true;
            } else {
                guard.stderr_eof = true;
            }
            guard.generation = guard.generation.wrapping_add(1);
            cvar.notify_all();
        }
        drop(handle);
    })
}

fn resolve_session_command(
    cmd: &str,
    cwd: &Path,
    env: &HashMap<OsString, OsString>,
) -> Result<SessionLaunch, String> {
    let normalized = shell::preprocess_command(cmd);
    if let Ok(list) = parser::parse(&normalized) {
        if list.items.len() == 1 && !list.items[0].is_async {
            if let Sequence::Pipeline(p) = &list.items[0].sequence {
                if !p.negated {
                    if let PipelineInner::Command(c) = &p.inner {
                        if c.redirect.is_none() {
                            if let CommandInner::Simple(s) = &c.inner {
                                if s.env_vars.is_empty() && !s.args.is_empty() {
                                    if let Some(parts) = try_literal_args(&s.args) {
                                        let prog = runner_win::resolve_executable(
                                            OsStr::new(&parts[0]),
                                            cwd,
                                            env,
                                        )?;
                                        let args: Vec<OsString> =
                                            parts.into_iter().skip(1).map(OsString::from).collect();
                                        return Ok(SessionLaunch::Direct(prog, args));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(SessionLaunch::CmdRaw(cmd.to_string()))
}

fn try_literal_args(words: &[Word]) -> Option<Vec<String>> {
    let mut out = Vec::with_capacity(words.len());
    for w in words {
        let mut s = String::new();
        for part in w.parts() {
            match part {
                WordPart::Text(t) => {
                    if t.contains('*') || t.contains('?') || t.contains('[') {
                        return None;
                    }
                    s.push_str(t);
                }
                WordPart::Quoted(inner) => {
                    for p in inner {
                        if let WordPart::Text(t) = p {
                            s.push_str(t);
                        } else {
                            return None;
                        }
                    }
                }
                _ => return None,
            }
        }
        out.push(s);
    }
    Some(out)
}

/// Runs a ~1-second latency profiler + Windows 11 Dev Drive & tool check.
pub async fn run_doctor() -> String {
    let total_start = Instant::now();
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let exe_path = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "unknown".to_string());
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    let mut report = String::new();
    report.push_str("airlock doctor\n");
    report.push_str("==============\n");
    report.push_str(&format!("Binary:   {exe_path}\n"));
    #[cfg(windows)]
    let os_label = "Windows";
    #[cfg(target_os = "macos")]
    let os_label = "macOS";
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let os_label = std::env::consts::OS;
    report.push_str(&format!("OS / CPU: {os_label} · {cpus} logical threads\n"));
    report.push_str(&format!("CWD:      {}\n", cwd.display()));
    report.push_str(&format!("Web search: {}\n", crate::web::search_provider_status()));

    if let Some((root, fs_name, is_fast_fs)) = runner_win::inspect_volume(&cwd) {
        #[cfg(windows)]
        {
            if is_fast_fs {
                report.push_str(&format!(
                    "Storage:  {root} ({fs_name} Dev Drive — optimal for fast builds & Defender async scan)\n"
                ));
            } else {
                report.push_str(&format!(
                    "Storage:  {root} ({fs_name} — tip: a Windows 11 ReFS Dev Drive or Defender folder exclusion cuts antivirus scan pauses on tiny spawns)\n"
                ));
            }
        }
        #[cfg(not(windows))]
        {
            let note = if is_fast_fs {
                "APFS — copy-on-write native volume"
            } else {
                "native volume"
            };
            report.push_str(&format!("Storage:  {root} ({fs_name} — {note})\n"));
        }
    }

    // Warmup
    let _ = shell::run_command("echo ok", None, None).await;

    // 1. Built-in latency (5 runs)
    let mut builtin_samples = Vec::with_capacity(5);
    for _ in 0..5 {
        let t = Instant::now();
        let _ = shell::run_command("echo ok", None, None).await;
        builtin_samples.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    builtin_samples.sort_by(|a, b| a.total_cmp(b));
    let builtin_med = builtin_samples[2];

    // 2. Built-in 12x parallel burst
    let jobs: Vec<BatchJob> = (0..12)
        .map(|_| BatchJob {
            id: None,
            cmd: "ls . | wc -l".to_string(),
            cwd: None,
            timeout_ms: None,
            after: Vec::new(),
            after_any: Vec::new(),
        })
        .collect();
    let burst_out = shell::run_batch(jobs, None).await;

    // 2b. Piped rg self-check & 6x parallel rg (cold vs warm cache)
    let pipe_rg = shell::run_command("echo airlock_ok | rg airlock_ok", None, None).await;
    let pipe_ok = pipe_rg
        .map(|o| o.exit_code == 0 && o.stdout.trim() == "airlock_ok")
        .unwrap_or(false);
    let rg_jobs: Vec<BatchJob> = (0..6)
        .map(|_| BatchJob {
            id: None,
            cmd: "rg -c \"airlock\" .".to_string(),
            cwd: None,
            timeout_ms: Some(5000),
            after: Vec::new(),
            after_any: Vec::new(),
        })
        .collect();
    let rg_cold = shell::run_batch(rg_jobs.clone(), None).await;
    let rg_warm = shell::run_batch(rg_jobs, None).await;

    // 3. External native spawn latency (5 runs)
    #[cfg(windows)]
    let ext_cmd = "cmd /c exit 0";
    #[cfg(not(windows))]
    let ext_cmd = "sh -c 'exit 0'";
    let mut ext_samples = Vec::with_capacity(5);
    for _ in 0..5 {
        let t = Instant::now();
        let _ = shell::run_command(ext_cmd, None, None).await;
        ext_samples.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    ext_samples.sort_by(|a, b| a.total_cmp(b));
    let ext_med = ext_samples[2];

    // 4. Secondary shell baseline (1 run)
    #[cfg(windows)]
    let (baseline_cmd, baseline_label) = (
        "powershell -NoProfile -NonInteractive -Command exit 0",
        "powershell 5.1 (-NoProfile):      ",
    );
    #[cfg(not(windows))]
    let (baseline_cmd, baseline_label) = (
        "zsh -f -c 'exit 0'",
        "zsh (-f):                         ",
    );
    let ps_t = Instant::now();
    let ps_res = shell::run_command(baseline_cmd, None, Some(5000)).await;
    let ps_ms = ps_t.elapsed().as_secs_f64() * 1000.0;
    let ps_note = match ps_res {
        Ok(o) if o.exit_code == 0 => {
            let ratio = ps_ms / builtin_med.max(0.05);
            format!("{ps_ms:.1} ms ({ratio:.0}x slower than airlock built-in)")
        }
        _ => "unavailable".to_string(),
    };

    let (tc, ec, lb, hits, misses) = workspace_cache::global().stats_summary();
    report.push_str("\nLatency check:\n");
    report.push_str(&format!("  built-in (echo ok, median of 5): {builtin_med:.2} ms\n"));
    report.push_str(&format!(
        "  built-in 12x parallel burst:       {} ms\n",
        burst_out.total_elapsed_ms
    ));
    report.push_str(&format!(
        "  6x parallel rg (cold -> warm):     {} ms -> {} ms\n",
        rg_cold.total_elapsed_ms, rg_warm.total_elapsed_ms
    ));
    report.push_str(&format!(
        "  piped `| rg` self-test:            {}\n",
        if pipe_ok { "PASS" } else { "FAIL" }
    ));
    #[cfg(windows)]
    report.push_str(&format!("  external (cmd /c exit, median 5):  {ext_med:.2} ms\n"));
    #[cfg(not(windows))]
    report.push_str(&format!("  external (sh -c exit, median 5):   {ext_med:.2} ms\n"));
    report.push_str(&format!("  {baseline_label} {ps_note}\n"));
    report.push_str(&format!(
        "  workspace cache:                   enabled={} (trees={}, entries={}, lru={}KB, hits={}, misses={})\n",
        workspace_cache::global().is_enabled(),
        tc,
        ec,
        lb / 1024,
        hits,
        misses
    ));

    report.push_str("\nAgents:\n");
    for a in crate::install::inspect_agent_details() {
        let state = match (a.detected, a.configured) {
            (_, true) => "configured",
            (true, false) => "detected, not configured",
            (false, false) => "not detected",
        };
        report.push_str(&format!(
            "  {:<15} {state}{} ({})\n",
            a.name,
            if a.rules_installed { " · rules" } else { "" },
            a.config_path
        ));
    }

    report.push_str("\nTools on PATH:\n");
    #[cfg(windows)]
    let tools = ["git", "python", "node", "cargo", "rojo"];
    #[cfg(not(windows))]
    let tools = ["git", "python3", "node", "cargo", "clang"];
    for tool in tools {
        match which::which(tool) {
            Ok(p) => report.push_str(&format!("  {tool:<7} -> {}\n", p.display())),
            Err(_) => report.push_str(&format!("  {tool:<7} -> not found\n")),
        }
    }

    let total_ms = total_start.elapsed().as_millis();
    report.push_str(&format!("\n[{total_ms}ms · doctor]"));
    report
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct DoctorToolInfo {
    pub name: String,
    pub path: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct DoctorReport {
    pub binary: String,
    pub os: String,
    pub cpus: usize,
    pub storage_root: Option<String>,
    pub storage_fs: Option<String>,
    pub builtin_median_ms: f64,
    pub parallel_burst_ms: u64,
    pub external_median_ms: f64,
    pub shell_baseline_label: String,
    pub shell_baseline_ms: Option<f64>,
    pub pipe_rg_pass: bool,
    pub cache_enabled: bool,
    pub cache_trees: usize,
    pub cache_entries: usize,
    pub cache_lru_kb: usize,
    pub cache_hits: u64,
    pub cache_misses: u64,
    pub hud_connected: bool,
    pub tools: Vec<DoctorToolInfo>,
    pub total_ms: u64,
}

pub async fn run_doctor_report() -> DoctorReport {
    let total_start = Instant::now();
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let binary = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "unknown".to_string());
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    #[cfg(target_os = "macos")]
    let os = "macOS".to_string();
    #[cfg(windows)]
    let os = "Windows".to_string();
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let os = std::env::consts::OS.to_string();

    let (storage_root, storage_fs) = match runner_win::inspect_volume(&cwd) {
        Some((r, fs, _)) => (Some(r), Some(fs)),
        None => (None, None),
    };

    let _ = shell::run_command("echo ok", None, None).await;
    let mut builtin_samples = Vec::with_capacity(5);
    for _ in 0..5 {
        let t = Instant::now();
        let _ = shell::run_command("echo ok", None, None).await;
        builtin_samples.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    builtin_samples.sort_by(|a, b| a.total_cmp(b));
    let builtin_median_ms = builtin_samples[2];

    let jobs: Vec<BatchJob> = (0..12)
        .map(|_| BatchJob {
            id: None,
            cmd: "ls . | wc -l".to_string(),
            cwd: None,
            timeout_ms: None,
            after: Vec::new(),
            after_any: Vec::new(),
        })
        .collect();
    let burst_out = shell::run_batch(jobs, None).await;

    let pipe_rg = shell::run_command("echo airlock_ok | rg airlock_ok", None, None).await;
    let pipe_rg_pass = pipe_rg
        .map(|o| o.exit_code == 0 && o.stdout.trim() == "airlock_ok")
        .unwrap_or(false);

    #[cfg(windows)]
    let ext_cmd = "cmd /c exit 0";
    #[cfg(not(windows))]
    let ext_cmd = "sh -c 'exit 0'";
    let mut ext_samples = Vec::with_capacity(5);
    for _ in 0..5 {
        let t = Instant::now();
        let _ = shell::run_command(ext_cmd, None, None).await;
        ext_samples.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    ext_samples.sort_by(|a, b| a.total_cmp(b));
    let external_median_ms = ext_samples[2];

    #[cfg(windows)]
    let (baseline_cmd, baseline_label) = (
        "powershell -NoProfile -NonInteractive -Command exit 0",
        "PowerShell 5.1",
    );
    #[cfg(not(windows))]
    let (baseline_cmd, baseline_label) = ("zsh -f -c 'exit 0'", "zsh -f");
    let t_base = Instant::now();
    let base_res = shell::run_command(baseline_cmd, None, Some(5000)).await;
    let shell_baseline_ms = match base_res {
        Ok(o) if o.exit_code == 0 => Some(t_base.elapsed().as_secs_f64() * 1000.0),
        _ => None,
    };

    let (cache_trees, cache_entries, lb, cache_hits, cache_misses) =
        workspace_cache::global().stats_summary();

    #[cfg(windows)]
    let tool_names = ["git", "python", "node", "cargo", "rustc"];
    #[cfg(not(windows))]
    let tool_names = ["git", "python3", "node", "cargo", "swift", "clang"];
    let tools = tool_names
        .iter()
        .map(|name| DoctorToolInfo {
            name: (*name).to_string(),
            path: which::which(name).ok().map(|p| p.display().to_string()),
        })
        .collect();

    DoctorReport {
        binary,
        os,
        cpus,
        storage_root,
        storage_fs,
        builtin_median_ms,
        parallel_burst_ms: burst_out.total_elapsed_ms as u64,
        external_median_ms,
        shell_baseline_label: baseline_label.to_string(),
        shell_baseline_ms,
        pipe_rg_pass,
        cache_enabled: workspace_cache::global().is_enabled(),
        cache_trees,
        cache_entries,
        cache_lru_kb: lb / 1024,
        cache_hits,
        cache_misses,
        hud_connected: crate::approval_ipc::is_hud_connected(),
        tools,
        total_ms: total_start.elapsed().as_millis() as u64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_start_wait_for_banner_and_kill_work() {
        let mgr = SessionManager::new();
        #[cfg(windows)]
        let cmd = "cmd /c echo BEFORE_TOKEN & ping -n 2 127.0.0.1 >nul";
        #[cfg(not(windows))]
        let cmd = "sh -c 'echo BEFORE_TOKEN; sleep 2'";
        let out = mgr
            .start_with_root_opts(
                cmd,
                None,
                None,
                Some("BEFORE_TOKEN"),
                Some(3000),
                None,
            )
            .unwrap();
        assert!(out.contains("BEFORE_TOKEN"));
        assert!(!out.contains("wait_for timed out"));
        let id = out
            .split_whitespace()
            .nth(1)
            .expect("session id")
            .to_string();
        let killed = mgr.kill(&id).unwrap();
        assert!(killed.contains("killed"));
    }

    #[test]
    fn kill_unblocks_full_stdin_pipe_writer_without_deadlock() {
        let mgr = Arc::new(SessionManager::new());
        #[cfg(windows)]
        let cmd = "cmd /c ping -n 4 127.0.0.1 >nul";
        #[cfg(not(windows))]
        let cmd = "sh -c 'sleep 4'";
        let out = mgr
            .start_with_root_opts(
                cmd,
                None,
                None,
                None,
                Some(200),
                None,
            )
            .unwrap();
        let id = out
            .split_whitespace()
            .nth(1)
            .expect("session id")
            .to_string();

        let mgr_writer = mgr.clone();
        let id_writer = id.clone();
        let writer_handle = thread::spawn(move || {
            let big = "x".repeat(128 * 1024);
            mgr_writer.write(&id_writer, &big)
        });

        thread::sleep(Duration::from_millis(120));
        let t0 = Instant::now();
        let killed = mgr.kill(&id).unwrap();
        assert!(killed.contains("killed"));
        assert!(
            t0.elapsed() < Duration::from_secs(3),
            "kill took too long ({:?})",
            t0.elapsed()
        );
        let write_res = writer_handle.join().unwrap();
        assert!(write_res.is_err(), "expected blocked write to fail once killed");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn session_start_runs_the_process_under_the_kernel_sandbox() {
        /// Removes the folder when the check ends, including when an assertion fails.
        struct RemoveOnDrop(PathBuf);
        impl Drop for RemoveOnDrop {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        // A space in the folder's name: a temporary directory can have one too.
        let base = std::env::temp_dir().join(format!("alses_{} with spaces", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let _cleanup = RemoveOnDrop(base.clone());
        let allowed = base.join("allowed");
        let home = base.join("home");
        std::fs::create_dir_all(&allowed).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        let outside = home.join("escape.txt");
        let sandbox = crate::sandbox::SandboxConfig {
            enabled: true,
            read_only: false,
            guard_sensitive_paths: true,
            allowed_roots: vec![allowed.clone()],
            home_dir: home.clone(),
            app_support_dir: base.join("as"),
        };
        let mgr = SessionManager::new();
        // The session starts in `allowed`, so the file is named relative to it and no path
        // goes into the command text, where a space would split it.
        let cmd = "sh -c 'echo x > ../home/escape.txt; echo finished'";
        let cwd = allowed.to_string_lossy().into_owned();
        let start = |sandbox: Option<&crate::sandbox::SandboxConfig>| {
            let out = mgr
                .start_with_root_opts(cmd, Some(&cwd), None, Some("finished"), Some(5_000), sandbox)
                .unwrap();
            let id = out.split_whitespace().nth(1).unwrap().to_string();
            format!("{out}{}", mgr.kill(&id).unwrap())
        };

        // With the sandbox `run` uses, the session cannot write outside the workspace fence.
        let fenced = start(Some(&sandbox));
        assert!(fenced.contains("Operation not permitted"), "{fenced}");
        assert!(fenced.contains("finished"), "{fenced}");
        assert!(!outside.exists());
    }
}
