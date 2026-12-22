#![cfg(unix)]

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
#[cfg(target_os = "macos")]
use std::ffi::{CStr, CString};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::hash::{Hash, Hasher};
use std::io::Read;
#[cfg(target_os = "macos")]
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::FromRawFd;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug)]
struct ProcessGroupState {
    pgid: libc::pid_t,
    active: AtomicBool,
}

#[derive(Debug)]
struct ProcessState {
    child: Mutex<Option<Child>>,
    exit_code: Mutex<Option<i32>>,
    done: Condvar,
}

#[derive(Debug)]
struct EventState {
    signaled: Mutex<bool>,
    cvar: Condvar,
}

#[derive(Debug)]
enum UnixHandleInner {
    Fd(i32),
    ProcessGroup(Arc<ProcessGroupState>),
    Process(Arc<ProcessState>),
    Event(Arc<EventState>),
}

/// Cross-platform handle wrapper for Unix file descriptors, process groups, child processes, and events.
#[derive(Debug)]
pub struct OwnedHandle(UnixHandleInner);

impl OwnedHandle {
    #[allow(dead_code)]
    pub fn is_valid(&self) -> bool {
        match &self.0 {
            UnixHandleInner::Fd(fd) => *fd >= 0,
            UnixHandleInner::ProcessGroup(pg) => pg.pgid > 0,
            UnixHandleInner::Process(_) | UnixHandleInner::Event(_) => true,
        }
    }

    fn as_fd(&self) -> Option<i32> {
        match &self.0 {
            UnixHandleInner::Fd(fd) if *fd >= 0 => Some(*fd),
            _ => None,
        }
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        match &self.0 {
            UnixHandleInner::Fd(fd) => {
                if *fd >= 0 {
                    unsafe {
                        libc::close(*fd);
                    }
                }
            }
            UnixHandleInner::ProcessGroup(pg) => {
                if pg.active.swap(false, Ordering::AcqRel) && pg.pgid > 0 {
                    unsafe {
                        libc::kill(-pg.pgid, libc::SIGKILL);
                    }
                }
            }
            UnixHandleInner::Process(_) | UnixHandleInner::Event(_) => {}
        }
    }
}

/// Creates a manual-reset synchronization event.
pub fn create_manual_reset_event() -> Result<OwnedHandle, String> {
    Ok(OwnedHandle(UnixHandleInner::Event(Arc::new(EventState {
        signaled: Mutex::new(false),
        cvar: Condvar::new(),
    }))))
}

/// Signals a manual-reset event, waking any waiters.
pub fn signal_event(handle: &OwnedHandle) {
    if let UnixHandleInner::Event(ev) = &handle.0 {
        if let Ok(mut guard) = ev.signaled.lock() {
            *guard = true;
            ev.cvar.notify_all();
        }
    }
}

fn is_event_signaled(handle: Option<&OwnedHandle>) -> bool {
    let Some(h) = handle else {
        return false;
    };
    if let UnixHandleInner::Event(ev) = &h.0 {
        return ev.signaled.lock().map(|g| *g).unwrap_or(false);
    }
    false
}

/// Live isolated process + process group + pipe handles.
pub struct SpawnedProcess {
    pub job: OwnedHandle,
    pub process: OwnedHandle,
    pub pid: u32,
    pub stdin_write: Option<OwnedHandle>,
    pub stdout_read: Option<OwnedHandle>,
    pub stderr_read: Option<OwnedHandle>,
}

/// Result from `run_external`.
pub struct ExternalResult {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub exit_code: i32,
    pub reaped_helpers: usize,
    pub timed_out: bool,
}

/// Optional macOS Seatbelt sandbox and extra environment overrides for `run_external_with_options`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RunExternalOptions<'a> {
    pub sandbox: Option<&'a crate::sandbox::SandboxConfig>,
    pub extra_env: &'a [(String, String)],
}

type PathCacheMap = HashMap<(u64, String), PathBuf>;

static PATH_CACHE: OnceLock<Mutex<PathCacheMap>> = OnceLock::new();
static ENV_CACHE: OnceLock<HashMap<OsString, OsString>> = OnceLock::new();

/// Returns a cached snapshot of the process environment.
pub fn cached_process_env() -> HashMap<OsString, OsString> {
    ENV_CACHE
        .get_or_init(|| std::env::vars_os().collect())
        .clone()
}

fn hash_os_str(s: &OsStr) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    meta.is_file() && (meta.permissions().mode() & 0o111 != 0)
}

/// Resolves an external executable name (respecting `PATH` and `cwd`) with caching.
pub fn resolve_executable(
    cmd_name: &OsStr,
    cwd: &Path,
    env: &HashMap<OsString, OsString>,
) -> Result<PathBuf, String> {
    let raw = cmd_name.to_string_lossy();
    if raw.is_empty() {
        return Err("command not found".to_string());
    }
    if raw.contains('/') {
        let p = Path::new(cmd_name);
        let candidate = if p.is_absolute() {
            p.to_path_buf()
        } else {
            cwd.join(p)
        };
        if is_executable_file(&candidate) {
            return Ok(candidate);
        }
        return Err(format!("{}: command not found", raw));
    }

    let path_var = env.get(OsStr::new("PATH")).map(|v| v.as_os_str());
    let path_hash = path_var.map(hash_os_str).unwrap_or(0);
    let cache_key = (path_hash, raw.into_owned());

    let cache = PATH_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(cached) = guard.get(&cache_key) {
            if is_executable_file(cached) {
                return Ok(cached.clone());
            }
        }
    }

    if let Some(path_os) = path_var {
        for dir in std::env::split_paths(path_os) {
            if dir.as_os_str().is_empty() {
                continue;
            }
            let candidate = dir.join(cmd_name);
            if is_executable_file(&candidate) {
                if let Ok(mut guard) = cache.lock() {
                    if guard.len() > 1024 {
                        guard.clear();
                    }
                    guard.insert(cache_key, candidate.clone());
                }
                return Ok(candidate);
            }
        }
    }

    Err(format!("{}: command not found", cmd_name.to_string_lossy()))
}

fn create_cloexec_pipe() -> Result<(i32, i32), String> {
    let mut fds = [-1i32; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(format!(
            "pipe() failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    for fd in fds {
        if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
            let err = std::io::Error::last_os_error();
            unsafe {
                libc::close(fds[0]);
                libc::close(fds[1]);
            }
            return Err(format!("fcntl(FD_CLOEXEC) failed: {err}"));
        }
    }
    Ok((fds[0], fds[1]))
}

/// Spawns `program` with `args` in its own process group (`setpgid(0, 0)`) and isolated pipes.
pub fn spawn_isolated(
    program: &Path,
    args: &[OsString],
    cwd: &Path,
    env: &HashMap<OsString, OsString>,
) -> Result<SpawnedProcess, String> {
    let (stdin_r, stdin_w) = create_cloexec_pipe()?;
    let (stdout_r, stdout_w) = match create_cloexec_pipe() {
        Ok(pair) => pair,
        Err(e) => {
            unsafe {
                libc::close(stdin_r);
                libc::close(stdin_w);
            }
            return Err(e);
        }
    };
    let (stderr_r, stderr_w) = match create_cloexec_pipe() {
        Ok(pair) => pair,
        Err(e) => {
            unsafe {
                libc::close(stdin_r);
                libc::close(stdin_w);
                libc::close(stdout_r);
                libc::close(stdout_w);
            }
            return Err(e);
        }
    };

    let stdin_file = unsafe { File::from_raw_fd(stdin_r) };
    let stdout_file = unsafe { File::from_raw_fd(stdout_w) };
    let stderr_file = unsafe { File::from_raw_fd(stderr_w) };

    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .env_clear()
        .envs(env)
        // Set last so neither the inherited environment nor a command-level assignment
        // can strip it: every process started for a command is a supervised child.
        .env(crate::policy::CHILD_ENV_VAR, "1")
        .stdin(Stdio::from(stdin_file))
        .stdout(Stdio::from(stdout_file))
        .stderr(Stdio::from(stderr_file));

    unsafe {
        cmd.pre_exec(|| {
            if libc::setpgid(0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            unsafe {
                libc::close(stdin_w);
                libc::close(stdout_r);
                libc::close(stderr_r);
            }
            return Err(format!("failed to spawn {}: {e}", program.display()));
        }
    };

    let pid = child.id();
    let pgid = pid as libc::pid_t;
    let pg_state = Arc::new(ProcessGroupState {
        pgid,
        active: AtomicBool::new(true),
    });
    let proc_state = Arc::new(ProcessState {
        child: Mutex::new(Some(child)),
        exit_code: Mutex::new(None),
        done: Condvar::new(),
    });

    Ok(SpawnedProcess {
        job: OwnedHandle(UnixHandleInner::ProcessGroup(pg_state)),
        process: OwnedHandle(UnixHandleInner::Process(proc_state)),
        pid,
        stdin_write: Some(OwnedHandle(UnixHandleInner::Fd(stdin_w))),
        stdout_read: Some(OwnedHandle(UnixHandleInner::Fd(stdout_r))),
        stderr_read: Some(OwnedHandle(UnixHandleInner::Fd(stderr_r))),
    })
}

/// The shell process `spawn_cmd_raw` starts for `command`.
fn raw_shell_launch(command: &str) -> Result<(PathBuf, Vec<OsString>), String> {
    if command.contains('\0') {
        return Err("raw command contains unsupported NUL byte".to_string());
    }
    Ok((
        PathBuf::from("/bin/sh"),
        vec![OsString::from("-c"), OsString::from(command)],
    ))
}

/// Spawns `/bin/sh -c <command>` inside an isolated process group (for interactive sessions).
pub fn spawn_cmd_raw(
    command: &str,
    cwd: &Path,
    env: &HashMap<OsString, OsString>,
) -> Result<SpawnedProcess, String> {
    let (program, args) = raw_shell_launch(command)?;
    spawn_isolated(&program, &args, cwd, env)
}

/// Like `spawn_cmd_raw`, with the shell wrapped by the macOS Seatbelt `sandbox` when given.
pub fn spawn_cmd_raw_sandboxed(
    command: &str,
    cwd: &Path,
    env: &HashMap<OsString, OsString>,
    sandbox: Option<&crate::sandbox::SandboxConfig>,
) -> Result<SpawnedProcess, String> {
    let wrapped = sandbox.and_then(|cfg| {
        raw_shell_launch(command)
            .ok()
            .and_then(|(program, args)| crate::sandbox::wrap_for_sandbox_os(&program, &args, cfg))
    });
    match wrapped {
        Some((program, args)) => spawn_isolated(&program, &args, cwd, env),
        None => spawn_cmd_raw(command, cwd, env),
    }
}

/// Reads a single chunk from a pipe handle (0 = EOF/error).
pub fn read_handle_chunk(handle: &OwnedHandle, buf: &mut [u8]) -> usize {
    let Some(fd) = handle.as_fd() else {
        return 0;
    };
    loop {
        let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        if n > 0 {
            return n as usize;
        }
        if n == 0 {
            return 0;
        }
        let err = std::io::Error::last_os_error();
        if err.kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        return 0;
    }
}

/// Reads all bytes from a pipe handle until EOF or error.
pub fn read_pipe_to_end(handle: OwnedHandle) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let n = read_handle_chunk(&handle, &mut buf);
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    out
}

/// Writes all bytes to a pipe handle.
pub fn write_all_handle(handle: &OwnedHandle, mut data: &[u8]) -> Result<(), String> {
    let Some(fd) = handle.as_fd() else {
        return Err("invalid pipe handle".to_string());
    };
    while !data.is_empty() {
        let n = unsafe { libc::write(fd, data.as_ptr() as *const libc::c_void, data.len()) };
        if n > 0 {
            data = &data[n as usize..];
            continue;
        }
        if n == 0 {
            return Err("write returned 0 bytes".to_string());
        }
        let err = std::io::Error::last_os_error();
        if err.kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        return Err(format!("write failed: {err}"));
    }
    Ok(())
}

/// Runs an external program with isolated pipes, deadline/abort enforcement,
/// and the 150ms anti-hang orphan-pipe watchdog.
#[allow(clippy::too_many_arguments)]
pub fn run_external<R: Read + Send + 'static>(
    program: &Path,
    args: &[OsString],
    cwd: &Path,
    env: &HashMap<OsString, OsString>,
    stdin_reader: Option<R>,
    deadline: Option<Instant>,
    abort_flag: &AtomicBool,
    abort_event: Option<&OwnedHandle>,
) -> Result<ExternalResult, String> {
    run_external_with_options(
        program,
        args,
        cwd,
        env,
        stdin_reader,
        deadline,
        abort_flag,
        abort_event,
        RunExternalOptions::default(),
    )
}

/// Runs an external program with optional macOS Seatbelt sandboxing, injected
/// extra environment variables (e.g. Keychain ghost secrets), isolated pipes,
/// deadline/abort enforcement, and the 150ms anti-hang orphan-pipe watchdog.
#[allow(clippy::too_many_arguments)]
pub fn run_external_with_options<R: Read + Send + 'static>(
    program: &Path,
    args: &[OsString],
    cwd: &Path,
    env: &HashMap<OsString, OsString>,
    stdin_reader: Option<R>,
    deadline: Option<Instant>,
    abort_flag: &AtomicBool,
    abort_event: Option<&OwnedHandle>,
    options: RunExternalOptions<'_>,
) -> Result<ExternalResult, String> {
    if abort_flag.load(Ordering::Relaxed)
        || is_event_signaled(abort_event)
        || deadline.is_some_and(|dl| Instant::now() >= dl)
    {
        return Ok(ExternalResult {
            stdout: Vec::new(),
            stderr: Vec::new(),
            exit_code: 124,
            reaped_helpers: 0,
            timed_out: true,
        });
    }

    let wrapped = options
        .sandbox
        .and_then(|cfg| crate::sandbox::wrap_for_sandbox_os(program, args, cfg));
    let (effective_program, effective_args): (&Path, &[OsString]) = match wrapped.as_ref() {
        Some((sb_prog, sb_args)) => (sb_prog.as_path(), sb_args.as_slice()),
        None => (program, args),
    };

    let merged_env = if options.extra_env.is_empty() {
        None
    } else {
        let mut cloned = env.clone();
        for (k, v) in options.extra_env {
            cloned.insert(OsString::from(k), OsString::from(v));
        }
        Some(cloned)
    };
    let effective_env = merged_env.as_ref().unwrap_or(env);

    let mut spawned = spawn_isolated(effective_program, effective_args, cwd, effective_env)?;
    let eof_state = Arc::new((Mutex::new((false, false)), Condvar::new()));

    let stdout_handle = spawned.stdout_read.take().expect("stdout_read");
    let stderr_handle = spawned.stderr_read.take().expect("stderr_read");
    let stdin_handle = spawned.stdin_write.take().expect("stdin_write");

    let eof_out = eof_state.clone();
    let stdout_thread = thread::spawn(move || {
        let data = read_pipe_to_end(stdout_handle);
        let (lock, cvar) = &*eof_out;
        if let Ok(mut guard) = lock.lock() {
            guard.0 = true;
            cvar.notify_all();
        }
        data
    });

    let eof_err = eof_state.clone();
    let stderr_thread = thread::spawn(move || {
        let data = read_pipe_to_end(stderr_handle);
        let (lock, cvar) = &*eof_err;
        if let Ok(mut guard) = lock.lock() {
            guard.1 = true;
            cvar.notify_all();
        }
        data
    });

    let stdin_thread = match stdin_reader {
        Some(mut reader) => Some(thread::spawn(move || {
            let mut buf = [0u8; 16 * 1024];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if write_all_handle(&stdin_handle, &buf[..n]).is_err() {
                            break;
                        }
                    }
                }
            }
            drop(stdin_handle);
        })),
        None => {
            drop(stdin_handle);
            None
        }
    };

    let proc_state = match &spawned.process.0 {
        UnixHandleInner::Process(st) => st.clone(),
        _ => unreachable!(),
    };
    let waiter_state = proc_state.clone();
    let waiter_thread = thread::spawn(move || {
        wait_process_state(&waiter_state);
    });

    let mut timed_out = false;
    while let Ok(guard) = proc_state.exit_code.lock() {
        if guard.is_some() {
            break;
        }
        if abort_flag.load(Ordering::Relaxed)
            || is_event_signaled(abort_event)
            || deadline.is_some_and(|dl| Instant::now() >= dl)
        {
            timed_out = true;
            break;
        }
        let slice = match deadline {
            Some(dl) => dl
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(10)),
            None => Duration::from_millis(10),
        };
        let _ = proc_state.done.wait_timeout(guard, slice);
    }

    if timed_out {
        terminate_job(&spawned.job, 1);
        let _ = waiter_thread.join();
        let stdout = stdout_thread.join().unwrap_or_default();
        let stderr = stderr_thread.join().unwrap_or_default();
        if let Some(t) = stdin_thread {
            let _ = t.join();
        }
        return Ok(ExternalResult {
            stdout,
            stderr,
            exit_code: 124,
            reaped_helpers: 0,
            timed_out: true,
        });
    }

    let _ = waiter_thread.join();
    let exit_code = proc_state
        .exit_code
        .lock()
        .ok()
        .and_then(|g| *g)
        .unwrap_or(1);

    // Wait up to 150ms for stdout/stderr EOF in case a background helper inherited the pipe.
    let eof_deadline = Instant::now() + Duration::from_millis(150);
    {
        let (lock, cvar) = &*eof_state;
        if let Ok(mut guard) = lock.lock() {
            while !(guard.0 && guard.1) {
                let now = Instant::now();
                if now >= eof_deadline {
                    break;
                }
                let (next_guard, _) = cvar
                    .wait_timeout(guard, eof_deadline.saturating_duration_since(now))
                    .unwrap_or_else(|e| e.into_inner());
                guard = next_guard;
            }
        }
    }

    let mut reaped_helpers = 0usize;
    let both_eof = eof_state
        .0
        .lock()
        .map(|g| g.0 && g.1)
        .unwrap_or(true);
    if !both_eof {
        if let UnixHandleInner::ProcessGroup(pg) = &spawned.job.0 {
            if pg.active.load(Ordering::Acquire)
                && pg.pgid > 0
                && unsafe { libc::kill(-pg.pgid, 0) } == 0
            {
                reaped_helpers = 1;
            }
        }
        terminate_job(&spawned.job, 1);
    } else if let UnixHandleInner::ProcessGroup(pg) = &spawned.job.0 {
        pg.active.store(false, Ordering::Release);
    }

    let stdout = stdout_thread.join().unwrap_or_default();
    let stderr = stderr_thread.join().unwrap_or_default();
    if let Some(t) = stdin_thread {
        let _ = t.join();
    }

    Ok(ExternalResult {
        stdout,
        stderr,
        exit_code,
        reaped_helpers,
        timed_out: false,
    })
}

/// Inspects the Unix filesystem hosting `path` (mount point, fs type, is_apfs).
pub fn inspect_volume(path: &Path) -> Option<(String, String, bool)> {
    #[cfg(target_os = "macos")]
    {
        let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statfs(c_path.as_ptr(), &mut stat) } != 0 {
            return None;
        }
        let mount_point = unsafe { CStr::from_ptr(stat.f_mntonname.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        let fs_type = unsafe { CStr::from_ptr(stat.f_fstypename.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        let is_apfs = fs_type.eq_ignore_ascii_case("apfs");
        Some((mount_point, fs_type, is_apfs))
    }
    #[cfg(not(target_os = "macos"))]
    {
        // Linux `statfs` does not carry the mount name the way macOS does.
        Some((path.display().to_string(), "unknown".to_string(), false))
    }
}

/// Terminates a running process group immediately (used by `session.rs` and timeout paths).
pub fn terminate_job(job: &OwnedHandle, _exit_code: u32) {
    if let UnixHandleInner::ProcessGroup(pg) = &job.0 {
        if pg.active.swap(false, Ordering::AcqRel) && pg.pgid > 0 {
            unsafe {
                libc::kill(-pg.pgid, libc::SIGKILL);
            }
        }
    }
}

fn wait_process_state(state: &ProcessState) -> i32 {
    if let Ok(guard) = state.exit_code.lock() {
        if let Some(code) = *guard {
            return code;
        }
    }
    let child_opt = state.child.lock().ok().and_then(|mut g| g.take());
    let code = match child_opt {
        Some(mut child) => match child.wait() {
            Ok(status) => status
                .code()
                .unwrap_or_else(|| status.signal().map(|s| 128 + s).unwrap_or(1)),
            Err(_) => 1,
        },
        None => state
            .exit_code
            .lock()
            .ok()
            .and_then(|g| *g)
            .unwrap_or(1),
    };
    if let Ok(mut guard) = state.exit_code.lock() {
        if guard.is_none() {
            *guard = Some(code);
        }
        state.done.notify_all();
    }
    code
}

/// Waits indefinitely on a process handle and returns its exit code (used by `session.rs`).
pub fn wait_process_exit(process: &OwnedHandle) -> i32 {
    match &process.0 {
        UnixHandleInner::Process(state) => wait_process_state(state),
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_executable_finds_sh_and_rejects_missing() {
        let env = cached_process_env();
        let cwd = std::env::current_dir().unwrap();
        let sh = resolve_executable(OsStr::new("sh"), &cwd, &env).unwrap();
        assert!(sh.is_file());
        let err = resolve_executable(OsStr::new("definitely_missing_binary_xyz_123"), &cwd, &env);
        assert!(err.is_err());
    }

    #[test]
    fn run_external_captures_stdout_stderr_and_stdin() {
        let env = cached_process_env();
        let cwd = std::env::current_dir().unwrap();
        let abort = AtomicBool::new(false);
        let input = std::io::Cursor::new(b"hello_pipe\n".to_vec());
        let res = run_external(
            Path::new("/bin/sh"),
            &[
                OsString::from("-c"),
                OsString::from("cat; echo err_line >&2; exit 7"),
            ],
            &cwd,
            &env,
            Some(input),
            Some(Instant::now() + Duration::from_secs(5)),
            &abort,
            None,
        )
        .unwrap();
        assert_eq!(res.exit_code, 7);
        assert!(!res.timed_out);
        assert_eq!(String::from_utf8_lossy(&res.stdout), "hello_pipe\n");
        assert_eq!(String::from_utf8_lossy(&res.stderr), "err_line\n");
    }

    #[test]
    fn run_external_enforces_timeout() {
        let env = cached_process_env();
        let cwd = std::env::current_dir().unwrap();
        let abort = AtomicBool::new(false);
        let res = run_external::<std::io::Empty>(
            Path::new("/bin/sh"),
            &[OsString::from("-c"), OsString::from("sleep 5")],
            &cwd,
            &env,
            None,
            Some(Instant::now() + Duration::from_millis(80)),
            &abort,
            None,
        )
        .unwrap();
        assert!(res.timed_out);
        assert_eq!(res.exit_code, 124);
    }

    #[test]
    fn run_external_reaps_orphan_pipe_holder() {
        let env = cached_process_env();
        let cwd = std::env::current_dir().unwrap();
        let abort = AtomicBool::new(false);
        let start = Instant::now();
        let res = run_external::<std::io::Empty>(
            Path::new("/bin/sh"),
            &[
                OsString::from("-c"),
                OsString::from("sleep 10 & echo done"),
            ],
            &cwd,
            &env,
            None,
            Some(Instant::now() + Duration::from_secs(5)),
            &abort,
            None,
        )
        .unwrap();
        assert!(!res.timed_out);
        assert_eq!(res.exit_code, 0);
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(String::from_utf8_lossy(&res.stdout).trim(), "done");
    }

    #[test]
    fn inspect_volume_reports_apfs_on_macos() {
        let cwd = std::env::current_dir().unwrap();
        let info = inspect_volume(&cwd);
        assert!(info.is_some());
        let (mount, fs_name, _) = info.unwrap();
        assert!(!mount.is_empty());
        assert!(!fs_name.is_empty());
    }

    #[test]
    fn run_external_with_options_injects_extra_env() {
        let env = cached_process_env();
        let cwd = std::env::current_dir().unwrap();
        let abort = AtomicBool::new(false);
        let extra = [(
            "AIRLOCK_GHOST_TEST_TOKEN".to_string(),
            "ghost_secret_value_42".to_string(),
        )];
        let res = run_external_with_options::<std::io::Empty>(
            Path::new("/bin/sh"),
            &[
                OsString::from("-c"),
                OsString::from("printf '%s' \"$AIRLOCK_GHOST_TEST_TOKEN\""),
            ],
            &cwd,
            &env,
            None,
            Some(Instant::now() + Duration::from_secs(5)),
            &abort,
            None,
            RunExternalOptions {
                sandbox: None,
                extra_env: &extra,
            },
        )
        .unwrap();
        assert_eq!(res.exit_code, 0);
        assert_eq!(String::from_utf8_lossy(&res.stdout), "ghost_secret_value_42");
        assert!(std::env::var("AIRLOCK_GHOST_TEST_TOKEN").is_err());
    }

    #[test]
    fn spawned_children_always_carry_the_supervised_child_marker() {
        let cwd = std::env::current_dir().unwrap();
        // Not even an empty marker in the inherited environment survives the spawn.
        let mut env = cached_process_env();
        env.insert(
            OsString::from(crate::policy::CHILD_ENV_VAR),
            OsString::from(""),
        );
        let mut spawned =
            spawn_cmd_raw_sandboxed("printf '%s' \"$AIRLOCK_CHILD\"", &cwd, &env, None).unwrap();
        let stdout = read_pipe_to_end(spawned.stdout_read.take().unwrap());
        assert_eq!(String::from_utf8_lossy(&stdout), "1");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn run_external_with_options_enforces_seatbelt_sandbox() {
        let base = std::env::temp_dir().join(format!(
            "airlock_runner_sandbox_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let allowed = base.join("allowed");
        let outside = base.join("outside");
        let app_support = base.join("app_support");
        std::fs::create_dir_all(&allowed).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(&app_support).unwrap();

        let sb = crate::sandbox::SandboxConfig {
            enabled: true,
            read_only: false,
            guard_sensitive_paths: true,
            allowed_roots: vec![allowed.clone()],
            home_dir: base.clone(),
            app_support_dir: app_support,
        };

        let env = cached_process_env();
        let abort = AtomicBool::new(false);

        let blocked_file = outside.join("nope.txt");
        let blocked_res = run_external_with_options::<std::io::Empty>(
            Path::new("/bin/sh"),
            &[
                OsString::from("-c"),
                OsString::from("printf x > \"$1\""),
                OsString::from("_"),
                blocked_file.as_os_str().to_os_string(),
            ],
            &allowed,
            &env,
            None,
            Some(Instant::now() + Duration::from_secs(5)),
            &abort,
            None,
            RunExternalOptions {
                sandbox: Some(&sb),
                extra_env: &[],
            },
        )
        .unwrap();
        assert_ne!(blocked_res.exit_code, 0);
        assert!(
            String::from_utf8_lossy(&blocked_res.stderr).contains("Operation not permitted"),
            "expected Operation not permitted, got: {}",
            String::from_utf8_lossy(&blocked_res.stderr)
        );
        assert!(!blocked_file.exists());

        let ok_file = allowed.join("ok.txt");
        let ok_res = run_external_with_options::<std::io::Empty>(
            Path::new("/bin/sh"),
            &[
                OsString::from("-c"),
                OsString::from("printf ok > \"$1\""),
                OsString::from("_"),
                ok_file.as_os_str().to_os_string(),
            ],
            &allowed,
            &env,
            None,
            Some(Instant::now() + Duration::from_secs(5)),
            &abort,
            None,
            RunExternalOptions {
                sandbox: Some(&sb),
                extra_env: &[],
            },
        )
        .unwrap();
        assert_eq!(
            ok_res.exit_code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&ok_res.stderr)
        );
        assert_eq!(std::fs::read_to_string(ok_file).unwrap(), "ok");

        let _ = std::fs::remove_dir_all(base);
    }
}
