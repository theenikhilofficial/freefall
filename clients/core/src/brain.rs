//! OS-neutral brain launch planning, restart/backoff supervision policy,
//! redacted rotating log writer, and tray state descriptions.
//!
//! Process spawning, Job Objects, and Win32 tray icons live in `windowsfall`
//! (`src/win/brain.rs`, `src/win/tray.rs`). Everything here is unit-tested on
//! any OS with fake clocks, fake processes, and temp directories.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::secrets;
use crate::transport::loopback_addr;

/// Maximum size of the active `brain.log` before rotation (2 MiB).
pub const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum number of rotated log files kept (`brain.log`, `.1`, `.2`).
pub const MAX_LOG_FILES: usize = 3;
/// Maximum age of rotated log files before pruning (7 days).
pub const MAX_LOG_AGE_SECS: u64 = 7 * 86_400;
/// Maximum consecutive brain crashes before stopping supervision.
pub const MAX_RESTARTS: u32 = 5;
/// Maximum backoff delay between restart attempts.
pub const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// Base backoff delay for the first restart attempt.
pub const BASE_BACKOFF: Duration = Duration::from_secs(1);
/// A child that stays up at least this long resets the consecutive crash counter.
pub const STABLE_RESET: Duration = Duration::from_secs(60);
/// Default startup TCP poll timeout for the local brain.
pub const STARTUP_TIMEOUT: Duration = Duration::from_secs(25);
/// Maximum UTF-16 length of a Windows tray tooltip (128 minus NUL).
pub const MAX_TOOLTIP_CHARS: usize = 127;

/// Model provider entry matching `app/Sources/FreefallCore/BrainLaunch.swift`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderSpec {
    pub name: &'static str,
    pub vendor: &'static str,
    pub key_env: Option<&'static str>,
    pub default_model: &'static str,
}

pub const PROVIDERS: &[ProviderSpec] = &[
    ProviderSpec {
        name: "OpenRouter",
        vendor: "openrouter",
        key_env: Some("OPENROUTER_API_KEY"),
        default_model: "google/gemini-3.1-flash-lite",
    },
    ProviderSpec {
        name: "OpenAI",
        vendor: "openai",
        key_env: Some("OPENAI_API_KEY"),
        default_model: "gpt-6-luna",
    },
    ProviderSpec {
        name: "Anthropic",
        vendor: "anthropic",
        key_env: Some("ANTHROPIC_API_KEY"),
        default_model: "claude-haiku-5-5",
    },
    ProviderSpec {
        name: "Gemini",
        vendor: "gemini",
        key_env: Some("GEMINI_API_KEY"),
        default_model: "gemini-3.1-flash-lite",
    },
    ProviderSpec {
        name: "DeepSeek",
        vendor: "deepseek",
        key_env: Some("DEEPSEEK_API_KEY"),
        default_model: "deepseek-flash",
    },
    ProviderSpec {
        name: "Local",
        vendor: "ollama",
        key_env: None,
        default_model: "qwen2.5vl:7b",
    },
    ProviderSpec {
        name: "ChatGPT plan",
        vendor: "chatgpt",
        key_env: None,
        default_model: "default",
    },
    ProviderSpec {
        name: "Demo",
        vendor: "fake",
        key_env: None,
        default_model: "demo",
    },
];

pub fn provider_by_name(name: &str) -> ProviderSpec {
    PROVIDERS
        .iter()
        .copied()
        .find(|p| p.name.eq_ignore_ascii_case(name.trim()))
        .unwrap_or(PROVIDERS[PROVIDERS.len() - 1])
}

/// Build `<vendor>:<model>` (e.g. `"Demo", ""` -> `"fake:demo"`).
pub fn brain_spec(provider: &str, model: &str) -> String {
    let p = provider_by_name(provider);
    let m = model.trim();
    format!("{}:{}", p.vendor, if m.is_empty() { p.default_model } else { m })
}

/// Parse a loopback `ws://HOST:PORT/v1/session` URL into `(host, port)`.
pub fn loopback_host_port(url: &str) -> Result<(String, u16), String> {
    let addr = loopback_addr(url)?;
    let host = if addr.ip().is_ipv6() {
        "::1".to_string()
    } else {
        "127.0.0.1".to_string()
    };
    Ok((host, addr.port()))
}

/// Concrete Python invocation for `freefall.cli serve` (never holds API keys).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PythonLaunch {
    pub executable: PathBuf,
    pub args: Vec<String>,
    pub bundled: bool,
}

/// Discover the brain interpreter: bundled CPython first (`<install>\brain\python\python.exe`),
/// then a checkout `.venv\Scripts\python.exe` next to `exe_dir` ancestors or `cwd`.
/// Never falls back to an untrusted system `PATH` Python.
pub fn discover_python(
    exe_dir: &Path,
    cwd: &Path,
    host: &str,
    port: u16,
    spec: &str,
    exists: &dyn Fn(&Path) -> bool,
) -> Result<PythonLaunch, String> {
    let (executable, bundled) = find_python_exe(exe_dir, cwd, exists)?;
    let mut args = vec![
        "-I".into(),
        "-B".into(),
        "-u".into(),
        "-m".into(),
        "freefall.cli".into(),
        "serve".into(),
        "--host".into(),
        host.into(),
        "--port".into(),
        port.to_string(),
        "--provider".into(),
        spec.into(),
    ];
    if spec.starts_with("fake:") {
        args.push("--decider".into());
        args.push("local".into());
    }
    Ok(PythonLaunch {
        executable,
        args,
        bundled,
    })
}

/// Append optional `--stt` and `--stt-language` flags (never keys).
pub fn append_audio_args(launch: &mut PythonLaunch, stt: &str, language: &str) {
    let s = stt.trim();
    if !s.is_empty() {
        launch.args.push("--stt".into());
        launch.args.push(s.into());
    }
    let l = language.trim();
    if !l.is_empty() {
        launch.args.push("--stt-language".into());
        launch.args.push(l.into());
    }
}

fn find_python_exe(exe_dir: &Path, cwd: &Path, exists: &dyn Fn(&Path) -> bool) -> Result<(PathBuf, bool), String> {
    // Installed MSI layout: <install>\bin\windowsfall.exe + <install>\brain\python\python.exe
    if let Some(parent) = exe_dir.parent() {
        let bundled = parent.join("brain").join("python").join("python.exe");
        if exists(&bundled) {
            return Ok((bundled, true));
        }
    }
    let bundled_same = exe_dir.join("brain").join("python").join("python.exe");
    if exists(&bundled_same) {
        return Ok((bundled_same, true));
    }

    // Development venv: walk cwd and exe_dir ancestors looking for pyproject.toml + .venv.
    let mut roots = Vec::new();
    for start in [cwd, exe_dir] {
        let mut cur = Some(start);
        for _ in 0..5 {
            if let Some(p) = cur {
                roots.push(p.to_path_buf());
                cur = p.parent();
            }
        }
    }
    for root in roots {
        let venv_py = root.join(".venv").join("Scripts").join("python.exe");
        if exists(&root.join("pyproject.toml")) && exists(&venv_py) {
            return Ok((venv_py, false));
        }
    }
    Err("WindowsFall could not find its bundled Python brain or a .venv checkout.".into())
}

/// Turn a redacted tail of `brain.log` into one plain sentence for the user.
pub fn explain_startup_failure(log_tail: &str, port: u16, bundled: bool) -> String {
    if bundled
        && (log_tail.contains("No module named")
            || log_tail.contains("ModuleNotFoundError")
            || log_tail.contains("DLL load failed"))
    {
        return "WindowsFall's bundled brain is damaged. Reinstall WindowsFall.".into();
    }
    if log_tail.contains("No module named") || log_tail.contains("ModuleNotFoundError") {
        return "The brain's Python setup is incomplete. Reinstall packages into .venv.".into();
    }
    if log_tail.contains("already in use") || log_tail.contains("Address already in use") || log_tail.contains("10048")
    {
        return format!("Port {port} is already used by another program.");
    }
    if let Some(last) = log_tail.lines().map(str::trim).rfind(|l| !l.is_empty()) {
        let short: String = last.chars().take(160).collect();
        return format!("The brain stopped: {short}");
    }
    format!("The brain did not start on port {port}. See brain.log.")
}

/// Decision returned by [`RestartPolicy::on_exit`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestartAction {
    Wait(Duration),
    GiveUp(String),
}

/// Capped exponential backoff with ±20% jitter and a crash-loop limit.
#[derive(Debug, Clone)]
pub struct RestartPolicy {
    pub base_backoff: Duration,
    pub max_backoff: Duration,
    pub max_restarts: u32,
    pub stable_reset: Duration,
    failures: u32,
}

impl Default for RestartPolicy {
    fn default() -> Self {
        RestartPolicy {
            base_backoff: BASE_BACKOFF,
            max_backoff: MAX_BACKOFF,
            max_restarts: MAX_RESTARTS,
            stable_reset: STABLE_RESET,
            failures: 0,
        }
    }
}

impl RestartPolicy {
    pub fn failures(&self) -> u32 {
        self.failures
    }

    pub fn reset(&mut self) {
        self.failures = 0;
    }

    /// Record that a child ran for `uptime` and exited unexpectedly.
    /// `jitter_unit` is in `0.0..=1.0`, mapped to `0.8..=1.2` (±20% jitter).
    pub fn on_exit(&mut self, uptime: Duration, jitter_unit: f64) -> RestartAction {
        if uptime >= self.stable_reset {
            self.failures = 0;
        }
        self.failures += 1;
        if self.failures >= self.max_restarts {
            return RestartAction::GiveUp(format!(
                "Brain crashed {} times in a row; stopped restarting.",
                self.failures
            ));
        }
        let exp = self.failures.saturating_sub(1).min(20);
        let mult = 1u32.checked_shl(exp).unwrap_or(u32::MAX);
        let raw = self.base_backoff.saturating_mul(mult).min(self.max_backoff);
        let j = jitter_unit.clamp(0.0, 1.0);
        let factor = 0.8 + 0.4 * j;
        let ms = (raw.as_secs_f64() * 1000.0 * factor).round().max(1.0) as u64;
        RestartAction::Wait(Duration::from_millis(ms).min(self.max_backoff))
    }
}

/// Time abstraction for deterministic unit tests of supervision loops.
pub trait Clock {
    fn now_ms(&self) -> u64;
    fn sleep(&mut self, duration: Duration);
}

/// Child-process abstraction for deterministic unit tests of supervision loops.
pub trait SupervisedChild {
    fn spawn(&mut self) -> Result<(), String>;
    fn is_alive(&mut self) -> bool;
    fn stop(&mut self);
}

/// Run one supervision loop until `should_stop()` returns true or the crash
/// limit is hit. Returns `Ok(())` on clean stop, `Err(msg)` on crash loop.
pub fn supervise_loop(
    child: &mut dyn SupervisedChild,
    clock: &mut dyn Clock,
    policy: &mut RestartPolicy,
    jitter: &mut dyn FnMut(u32) -> f64,
    should_stop: &mut dyn FnMut() -> bool,
    poll_interval: Duration,
) -> Result<(), String> {
    loop {
        if should_stop() {
            child.stop();
            return Ok(());
        }
        let started_ms = clock.now_ms();
        match child.spawn() {
            Ok(()) => {
                while child.is_alive() {
                    if should_stop() {
                        child.stop();
                        return Ok(());
                    }
                    clock.sleep(poll_interval);
                }
            }
            Err(_) => {
                // Failed launch counts as a zero-uptime crash.
            }
        }
        if should_stop() {
            child.stop();
            return Ok(());
        }
        let uptime = Duration::from_millis(clock.now_ms().saturating_sub(started_ms));
        match policy.on_exit(uptime, jitter(policy.failures().saturating_add(1))) {
            RestartAction::GiveUp(msg) => return Err(msg),
            RestartAction::Wait(delay) => {
                let mut waited = Duration::ZERO;
                while waited < delay {
                    if should_stop() {
                        return Ok(());
                    }
                    let step = (delay - waited).min(poll_interval);
                    clock.sleep(step);
                    waited += step;
                }
            }
        }
    }
}

/// Redacting, size- and age-capped rotating file logger for `brain.log`.
pub struct LogRotator {
    path: PathBuf,
    max_bytes: u64,
    max_files: usize,
    max_age_secs: u64,
}

/// Maximum bytes retained for a single child-process stdout/stderr line.
pub const MAX_LOG_LINE_BYTES: usize = 16 * 1024;
const TRUNCATED_SUFFIX: &str = " ...[truncated]";

/// Read one line from `reader`, retaining at most `max_bytes` bytes (excluding
/// line ending). Any remaining bytes up to `\n` or EOF are drained and
/// discarded without allocating so a runaway child line cannot exhaust memory.
pub fn read_bounded_line<R: std::io::BufRead>(reader: &mut R, max_bytes: usize) -> std::io::Result<Option<String>> {
    let mut kept = Vec::new();
    let mut truncated = false;
    let mut saw_any = false;
    loop {
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            break;
        }
        saw_any = true;
        let nl = buf.iter().position(|&b| b == b'\n');
        let slice = match nl {
            Some(pos) => &buf[..pos],
            None => buf,
        };
        if !truncated {
            let room = max_bytes.saturating_sub(kept.len());
            if slice.len() <= room {
                kept.extend_from_slice(slice);
            } else {
                kept.extend_from_slice(&slice[..room]);
                truncated = true;
            }
        }
        let consume = match nl {
            Some(pos) => pos + 1,
            None => buf.len(),
        };
        reader.consume(consume);
        if nl.is_some() {
            break;
        }
    }
    if !saw_any {
        return Ok(None);
    }
    if kept.last() == Some(&b'\r') {
        kept.pop();
    }
    let mut line = String::from_utf8_lossy(&kept).into_owned();
    if truncated {
        line.push_str(TRUNCATED_SUFFIX);
    }
    Ok(Some(line))
}

impl LogRotator {
    pub fn new(path: PathBuf) -> Self {
        Self::with_limits(path, MAX_LOG_BYTES, MAX_LOG_FILES, MAX_LOG_AGE_SECS)
    }

    pub fn with_limits(path: PathBuf, max_bytes: u64, max_files: usize, max_age_secs: u64) -> Self {
        LogRotator {
            path,
            max_bytes: max_bytes.max(128),
            max_files: max_files.max(1),
            max_age_secs,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Prune expired rotated logs and append one redacted line, rotating if needed.
    pub fn write_line(&self, line: &str, secrets: &[&str], now: SystemTime) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("log dir: {e}"))?;
        }
        self.prune_old(now);
        let safe = secrets::redact(line, secrets);
        let payload = format!("{safe}\n");
        let cur_len = fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        if cur_len > 0 && cur_len.saturating_add(payload.len() as u64) > self.max_bytes {
            self.rotate()?;
        }
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|e| format!("log open: {e}"))?;
        f.write_all(payload.as_bytes()).map_err(|e| format!("log write: {e}"))
    }

    pub fn tail(&self, max_bytes: usize) -> String {
        let Ok(bytes) = fs::read(&self.path) else {
            return String::new();
        };
        let start = bytes.len().saturating_sub(max_bytes);
        String::from_utf8_lossy(&bytes[start..]).into_owned()
    }

    fn rotated_path(&self, index: usize) -> PathBuf {
        let name = self.path.file_name().and_then(|n| n.to_str()).unwrap_or("brain.log");
        self.path.with_file_name(format!("{name}.{index}"))
    }

    fn rotate(&self) -> Result<(), String> {
        if self.max_files <= 1 {
            let _ = fs::remove_file(&self.path);
            return Ok(());
        }
        let oldest = self.rotated_path(self.max_files - 1);
        let _ = fs::remove_file(&oldest);
        for i in (1..self.max_files - 1).rev() {
            let from = self.rotated_path(i);
            let to = self.rotated_path(i + 1);
            if from.exists() {
                let _ = fs::rename(&from, &to);
            }
        }
        if self.path.exists() {
            fs::rename(&self.path, self.rotated_path(1)).map_err(|e| format!("log rotate: {e}"))?;
        }
        Ok(())
    }

    fn prune_old(&self, now: SystemTime) {
        if self.max_age_secs == 0 {
            return;
        }
        let max_age = Duration::from_secs(self.max_age_secs);
        for i in 1..self.max_files {
            let p = self.rotated_path(i);
            if let Ok(meta) = fs::metadata(&p)
                && let Ok(modified) = meta.modified()
                && now.duration_since(modified).is_ok_and(|age| age > max_age)
            {
                let _ = fs::remove_file(&p);
            }
        }
    }
}

/// Tray icon status states matching the master task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayState {
    Idle,
    Listening,
    Thinking,
    Acting,
    Paused,
}

impl TrayState {
    pub fn label(self) -> &'static str {
        match self {
            TrayState::Idle => "Idle",
            TrayState::Listening => "Listening",
            TrayState::Thinking => "Thinking",
            TrayState::Acting => "Acting",
            TrayState::Paused => "Paused",
        }
    }

    /// Tooltip bounded to 127 chars for `NOTIFYICONDATAW.szTip`.
    pub fn tooltip(self, detail: &str) -> String {
        let base = if detail.trim().is_empty() {
            format!("WindowsFall — {}", self.label())
        } else {
            format!("WindowsFall — {}: {}", self.label(), detail.trim())
        };
        let redacted = secrets::redact(&base, &[]);
        redacted.chars().take(MAX_TOOLTIP_CHARS).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn discovers_bundled_python_before_venv_and_never_puts_keys_on_argv() {
        let existing: BTreeSet<PathBuf> = [
            PathBuf::from(r"C:\Program Files\WindowsFall\brain\python\python.exe"),
            PathBuf::from(r"D:\wf\pyproject.toml"),
            PathBuf::from(r"D:\wf\.venv\Scripts\python.exe"),
        ]
        .into_iter()
        .collect();
        let exists = |p: &Path| existing.contains(p);

        let bundled = discover_python(
            Path::new(r"C:\Program Files\WindowsFall\bin"),
            Path::new(r"D:\wf"),
            "127.0.0.1",
            8765,
            "fake:demo",
            &exists,
        )
        .unwrap();
        assert!(bundled.bundled);
        assert_eq!(
            bundled.executable,
            PathBuf::from(r"C:\Program Files\WindowsFall\brain\python\python.exe")
        );
        assert!(bundled.args.starts_with(&["-I".into(), "-B".into(), "-u".into()]));
        assert!(bundled.args.contains(&"freefall.cli".into()));
        assert!(!bundled.args.iter().any(|a| a.contains("API_KEY") || a.contains("sk-")));

        let dev = discover_python(
            Path::new(r"C:\ft\release"),
            Path::new(r"D:\wf"),
            "127.0.0.1",
            8765,
            "openai:gpt-6-luna",
            &exists,
        )
        .unwrap();
        assert!(!dev.bundled);
        assert_eq!(dev.executable, PathBuf::from(r"D:\wf\.venv\Scripts\python.exe"));

        assert!(
            discover_python(
                Path::new(r"C:\empty"),
                Path::new(r"C:\empty"),
                "127.0.0.1",
                8765,
                "fake:demo",
                &|_| false
            )
            .is_err()
        );
    }

    #[test]
    fn restart_policy_backs_off_with_jitter_resets_when_stable_and_stops_at_limit() {
        let mut p = RestartPolicy::default();
        assert_eq!(
            p.on_exit(Duration::from_secs(1), 0.5),
            RestartAction::Wait(Duration::from_secs(1))
        );
        assert_eq!(
            p.on_exit(Duration::from_secs(1), 0.5),
            RestartAction::Wait(Duration::from_secs(2))
        );
        assert_eq!(
            p.on_exit(Duration::from_secs(1), 0.0),
            RestartAction::Wait(Duration::from_millis(3200))
        );
        assert_eq!(
            p.on_exit(Duration::from_secs(1), 1.0),
            RestartAction::Wait(Duration::from_millis(9600))
        );
        assert!(matches!(
            p.on_exit(Duration::from_secs(1), 0.5),
            RestartAction::GiveUp(msg) if msg.contains("5 times")
        ));

        // Stable run resets consecutive failure counter.
        assert_eq!(
            p.on_exit(Duration::from_secs(60), 0.5),
            RestartAction::Wait(Duration::from_secs(1))
        );
        assert_eq!(p.failures(), 1);
    }

    struct FakeClock {
        now_ms: u64,
        slept: Vec<Duration>,
    }

    impl Clock for FakeClock {
        fn now_ms(&self) -> u64 {
            self.now_ms
        }
        fn sleep(&mut self, duration: Duration) {
            self.slept.push(duration);
            self.now_ms += duration.as_millis() as u64;
        }
    }

    struct FakeChild {
        spawns: u32,
        stops: u32,
        alive_ticks_left: u32,
        ticks_per_spawn: u32,
        fail_spawns: bool,
    }

    impl SupervisedChild for FakeChild {
        fn spawn(&mut self) -> Result<(), String> {
            self.spawns += 1;
            if self.fail_spawns {
                return Err("spawn failed".into());
            }
            self.alive_ticks_left = self.ticks_per_spawn;
            Ok(())
        }
        fn is_alive(&mut self) -> bool {
            if self.alive_ticks_left == 0 {
                return false;
            }
            self.alive_ticks_left -= 1;
            true
        }
        fn stop(&mut self) {
            self.stops += 1;
            self.alive_ticks_left = 0;
        }
    }

    #[test]
    fn supervise_loop_stops_after_five_crashes_and_respects_external_stop() {
        let mut child = FakeChild {
            spawns: 0,
            stops: 0,
            alive_ticks_left: 0,
            ticks_per_spawn: 1,
            fail_spawns: false,
        };
        let mut clock = FakeClock {
            now_ms: 0,
            slept: Vec::new(),
        };
        let mut policy = RestartPolicy::default();
        let err = supervise_loop(
            &mut child,
            &mut clock,
            &mut policy,
            &mut |_| 0.5,
            &mut || false,
            Duration::from_millis(500),
        )
        .unwrap_err();
        assert!(err.contains("5 times"), "{err}");
        assert_eq!(child.spawns, 5);
        assert!(clock.now_ms > 10_000, "backoff elapsed: {}", clock.now_ms);

        // External stop exits immediately without looping to crash limit.
        let mut child2 = FakeChild {
            spawns: 0,
            stops: 0,
            alive_ticks_left: 0,
            ticks_per_spawn: 100,
            fail_spawns: false,
        };
        let mut clock2 = FakeClock {
            now_ms: 0,
            slept: Vec::new(),
        };
        let mut policy2 = RestartPolicy::default();
        let mut polls = 0;
        supervise_loop(
            &mut child2,
            &mut clock2,
            &mut policy2,
            &mut |_| 0.5,
            &mut || {
                polls += 1;
                polls >= 3
            },
            Duration::from_millis(100),
        )
        .unwrap();
        assert_eq!(child2.spawns, 1);
        assert_eq!(child2.stops, 1);
    }

    #[test]
    fn log_rotator_redacts_rotates_by_size_and_prunes_by_age() {
        let id = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("windowsfall-log-test-{}-{id}", std::process::id()));
        let log_path = dir.join("brain.log");
        let rotator = LogRotator::with_limits(log_path.clone(), 128, 3, 60);
        let now = SystemTime::now();
        let secret = "sk-logrotate-secret-999999";

        for i in 0..8 {
            rotator
                .write_line(
                    &format!("entry-{i} key={secret} padding-abcdefghijklmnopqrstuvwxyz"),
                    &[secret],
                    now,
                )
                .unwrap();
        }
        assert!(log_path.exists());
        assert!(dir.join("brain.log.1").exists());
        assert!(dir.join("brain.log.2").exists());
        assert!(!dir.join("brain.log.3").exists());
        for name in ["brain.log", "brain.log.1", "brain.log.2"] {
            let text = fs::read_to_string(dir.join(name)).unwrap();
            assert!(!text.contains(secret), "secret leaked in {name}: {text}");
            assert!(text.contains("[redacted]"));
        }

        // Advance clock past age cap: rotated files are pruned on next write.
        let later = now + Duration::from_secs(120);
        rotator.write_line("fresh entry", &[], later).unwrap();
        assert!(!dir.join("brain.log.1").exists());
        assert!(!dir.join("brain.log.2").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tray_tooltip_is_bounded_and_redacted() {
        let tip = TrayState::Acting.tooltip(&format!("{} sk-1234567890", "x".repeat(200)));
        assert!(tip.chars().count() <= MAX_TOOLTIP_CHARS);
        assert!(!tip.contains("sk-1234567890"));
        assert!(tip.contains("Acting"));
    }

    #[test]
    fn read_bounded_line_truncates_huge_lines_and_keeps_following_line() {
        let mut data = "a".repeat(64);
        data.push_str("\r\nnext-line\n");
        let mut reader = std::io::BufReader::new(data.as_bytes());
        let first = read_bounded_line(&mut reader, 16).unwrap().unwrap();
        assert_eq!(first, format!("{} ...[truncated]", "a".repeat(16)));
        let second = read_bounded_line(&mut reader, 16).unwrap().unwrap();
        assert_eq!(second, "next-line");
        assert!(read_bounded_line(&mut reader, 16).unwrap().is_none());
    }
}
