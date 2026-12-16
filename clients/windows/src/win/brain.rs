//! Windows brain process manager: Job Object kill-on-close, `CREATE_NO_WINDOW`,
//! loopback startup polling, stdin exit-with-app pipe, Credential Manager env
//! injection (`KNOWN_KEY_NAMES` only), and redacted rotating `brain.log`.

use std::io::{BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use freefall_client_core::brain::{
    LogRotator, MAX_LOG_LINE_BYTES, PythonLaunch, RestartAction, RestartPolicy, STARTUP_TIMEOUT, append_audio_args,
    brain_spec, discover_python, explain_startup_failure, loopback_host_port, provider_by_name, read_bounded_line,
};
use freefall_client_core::secrets::{KNOWN_KEY_NAMES, KeyStore, SecretValue, child_environment, redact, zero_string};
use freefall_client_core::ui::{
    KeyTestOutcome, classify_key_test_output, default_model_for_provider, parse_catalog_models_json,
    parse_ollama_tags_json, provider_needs_key,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
};

use crate::win::storage;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const PORT_POLL_INTERVAL: Duration = Duration::from_millis(200);
const TCP_PROBE_TIMEOUT: Duration = Duration::from_millis(250);

/// Win32 Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
/// Dropping this handle (or crashing/being killed via Task Manager) causes
/// Windows to terminate every process assigned to the job and its descendants.
pub struct JobObject(HANDLE);

// SAFETY: a Win32 job HANDLE may be held, assigned, and closed across threads.
unsafe impl Send for JobObject {}
unsafe impl Sync for JobObject {}

impl JobObject {
    pub fn kill_on_close() -> Result<Self, String> {
        // SAFETY: anonymous job object, handle closed in Drop.
        let handle = unsafe { CreateJobObjectW(None, None) }.map_err(|e| format!("CreateJobObjectW: {e}"))?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: valid job handle and initialized info struct of matching size.
        let res = unsafe {
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if let Err(e) = res {
            // SAFETY: valid handle owned here.
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err(format!("SetInformationJobObject: {e}"));
        }
        Ok(JobObject(handle))
    }

    pub fn assign(&self, child: &Child) -> Result<(), String> {
        let proc_handle = HANDLE(child.as_raw_handle());
        // SAFETY: both job and child handles are valid for this call.
        unsafe { AssignProcessToJobObject(self.0, proc_handle) }.map_err(|e| format!("AssignProcessToJobObject: {e}"))
    }
}

impl Drop for JobObject {
    fn drop(&mut self) {
        // SAFETY: valid handle owned exclusively by JobObject.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// True when something accepts TCP connections on `host:port` (loopback only).
pub fn is_port_listening(host: &str, port: u16) -> bool {
    let ip = if host == "::1" {
        std::net::IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)
    } else {
        std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
    };
    let addr = SocketAddr::new(ip, port);
    TcpStream::connect_timeout(&addr, TCP_PROBE_TIMEOUT).is_ok()
}

/// Return `%LOCALAPPDATA%\WindowsFall\logs\brain.log` after hardening its dir DACL.
pub fn default_log_path() -> Result<PathBuf, String> {
    let dir = storage::data_dir()?.join("logs");
    storage::ensure_private_dir(&dir)?;
    Ok(dir.join("brain.log"))
}

/// Write a redacted startup or crash message to `%LOCALAPPDATA%\WindowsFall\brain.log`
/// (creating the protected user-only directory if needed) and return that path.
pub fn write_startup_error_to(path: &std::path::Path, msg: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        storage::ensure_private_dir(parent)?;
    }
    let rot = LogRotator::new(path.to_path_buf());
    rot.write_line(msg, &[], SystemTime::now())
}

pub fn write_startup_error(msg: &str) -> Option<PathBuf> {
    let dir = storage::data_dir().ok()?;
    let path = dir.join("brain.log");
    let _ = write_startup_error_to(&path, msg);
    Some(path)
}

/// Fail fast before opening hooks/tray when neither bundled Python nor `.venv` exists.
pub fn check_python_present(brain_url: &str, provider: &str, model: &str) -> Result<PythonLaunch, String> {
    let (host, port) = loopback_host_port(brain_url)?;
    let spec = brain_spec(provider, model);
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    discover_python(&exe_dir, &cwd, &host, port, &spec, &|p| p.exists())
}

/// Configuration for launching and supervising the local Python brain.
#[derive(Debug, Clone)]
pub struct BrainConfig {
    pub brain_url: String,
    pub provider: String,
    pub model: String,
    pub stt: String,
    pub stt_language: String,
    pub models_dir: Option<PathBuf>,
    pub startup_timeout: Duration,
    pub log_path: PathBuf,
}

impl BrainConfig {
    pub fn new(brain_url: String, provider: String, model: String) -> Result<Self, String> {
        let models_dir = storage::data_dir().ok().map(|d| d.join("models"));
        Ok(BrainConfig {
            brain_url,
            provider,
            model,
            stt: String::new(),
            stt_language: String::new(),
            models_dir,
            startup_timeout: STARTUP_TIMEOUT,
            log_path: default_log_path()?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartOutcome {
    Started { pid: u32, port: u16 },
    ExternalAlreadyRunning { host: String, port: u16 },
    Stopped,
}

struct RunningChild {
    child: Child,
    stdin: Option<ChildStdin>,
    _job: JobObject,
    readers: Vec<JoinHandle<()>>,
    secret_list: Arc<Mutex<Vec<String>>>,
}

impl RunningChild {
    fn pid(&self) -> u32 {
        self.child.id()
    }

    fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn shutdown(&mut self) {
        // Closing stdin triggers Python's exit_with_app(); kill() also stops
        // suspended or hung processes immediately.
        drop(self.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
        for h in self.readers.drain(..) {
            let _ = h.join();
        }
        if let Ok(mut list) = self.secret_list.lock() {
            for s in list.iter_mut() {
                zero_string(s);
            }
            list.clear();
        }
    }
}

impl Drop for RunningChild {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Owns at most one local brain child process attached to a kill-on-close Job Object.
pub struct BrainManager {
    cfg: BrainConfig,
    rotator: Arc<LogRotator>,
    running: Option<RunningChild>,
}

impl BrainManager {
    pub fn new(cfg: BrainConfig) -> Self {
        let rotator = Arc::new(LogRotator::new(cfg.log_path.clone()));
        BrainManager {
            cfg,
            rotator,
            running: None,
        }
    }

    pub fn log_path(&self) -> &PathBuf {
        &self.cfg.log_path
    }

    pub fn child_pid(&self) -> Option<u32> {
        self.running.as_ref().map(RunningChild::pid)
    }

    pub fn is_child_alive(&mut self) -> bool {
        self.running.as_mut().is_some_and(RunningChild::is_alive)
    }

    /// Ensure a loopback brain answers. Never kills or sends keys to an
    /// already-running external process on the port.
    pub fn start_once(&mut self, store: &dyn KeyStore, stop_flag: &AtomicBool) -> Result<StartOutcome, String> {
        if stop_flag.load(Ordering::SeqCst) {
            return Ok(StartOutcome::Stopped);
        }
        let (host, port) = loopback_host_port(&self.cfg.brain_url)?;
        if is_port_listening(&host, port) {
            return Ok(StartOutcome::ExternalAlreadyRunning { host, port });
        }
        let spec = brain_spec(&self.cfg.provider, &self.cfg.model);
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let mut launch = discover_python(&exe_dir, &cwd, &host, port, &spec, &|p| p.exists())?;
        append_audio_args(&mut launch, &self.cfg.stt, &self.cfg.stt_language);
        self.spawn_and_wait(&launch, &host, port, store, stop_flag)
    }

    fn spawn_and_wait(
        &mut self,
        launch: &PythonLaunch,
        host: &str,
        port: u16,
        store: &dyn KeyStore,
        stop_flag: &AtomicBool,
    ) -> Result<StartOutcome, String> {
        let mut keys: Vec<(String, SecretValue)> = Vec::new();
        let mut secret_copies: Vec<String> = Vec::new();
        for name in KNOWN_KEY_NAMES {
            if let Some(val) = store.get(name)? {
                secret_copies.push(val.expose().to_string());
                keys.push(((*name).to_string(), val));
            }
        }
        let base_env: Vec<(String, String)> = std::env::vars().collect();
        let mut child_env = child_environment(&base_env, &keys);
        if let Some(ref dir) = self.cfg.models_dir {
            child_env.push(("FREEFALL_MODELS_DIR".into(), dir.to_string_lossy().into_owned()));
        }
        if !self.cfg.stt_language.trim().is_empty() {
            child_env.push((
                "FREEFALL_SPEECH_LANGUAGE".into(),
                self.cfg.stt_language.trim().to_string(),
            ));
        }
        drop(keys);

        let job = JobObject::kill_on_close()?;
        let mut cmd = Command::new(&launch.executable);
        cmd.args(&launch.args)
            .env_clear()
            .envs(child_env)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| format!("failed to start brain Python: {e}"))?;
        if let Err(e) = job.assign(&child) {
            let _ = child.kill();
            let _ = child.wait();
            for s in &mut secret_copies {
                zero_string(s);
            }
            return Err(e);
        }

        let secret_list = Arc::new(Mutex::new(secret_copies));
        let mut readers = Vec::new();
        if let Some(stdout) = child.stdout.take() {
            match spawn_log_reader(stdout, Arc::clone(&self.rotator), Arc::clone(&secret_list)) {
                Ok(h) => readers.push(h),
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(e);
                }
            }
        }
        if let Some(stderr) = child.stderr.take() {
            match spawn_log_reader(stderr, Arc::clone(&self.rotator), Arc::clone(&secret_list)) {
                Ok(h) => readers.push(h),
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    for h in readers {
                        let _ = h.join();
                    }
                    return Err(e);
                }
            }
        }
        let stdin = child.stdin.take();
        let pid = child.id();
        self.running = Some(RunningChild {
            child,
            stdin,
            _job: job,
            readers,
            secret_list,
        });

        let deadline = Instant::now() + self.cfg.startup_timeout;
        while Instant::now() < deadline {
            if stop_flag.load(Ordering::SeqCst) {
                self.stop();
                return Ok(StartOutcome::Stopped);
            }
            if is_port_listening(host, port) {
                return Ok(StartOutcome::Started { pid, port });
            }
            if !self.is_child_alive() {
                self.stop();
                let tail = self.rotator.tail(4000);
                return Err(explain_startup_failure(&tail, port, launch.bundled));
            }
            std::thread::sleep(PORT_POLL_INTERVAL);
        }
        self.stop();
        let tail = self.rotator.tail(4000);
        Err(explain_startup_failure(&tail, port, launch.bundled))
    }

    pub fn stop(&mut self) {
        if let Some(mut running) = self.running.take() {
            running.shutdown();
        }
    }
}

impl Drop for BrainManager {
    fn drop(&mut self) {
        self.stop();
    }
}

fn spawn_log_reader<R: std::io::Read + Send + 'static>(
    reader: R,
    rotator: Arc<LogRotator>,
    secret_list: Arc<Mutex<Vec<String>>>,
) -> Result<JoinHandle<()>, String> {
    std::thread::Builder::new()
        .name("windowsfall-brain-log".into())
        .spawn(move || {
            let mut br = BufReader::new(reader);
            while let Ok(Some(line)) = read_bounded_line(&mut br, MAX_LOG_LINE_BYTES) {
                let owned: Vec<String> = secret_list.lock().map(|v| v.clone()).unwrap_or_default();
                let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
                let _ = rotator.write_line(&line, &refs, SystemTime::now());
            }
        })
        .map_err(|e| format!("failed to spawn brain log reader: {e}"))
}

/// Runs `BrainManager` on a background thread with `RestartPolicy`, updating
/// the caller through `on_status`. Dropping stops the thread and kills the job.
pub struct BrainSupervisor {
    stop_flag: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl BrainSupervisor {
    pub fn start(
        cfg: BrainConfig,
        store: Arc<dyn KeyStore>,
        on_status: impl Fn(SupervisorStatus) + Send + 'static,
    ) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop_flag);
        let status_cb = Arc::new(Mutex::new(on_status));
        let status_bg = Arc::clone(&status_cb);
        fn emit_status<F: Fn(SupervisorStatus)>(cb: &Mutex<F>, st: SupervisorStatus) {
            if let Ok(f) = cb.lock() {
                f(st);
            }
        }
        let spawned = std::thread::Builder::new()
            .name("windowsfall-brain-sup".into())
            .spawn(move || {
                let mut mgr = BrainManager::new(cfg);
                let mut policy = RestartPolicy::default();
                loop {
                    if stop_bg.load(Ordering::SeqCst) {
                        mgr.stop();
                        return;
                    }
                    let started_at = Instant::now();
                    match mgr.start_once(store.as_ref(), &stop_bg) {
                        Ok(StartOutcome::Stopped) => return,
                        Ok(StartOutcome::ExternalAlreadyRunning { host, port }) => {
                            emit_status(
                                &status_bg,
                                SupervisorStatus::ExternalRunning(format!(
                                    "Port {port} on {host} is already in use; leaving it running"
                                )),
                            );
                            return;
                        }
                        Ok(StartOutcome::Started { pid, port }) => {
                            emit_status(&status_bg, SupervisorStatus::Running { pid, port });
                            while mgr.is_child_alive() {
                                if stop_bg.load(Ordering::SeqCst) {
                                    mgr.stop();
                                    return;
                                }
                                std::thread::sleep(Duration::from_secs(1));
                            }
                        }
                        Err(e) => {
                            let _ = mgr
                                .rotator
                                .write_line(&format!("brain start error: {e}"), &[], SystemTime::now());
                            emit_status(&status_bg, SupervisorStatus::Error(e));
                        }
                    }
                    if stop_bg.load(Ordering::SeqCst) {
                        mgr.stop();
                        return;
                    }
                    let jitter_unit = ((SystemTime::now()
                        .duration_since(SystemTime::UNIX_EPOCH)
                        .unwrap_or_default()
                        .subsec_nanos()
                        % 1000) as f64)
                        / 1000.0;
                    match policy.on_exit(started_at.elapsed(), jitter_unit) {
                        RestartAction::GiveUp(msg) => {
                            emit_status(&status_bg, SupervisorStatus::Error(msg));
                            return;
                        }
                        RestartAction::Wait(delay) => {
                            let deadline = Instant::now() + delay;
                            while Instant::now() < deadline {
                                if stop_bg.load(Ordering::SeqCst) {
                                    return;
                                }
                                let step = (deadline - Instant::now()).min(Duration::from_millis(250));
                                std::thread::sleep(step);
                            }
                        }
                    }
                }
            });
        let join = match spawned {
            Ok(j) => Some(j),
            Err(e) => {
                emit_status(
                    &status_cb,
                    SupervisorStatus::Error(format!("failed to spawn brain supervisor: {e}")),
                );
                None
            }
        };
        BrainSupervisor { stop_flag, join }
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for BrainSupervisor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupervisorStatus {
    Running { pid: u32, port: u16 },
    ExternalRunning(String),
    Error(String),
}

fn find_brain_python() -> Result<PathBuf, String> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    discover_python(&exe_dir, &cwd, "127.0.0.1", 8765, "fake:demo", &|p| p.exists()).map(|l| l.executable)
}

/// Run one tiny test request (`freefall doctor --ping --ping-spec <spec>`)
/// using either the unsaved key typed by the user or Credential Manager.
/// Keys travel solely via child environment variables and are redacted/zeroed.
pub fn test_provider_key(
    provider: &str,
    model: &str,
    store: &dyn KeyStore,
    unsaved_key: Option<&str>,
) -> KeyTestOutcome {
    if !provider_needs_key(provider) {
        return KeyTestOutcome::NotRequired("No API key needed for this option.");
    }
    let spec_info = provider_by_name(provider);
    let Some(key_env) = spec_info.key_env else {
        return KeyTestOutcome::NotRequired("No API key needed for this option.");
    };
    let effective_secret = match unsaved_key.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => match SecretValue::new(raw) {
            Ok(v) => Some(v),
            Err(e) => return KeyTestOutcome::Rejected(format!("Invalid key: {e}")),
        },
        None => match store.get(key_env) {
            Ok(v) => v,
            Err(e) => return KeyTestOutcome::Rejected(format!("Could not read Credential Manager: {e}")),
        },
    };
    let Some(secret_val) = effective_secret else {
        return KeyTestOutcome::Rejected("No API key entered or saved yet.".into());
    };

    let chosen_model = if model.trim().is_empty() {
        default_model_for_provider(provider).to_string()
    } else {
        model.trim().to_string()
    };
    let ping_spec = brain_spec(provider, &chosen_model);
    let python = match find_brain_python() {
        Ok(p) => p,
        Err(e) => return KeyTestOutcome::NetworkError(e),
    };

    let mut secret_copy = secret_val.expose().to_string();
    let base_env: Vec<(String, String)> = std::env::vars().collect();
    let keys = vec![(key_env.to_string(), secret_val)];
    let child_env = child_environment(&base_env, &keys);
    drop(keys);

    let out = Command::new(&python)
        .args([
            "-I",
            "-B",
            "-u",
            "-m",
            "freefall.cli",
            "doctor",
            "--ping",
            "--ping-spec",
            &ping_spec,
        ])
        .env_clear()
        .envs(child_env)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output();

    let result = match out {
        Ok(output) => {
            let stdout = redact(&String::from_utf8_lossy(&output.stdout), &[&secret_copy]);
            let stderr = redact(&String::from_utf8_lossy(&output.stderr), &[&secret_copy]);
            let ping_slice = stdout.find("Ping (").map_or(stdout.as_str(), |i| &stdout[i..]);
            let ok = output.status.success() && !ping_slice.contains("FAIL ");
            classify_key_test_output(ok, ping_slice, &stderr)
        }
        Err(e) => KeyTestOutcome::NetworkError(format!("Could not run key check: {e}")),
    };
    zero_string(&mut secret_copy);
    result
}

/// Fetch OpenRouter or Vercel vision+tool models via `freefall models --json`.
pub fn fetch_catalog_models(provider: &str, refresh: bool) -> Result<Vec<String>, String> {
    let spec = provider_by_name(provider);
    if spec.vendor != "openrouter" && spec.vendor != "vercel" {
        return Err(
            "Model list refresh applies to OpenRouter, Vercel, and Local Ollama. For this provider, type a model id directly."
                .into(),
        );
    }
    let python = find_brain_python()?;
    let mut args = vec![
        "-I".to_string(),
        "-B".into(),
        "-u".into(),
        "-m".into(),
        "freefall.cli".into(),
        "models".into(),
        "--provider".into(),
        spec.vendor.into(),
        "--vision".into(),
        "--tools".into(),
        "--json".into(),
    ];
    if refresh {
        args.push("--refresh".into());
    }
    let base_env: Vec<(String, String)> = std::env::vars().collect();
    let child_env = child_environment(&base_env, &[]);
    let output = Command::new(&python)
        .args(&args)
        .env_clear()
        .envs(child_env)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Could not query model catalog: {e}"))?;
    if !output.status.success() {
        let err = redact(&String::from_utf8_lossy(&output.stderr), &[]);
        return Err(format!("Model catalog error: {}", err.trim()));
    }
    parse_catalog_models_json(&String::from_utf8_lossy(&output.stdout))
}

/// Query locally installed Ollama models from `127.0.0.1:11434/api/tags` (read-only, loopback only).
pub fn query_ollama_models() -> Result<Vec<String>, String> {
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 11434);
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(600))
        .map_err(|_| "Ollama is not running on 127.0.0.1:11434.".to_string())?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
    stream
        .write_all(b"GET /api/tags HTTP/1.0\r\nHost: 127.0.0.1:11434\r\nConnection: close\r\n\r\n")
        .map_err(|e| format!("Ollama request error: {e}"))?;
    let mut raw = Vec::new();
    stream
        .take(256 * 1024)
        .read_to_end(&mut raw)
        .map_err(|e| format!("Ollama read error: {e}"))?;
    let text = String::from_utf8_lossy(&raw);
    let (head, body) = text
        .split_once("\r\n\r\n")
        .or_else(|| text.split_once("\n\n"))
        .ok_or_else(|| "Unexpected response from Ollama.".to_string())?;
    let status = head.lines().next().unwrap_or_default();
    if !status.contains(" 200 ") {
        return Err(format!("Ollama answered {status}"));
    }
    parse_ollama_tags_json(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::secrets::FakeKeyStore;
    use std::net::TcpListener;
    use std::sync::atomic::AtomicU64;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows::Win32::System::Threading::{OpenThread, ResumeThread, SuspendThread, THREAD_SUSPEND_RESUME};

    static LOG_SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_log(tag: &str) -> PathBuf {
        let id = LOG_SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!("windowsfall-brain-test-{tag}-{}-{id}", std::process::id()))
            .join("brain.log")
    }

    fn free_port() -> u16 {
        TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    fn suspend_or_resume_pid(pid: u32, suspend: bool) {
        // SAFETY: only called on the child PID spawned by this test process.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).expect("thread snapshot");
            let mut entry = THREADENTRY32 {
                dwSize: size_of::<THREADENTRY32>() as u32,
                ..Default::default()
            };
            if Thread32First(snap, &mut entry).is_ok() {
                loop {
                    if entry.th32OwnerProcessID == pid
                        && let Ok(th) = OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID)
                    {
                        if suspend {
                            let _ = SuspendThread(th);
                        } else {
                            let _ = ResumeThread(th);
                        }
                        let _ = CloseHandle(th);
                    }
                    if Thread32Next(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
    }

    #[test]
    fn missing_python_logs_redacted_error_to_file() {
        let dir = std::env::temp_dir().join(format!("windowsfall-errlog-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = dir.join("brain.log");
        let missing = discover_python(
            &dir.join("no-exe"),
            &dir.join("no-cwd"),
            "127.0.0.1",
            8765,
            "fake:demo",
            &|_| false,
        )
        .unwrap_err();
        write_startup_error_to(&log, &format!("{missing} key=sk-secret1234567890")).unwrap();
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("could not find its bundled Python brain"));
        assert!(!text.contains("sk-secret1234567890"));
        assert!(text.contains("[redacted]"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn port_already_in_use_returns_external_without_killing_it() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let log_path = temp_log("ext");
        let cfg = BrainConfig {
            brain_url: format!("ws://127.0.0.1:{port}/v1/session"),
            provider: "Demo".into(),
            model: String::new(),
            stt: String::new(),
            stt_language: String::new(),
            models_dir: None,
            startup_timeout: Duration::from_secs(5),
            log_path: log_path.clone(),
        };
        let mut mgr = BrainManager::new(cfg);
        let store = FakeKeyStore::new();
        let stop = AtomicBool::new(false);
        let out = mgr.start_once(&store, &stop).unwrap();
        assert_eq!(
            out,
            StartOutcome::ExternalAlreadyRunning {
                host: "127.0.0.1".into(),
                port
            }
        );
        assert!(mgr.child_pid().is_none());
        // Listener is still alive and bound.
        assert!(is_port_listening("127.0.0.1", port));
        drop(listener);
        let _ = std::fs::remove_dir_all(log_path.parent().unwrap());
    }

    #[test]
    fn brain_starts_with_secret_redacted_and_stop_works_even_when_suspended() {
        let port = free_port();
        let log_path = temp_log("real");
        let cfg = BrainConfig {
            brain_url: format!("ws://127.0.0.1:{port}/v1/session"),
            provider: "Demo".into(),
            model: String::new(),
            stt: String::new(),
            stt_language: String::new(),
            models_dir: None,
            startup_timeout: Duration::from_secs(20),
            log_path: log_path.clone(),
        };
        let mut mgr = BrainManager::new(cfg);
        let store = FakeKeyStore::new();
        let sample = "sk-brain-env-only-1234567890";
        store.set("OPENAI_API_KEY", &SecretValue::new(sample).unwrap()).unwrap();
        let stop = AtomicBool::new(false);
        let outcome = mgr.start_once(&store, &stop).unwrap();
        let pid = match outcome {
            StartOutcome::Started { pid, port: p } => {
                assert_eq!(p, port);
                pid
            }
            other => panic!("expected Started, got {other:?}"),
        };
        assert!(is_port_listening("127.0.0.1", port));

        // Suspend ONLY our spawned brain child and confirm stop() completes rapidly.
        suspend_or_resume_pid(pid, true);
        let t0 = Instant::now();
        mgr.stop();
        assert!(t0.elapsed() < Duration::from_secs(2), "stop hung: {:?}", t0.elapsed());
        assert!(!is_port_listening("127.0.0.1", port));

        if let Ok(log) = std::fs::read_to_string(&log_path) {
            assert!(!log.contains(sample), "brain.log leaked API key: {log}");
        }
        let _ = std::fs::remove_dir_all(log_path.parent().unwrap());
    }

    #[test]
    fn test_provider_key_skips_demo_and_rejects_missing_key() {
        let store = FakeKeyStore::new();
        assert!(matches!(
            test_provider_key("Demo", "", &store, None),
            KeyTestOutcome::NotRequired(_)
        ));
        assert!(matches!(
            test_provider_key("Gemini", "gemini-3.1-flash-lite", &store, None),
            KeyTestOutcome::Rejected(_)
        ));
    }
}
