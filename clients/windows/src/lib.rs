//! WindowsFall client for Windows (unofficial edition built on Freefall).
//!
//! The session, protocol, safety and privacy rules come from
//! `freefall-client-core`. This crate adds the Windows backends:
//!
//! - capture: Windows.Graphics.Capture. Full screen (the default): one
//!   monitor item. Private mode (opt-in): one item per top-level window of
//!   the bound process (pid plus creation time), composited on black; no
//!   window, no frame ([`frame`], [`winlist`], `win::capture`).
//! - accessibility: UI Automation, one cache request on the target's own
//!   windows; password fields are never read ([`uia`], `win::ax`).
//! - input: UIA patterns (Invoke, Toggle, Select, Value, SetFocus) for
//!   element lines and posted window messages for raw lines in background
//!   mode, never moving the pointer ([`background`]); SendInput tagged with
//!   EVENT_TAG only in drive mode, refused while a modifier is held ([`keys`]).
//! - user monitor: low-level keyboard and mouse hooks; Esc twice stops
//!   everything, user input takes over ([`hooks`], `win::monitor`).
//!
//! Everything that decides something is OS-neutral and tested on any OS.
//! The `win` module only calls the Windows APIs and is compiled on Windows
//! (checked from a Mac with `make check-windows`).

pub mod audio_cli;
pub mod background;
pub mod consent_cli;
pub mod frame;
pub mod hooks;
pub mod keys;
pub mod keys_cli;
pub mod tray_art;
pub mod uia;
pub mod winlist;

#[cfg(windows)]
pub mod win;

use freefall_client_core::fakes;
use freefall_client_core::runner::{self, Args, FAKE_TARGET, RunHooks};

pub const CLIENT_NAME: &str = "windowsfall/0.1";

/// Shown before the first frame: what is shared, with whom, and how to stop.
pub fn disclosure(a: &Args) -> String {
    let what = match &a.private {
        Some(name) => format!("only the windows of {name} (Private mode)"),
        None => "your full screen (display 1)".into(),
    };
    format!(
        "WindowsFall is sharing {what} with the brain at {} until this run ends. \
         Windows draws a yellow border around what is shared. Press Esc twice to stop everything. \
         Esc twice may not reach WindowsFall while a window running as administrator has focus; \
         click another window first, or close this terminal to stop.",
        a.brain
    )
}

/// GUI-subsystem entry point for `windowsfall.exe`: launching with no
/// arguments starts the tray icon + local brain (no console window), showing a
/// plain `MessageBox` and writing details to `%LOCALAPPDATA%\WindowsFall\brain.log`
/// if startup fails.
pub fn main_gui() -> i32 {
    if std::env::args().len() <= 1 {
        return run_tray_cli_inner(&[], true);
    }
    main()
}

/// The binary: `--fake` runs the fake backends on any OS; otherwise the real
/// Windows backends (Windows only).
pub fn main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("keys") => return run_keys_cli(&args[1..]),
        Some("consent") => return run_consent_cli(&args[1..]),
        Some("audio") => return run_audio_cli(&args[1..]),
        Some("tray") | Some("--tray") => return run_tray_cli(&args[1..]),
        Some("open") => return run_open_cli(&args[1..]),
        _ => {}
    }
    let a = match runner::parse_args(&args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    let print = |line: String| println!("{line}");
    let result = if a.fake {
        let backends = fakes::backends(a.private.as_ref().map(|_| FAKE_TARGET)).0;
        runner::run_with_output(CLIENT_NAME, &a, backends, RunHooks::fake(), print)
    } else {
        eprintln!("{}", disclosure(&a));
        real(&a, print)
    };
    runner::exit_code(result)
}

#[cfg(windows)]
fn run_keys_cli(args: &[String]) -> i32 {
    let store = win::secrets::CredentialStore;
    keys_cli::run(
        args,
        &store,
        &mut win::secrets::read_secret_stdin,
        &mut |l| println!("{l}"),
        &mut |l| eprintln!("{l}"),
    )
}

#[cfg(not(windows))]
fn run_keys_cli(_: &[String]) -> i32 {
    eprintln!("Windows Credential Manager is available on Windows only");
    2
}

#[cfg(windows)]
fn run_consent_cli(args: &[String]) -> i32 {
    let default_path = match win::storage::settings_path() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    consent_cli::run(args, &default_path, &mut |l| println!("{l}"), &mut |l| eprintln!("{l}"))
}

#[cfg(not(windows))]
fn run_consent_cli(args: &[String]) -> i32 {
    let default_path = std::env::temp_dir().join("windowsfall-settings.json");
    consent_cli::run(args, &default_path, &mut |l| println!("{l}"), &mut |l| eprintln!("{l}"))
}

#[cfg(windows)]
fn run_audio_cli(args: &[String]) -> i32 {
    use std::path::PathBuf;
    use std::time::Duration;

    use freefall_client_core::audio::{AudioSource, WavSource};
    use freefall_client_core::fakes;
    use freefall_client_core::protocol::Mode;
    use freefall_client_core::settings::Settings;
    use freefall_client_core::transport::WsTransport;
    use freefall_client_core::{Client, ClientConfig};

    match args.first().map(String::as_str) {
        Some("devices") => match win::audio::list_input_devices() {
            Ok(devs) => {
                if devs.is_empty() {
                    println!("no active capture devices");
                    return 1;
                }
                for d in devs {
                    println!("{} {} ({})", if d.is_default { "*" } else { " " }, d.name, d.id);
                }
                0
            }
            Err(e) => {
                eprintln!("{e}");
                1
            }
        },
        Some("send-wav") => {
            let mut wav_path: Option<PathBuf> = None;
            let mut settings_path = match win::storage::settings_path() {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("{e}");
                    return 1;
                }
            };
            let mut brain_override: Option<String> = None;
            let mut stt_override: Option<String> = None;
            let mut mode = Mode::DryRun;
            let mut px: Option<f64> = None;
            let mut py: Option<f64> = None;
            let mut timeout_s = 30u64;

            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--settings" => {
                        let Some(v) = args.get(i + 1) else {
                            eprintln!("missing value for --settings");
                            return 2;
                        };
                        settings_path = PathBuf::from(v);
                        i += 2;
                    }
                    "--brain" => {
                        let Some(v) = args.get(i + 1) else {
                            eprintln!("missing value for --brain");
                            return 2;
                        };
                        brain_override = Some(v.clone());
                        i += 2;
                    }
                    "--stt" => {
                        let Some(v) = args.get(i + 1) else {
                            eprintln!("missing value for --stt");
                            return 2;
                        };
                        stt_override = Some(v.clone());
                        i += 2;
                    }
                    "--mode" => {
                        let Some(v) = args.get(i + 1) else {
                            eprintln!("missing value for --mode");
                            return 2;
                        };
                        mode = match v.as_str() {
                            "dry-run" => Mode::DryRun,
                            "guide" => Mode::Guide,
                            other => {
                                eprintln!("audio send-wav supports dry-run or guide only (got {other})");
                                return 2;
                            }
                        };
                        i += 2;
                    }
                    "--x" => {
                        px = args.get(i + 1).and_then(|v| v.parse().ok());
                        i += 2;
                    }
                    "--y" => {
                        py = args.get(i + 1).and_then(|v| v.parse().ok());
                        i += 2;
                    }
                    "--seconds" => {
                        timeout_s = args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(30);
                        i += 2;
                    }
                    other if wav_path.is_none() => {
                        wav_path = Some(PathBuf::from(other));
                        i += 1;
                    }
                    other => {
                        eprintln!("unexpected audio argument: {other}");
                        return 2;
                    }
                }
            }
            let Some(path) = wav_path else {
                eprintln!(
                    "usage: windowsfall audio send-wav <file.wav> [--brain URL] [--stt SPEC] [--mode dry-run|guide] [--settings PATH] [--x N --y N] [--seconds N]"
                );
                return 2;
            };
            let mut settings = match Settings::load(&settings_path) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("{e}");
                    return 1;
                }
            };
            if let Some(b) = brain_override {
                settings.brain_url = b;
            }
            if let Some(s) = stt_override {
                settings.stt = s;
            }
            if let Err(e) = settings.validate() {
                eprintln!("{e}");
                return 2;
            }
            if let Err(e) = freefall_client_core::audio::check_audio_consent(&settings) {
                eprintln!("{e}");
                return 1;
            }
            let mut wav = match WavSource::from_path(&path) {
                Ok(w) => w,
                Err(e) => {
                    eprintln!("{e}");
                    return 1;
                }
            };
            let t_conn = std::time::Instant::now();
            let transport = match WsTransport::connect(&settings.brain_url, Duration::from_secs(5)) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("connect failed: {e}");
                    return 1;
                }
            };
            let mut cfg = ClientConfig::new(CLIENT_NAME);
            cfg.mode = mode;
            let mut client = Client::new(cfg, transport, fakes::backends(None).0);
            let created = match client.start(Duration::from_secs(5)) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("session.create failed: {e}");
                    return 1;
                }
            };
            // Send one fake screen frame so instant commands (e.g. "scroll down") have a frame mapping.
            if let Err(e) = client.capture_once() {
                eprintln!("fake capture_once failed: {e}");
                return 1;
            }
            let connect_ms = t_conn.elapsed().as_secs_f64() * 1_000.0;
            let pointer = px.zip(py).map(|(x, y)| [x, y]);
            let report = match audio_cli::stream_audio_turn(
                &settings,
                &mut wav,
                &mut client,
                pointer,
                Duration::from_secs(timeout_s),
            ) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("{e}");
                    return 1;
                }
            };
            wav.stop();
            println!(
                "session={} connect_ms={connect_ms:.1} chunks={} bytes={} peak_dbfs={:.1} send_ms={:.1} end_to_end_ms={:.1}",
                created.session,
                report.chunks_sent,
                report.bytes_sent,
                report.peak_dbfs,
                report.send_ms,
                report.end_to_end_ms
            );
            for r in &client.results {
                println!(
                    "result cmd_id={} ok={} observed={:?} err={:?}",
                    r.cmd_id, r.ok, r.observed, r.error
                );
            }
            for s in &client.said {
                println!("say: {s}");
            }
            for l in &client.log {
                println!("log: {l}");
            }
            0
        }
        _ => {
            eprintln!("usage: windowsfall audio <devices|send-wav ...>");
            2
        }
    }
}

#[cfg(not(windows))]
fn run_audio_cli(_: &[String]) -> i32 {
    eprintln!("WindowsFall audio commands are available on Windows only");
    2
}

#[cfg(windows)]
fn gui_error(msg: &str, show_popup: bool) {
    let redacted = freefall_client_core::secrets::redact(msg, &[]);
    eprintln!("{redacted}");
    let log_path = win::brain::write_startup_error(&redacted);
    if !show_popup {
        return;
    }
    let body = match log_path {
        Some(p) => format!("{redacted}\n\nLog file:\n{}", p.display()),
        None => redacted,
    };
    let wtitle = windows::core::w!("WindowsFall");
    let wbody = windows::core::HSTRING::from(body);
    // SAFETY: displays a plain modal OK dialog on startup failure in GUI mode.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
            None,
            &wbody,
            wtitle,
            windows::Win32::UI::WindowsAndMessaging::MB_OK | windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
        );
    }
}

#[cfg(windows)]
fn run_tray_cli(args: &[String]) -> i32 {
    run_tray_cli_inner(args, false)
}

#[cfg(windows)]
fn effective_stt_for(settings: &freefall_client_core::settings::Settings) -> String {
    let has_local_whisper_small = win::storage::data_dir()
        .map(|d| d.join("models").join("whisper-small-quantized").is_dir())
        .unwrap_or(false);
    freefall_client_core::ui::resolve_effective_stt(
        &settings.provider,
        &settings.model,
        &settings.stt,
        settings.local_whisper,
        has_local_whisper_small,
    )
}

#[cfg(windows)]
fn drain_mic_into(mic: &win::audio::WasapiCapture, buf: &mut audio_cli::BoundedAudioBuffer) {
    let lvl = freefall_client_core::audio::AudioSource::level_dbfs(mic);
    for chunk in mic.drain_chunks() {
        buf.push(chunk, lvl);
    }
}

#[cfg(windows)]
enum WorkerInput {
    Text(String),
    Voice {
        source: audio_cli::BoundedAudioBuffer,
        pointer: Option<[f64; 2]>,
    },
}

#[cfg(windows)]
struct WorkerLaunch {
    brain_url: String,
    mode: freefall_client_core::protocol::Mode,
    target_binding: Option<freefall_client_core::privacy::TargetBinding>,
    target_label: Option<String>,
    input: WorkerInput,
    monitor: std::sync::Arc<win::monitor::Monitor>,
    quit_req: std::sync::Arc<std::sync::atomic::AtomicBool>,
    busy: std::sync::Arc<std::sync::atomic::AtomicBool>,
    tray: std::sync::Arc<win::tray::TrayHandle>,
    ui: std::sync::Arc<win::window::MainWindow>,
    idle_detail: std::sync::Arc<std::sync::Mutex<String>>,
    wake_event: std::sync::Arc<win::monitor::StopEvent>,
}

#[cfg(windows)]
fn spawn_command_worker(
    mut launch: WorkerLaunch,
    cancel_slot: &mut Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> Option<std::thread::JoinHandle<()>> {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use freefall_client_core::brain::{TrayState, loopback_host_port};
    use freefall_client_core::safety::{UserEvent, UserEventKind};
    use freefall_client_core::ui::{StatusCardState, low_mic_warning};

    let cancel = Arc::new(AtomicBool::new(false));
    *cancel_slot = Some(Arc::clone(&cancel));
    let ui_err = Arc::clone(&launch.ui);
    let busy_err = Arc::clone(&launch.busy);

    let (heard_label, mic_warn) = match &launch.input {
        WorkerInput::Text(t) => (t.clone(), None),
        WorkerInput::Voice { source, .. } => (
            "(voice via Ctrl+Space)".into(),
            low_mic_warning(source.peak_dbfs()).map(str::to_string),
        ),
    };

    let handle = std::thread::Builder::new()
        .name("windowsfall-ui-run".into())
        .spawn(move || {
            let summary = (|| -> (String, TrayState, String) {
                if let Err(e) = win::init() {
                    return (format!("Error: {e}"), TrayState::Idle, "error".into());
                }
                let (host, port) = match loopback_host_port(&launch.brain_url) {
                    Ok(hp) => hp,
                    Err(e) => return (format!("Error: {e}"), TrayState::Idle, "invalid url".into()),
                };
                let deadline = Instant::now() + freefall_client_core::brain::STARTUP_TIMEOUT;
                while !win::brain::is_port_listening(&host, port) {
                    if cancel.load(Ordering::SeqCst)
                        || launch.quit_req.load(Ordering::SeqCst)
                        || launch.monitor.is_stopped()
                    {
                        return ("Stopped by user.".into(), TrayState::Paused, "stopped".into());
                    }
                    if Instant::now() >= deadline {
                        return (
                            format!("Brain did not answer on {host}:{port} in time (see brain.log)."),
                            TrayState::Idle,
                            "brain timeout".into(),
                        );
                    }
                    std::thread::sleep(Duration::from_millis(150));
                }

                let _ = launch.monitor.drain();
                let backends = match win::backends_with_stop(launch.target_binding, Some(launch.monitor.stop_event())) {
                    Ok(b) => b,
                    Err(e) => return (format!("Error: {e}"), TrayState::Idle, "backend error".into()),
                };
                let cancel_hooks = Arc::clone(&cancel);
                let mon_hooks = Arc::clone(&launch.monitor);
                let hooks = freefall_client_core::runner::RunHooks {
                    target: launch
                        .target_binding
                        .unwrap_or(freefall_client_core::runner::FAKE_TARGET),
                    user_events: Box::new(move || {
                        if cancel_hooks.load(Ordering::SeqCst) {
                            return vec![
                                UserEvent {
                                    kind: UserEventKind::KeyDown { escape: true },
                                    tag: 0,
                                    t: 0.0,
                                },
                                UserEvent {
                                    kind: UserEventKind::KeyDown { escape: true },
                                    tag: 0,
                                    t: 0.0,
                                },
                            ];
                        }
                        mon_hooks.drain()
                    }),
                };
                let args = freefall_client_core::runner::Args {
                    brain: launch.brain_url,
                    private: launch.target_label,
                    mode: launch.mode,
                    text: match &launch.input {
                        WorkerInput::Text(t) => Some(t.clone()),
                        WorkerInput::Voice { .. } => None,
                    },
                    seconds: 60,
                    fake: false,
                };
                let mut lines = Vec::new();
                let outcome = match &mut launch.input {
                    WorkerInput::Text(_) => {
                        freefall_client_core::runner::run_with_output(CLIENT_NAME, &args, backends, hooks, |line| {
                            lines.push(line)
                        })
                    }
                    WorkerInput::Voice { source, pointer } => freefall_client_core::runner::run_audio_with_output(
                        CLIENT_NAME,
                        &args,
                        backends,
                        hooks,
                        source,
                        *pointer,
                        |line| lines.push(line),
                    )
                    .map(|_| ()),
                };
                let msg = summarize_task_lines(&lines, outcome);
                if cancel.load(Ordering::SeqCst) || launch.monitor.is_stopped() {
                    (msg, TrayState::Paused, "stopped".into())
                } else {
                    let d = launch
                        .idle_detail
                        .lock()
                        .map(|g| g.clone())
                        .unwrap_or_else(|_| "ready".into());
                    (msg, TrayState::Idle, d)
                }
            })();

            launch.tray.set_state(summary.1, summary.2.clone());
            launch.ui.post_update(win::window::UiUpdate::SetStatus {
                status: StatusCardState {
                    heard: heard_label,
                    doing: "Finished".into(),
                    result: summary.0,
                    warning: mic_warn,
                },
                tray_state: summary.1,
                header_detail: summary.2,
                running_task: false,
            });
            launch.busy.store(false, Ordering::SeqCst);
            launch.wake_event.signal();
        });

    match handle {
        Ok(j) => Some(j),
        Err(e) => {
            busy_err.store(false, Ordering::SeqCst);
            *cancel_slot = None;
            ui_err.post_update(win::window::UiUpdate::SetStatus {
                status: StatusCardState {
                    heard: String::new(),
                    doing: "Worker error".into(),
                    result: format!("Could not start worker: {e}"),
                    warning: None,
                },
                tray_state: TrayState::Idle,
                header_detail: "error".into(),
                running_task: false,
            });
            None
        }
    }
}

#[cfg(windows)]
fn key_status_for_provider(provider: &str, store: &dyn freefall_client_core::secrets::KeyStore) -> String {
    if !freefall_client_core::ui::provider_needs_key(provider) {
        return "No API key needed".into();
    }
    let Some(env_name) = freefall_client_core::brain::provider_by_name(provider).key_env else {
        return "No API key needed".into();
    };
    match store.get(env_name) {
        Ok(Some(_)) => "Saved in Credential Manager".into(),
        Ok(None) => "Not saved yet".into(),
        Err(_) => "Credential Manager unavailable".into(),
    }
}

#[cfg(windows)]
fn start_supervisor_if_ready(
    supervisor: &mut Option<win::brain::BrainSupervisor>,
    settings: &freefall_client_core::settings::Settings,
    tray: &std::sync::Arc<win::tray::TrayHandle>,
    ui: &std::sync::Arc<win::window::MainWindow>,
    idle_detail: &std::sync::Arc<std::sync::Mutex<String>>,
) {
    use freefall_client_core::brain::TrayState;
    use freefall_client_core::secrets::KeyStore;
    use freefall_client_core::ui::{StatusCardState, provider_needs_key};

    if let Some(mut old) = supervisor.take() {
        old.stop();
    }
    let store = win::secrets::CredentialStore;
    if provider_needs_key(&settings.provider)
        && freefall_client_core::brain::provider_by_name(&settings.provider)
            .key_env
            .is_some_and(|env_name| matches!(store.get(env_name), Ok(None) | Err(_)))
    {
        let msg = format!("waiting for {} API key", settings.provider);
        if let Ok(mut g) = idle_detail.lock() {
            *g = msg.clone();
        }
        tray.set_state(TrayState::Idle, msg.clone());
        ui.post_update(win::window::UiUpdate::SetStatus {
            status: StatusCardState {
                heard: String::new(),
                doing: "Waiting for setup".into(),
                result: format!(
                    "Paste your {} key above and click Save key (or switch Provider to Demo).",
                    settings.provider
                ),
                warning: None,
            },
            tray_state: TrayState::Idle,
            header_detail: msg,
            running_task: false,
        });
        return;
    }

    let Ok(mut brain_cfg) = win::brain::BrainConfig::new(
        settings.brain_url.clone(),
        settings.provider.clone(),
        settings.model.clone(),
    ) else {
        return;
    };
    brain_cfg.stt = effective_stt_for(settings);
    brain_cfg.stt_language = settings.voice_language.clone();

    let tray_status = std::sync::Arc::clone(tray);
    let detail_status = std::sync::Arc::clone(idle_detail);
    let ui_status = std::sync::Arc::clone(ui);
    *supervisor = Some(win::brain::BrainSupervisor::start(
        brain_cfg,
        std::sync::Arc::new(win::secrets::CredentialStore),
        move |status| match status {
            win::brain::SupervisorStatus::Running { port, .. } => {
                let d = format!("brain ready on :{port}");
                if let Ok(mut g) = detail_status.lock() {
                    *g = d.clone();
                }
                tray_status.set_state(TrayState::Idle, d.clone());
                ui_status.post_update(win::window::UiUpdate::SetHeader {
                    tray_state: TrayState::Idle,
                    header_detail: d,
                });
            }
            win::brain::SupervisorStatus::ExternalRunning(msg) => {
                if let Ok(mut g) = detail_status.lock() {
                    *g = msg.clone();
                }
                tray_status.set_state(TrayState::Idle, msg.clone());
                ui_status.post_update(win::window::UiUpdate::SetHeader {
                    tray_state: TrayState::Idle,
                    header_detail: msg,
                });
            }
            win::brain::SupervisorStatus::Error(msg) => {
                let _ = win::brain::write_startup_error(&msg);
                if let Ok(mut g) = detail_status.lock() {
                    *g = msg.clone();
                }
                tray_status.set_state(TrayState::Paused, msg.clone());
                ui_status.post_update(win::window::UiUpdate::SetHeader {
                    tray_state: TrayState::Paused,
                    header_detail: msg,
                });
            }
        },
    ));
}

#[cfg(windows)]
fn summarize_task_lines(lines: &[String], outcome: Result<(), String>) -> String {
    let redacted_lines: Vec<String> = lines
        .iter()
        .map(|l| freefall_client_core::secrets::redact(l, &[]))
        .collect();
    if let Err(err) = outcome {
        return format!("Error: {}", freefall_client_core::secrets::redact(&err, &[]));
    }
    let said: Vec<&str> = redacted_lines.iter().filter_map(|l| l.strip_prefix("say: ")).collect();
    if !said.is_empty() {
        return said.join(" | ");
    }
    let actions: Vec<&str> = redacted_lines
        .iter()
        .filter(|l| l.contains(" ok="))
        .map(String::as_str)
        .collect();
    if !actions.is_empty() {
        return format!("Done ({} step(s)): {}", actions.len(), actions.join("; "));
    }
    if let Some(stopped) = redacted_lines.iter().find(|l| l.starts_with("stopped:")) {
        return stopped.clone();
    }
    "Done.".into()
}

#[cfg(windows)]
fn run_tray_cli_inner(args: &[String], show_popup: bool) -> i32 {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    use freefall_client_core::audio::{check_audio_consent, consent_recipients, disclosure_summary};
    use freefall_client_core::brain::{TrayState, provider_by_name};
    use freefall_client_core::protocol::Mode;
    use freefall_client_core::secrets::{KeyStore, SecretValue, redact};
    use freefall_client_core::settings::Settings;
    use freefall_client_core::ui::{
        StatusCardState, default_model_for_provider, low_mic_warning, provider_needs_key, validate_ui_run,
    };

    let _single = match win::tray::SingleInstance::acquire() {
        Ok(s) => s,
        Err(e) => {
            gui_error(&e, show_popup);
            return 1;
        }
    };
    let dir = match win::storage::data_dir() {
        Ok(d) => d,
        Err(e) => {
            gui_error(&e, show_popup);
            return 1;
        }
    };
    if let Err(e) = win::storage::ensure_private_dir(&dir) {
        gui_error(&e, show_popup);
        return 1;
    }
    let settings_path = dir.join("settings.json");
    let mut settings = match Settings::load(&settings_path) {
        Ok(s) => s,
        Err(e) => {
            gui_error(&e, show_popup);
            return 1;
        }
    };
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let Some(val) = it.next() else {
            gui_error(&format!("{flag} needs a value"), show_popup);
            return 2;
        };
        match flag.as_str() {
            "--brain" => settings.brain_url = val.clone(),
            "--provider" => settings.provider = val.clone(),
            "--model" => settings.model = val.clone(),
            other => {
                gui_error(&format!("unknown tray argument: {other}"), show_popup);
                return 2;
            }
        }
    }
    if let Err(e) = settings.validate() {
        gui_error(&e, show_popup);
        return 2;
    }

    if let Err(e) = win::brain::check_python_present(&settings.brain_url, &settings.provider, &settings.model) {
        gui_error(&e, show_popup);
        return 1;
    }

    let requested_ptt = match freefall_client_core::ptt::PttBinding::parse(&settings.ptt_shortcut) {
        Ok(b) => b,
        Err(e) => {
            gui_error(&format!("invalid ptt_shortcut: {e}"), show_popup);
            return 2;
        }
    };
    let ptt_check = win::monitor::detect_ptt_conflicts(requested_ptt);
    for w in &ptt_check.warnings {
        eprintln!("ptt warning: {w}");
    }
    let effective_ptt = ptt_check.effective;
    eprintln!("ptt active: {}", effective_ptt.display());

    let monitor = match win::monitor::Monitor::start_with_ptt(effective_ptt) {
        Ok(m) => Arc::new(m),
        Err(e) => {
            gui_error(&e, show_popup);
            return 1;
        }
    };
    let stop_event = monitor.stop_event();
    let wake_event = monitor.wake_event();
    let stop_req = Arc::new(AtomicBool::new(false));
    let quit_req = Arc::new(AtomicBool::new(false));
    let open_req = Arc::new(AtomicBool::new(false));

    let open_req1 = Arc::clone(&open_req);
    let wake_ev0 = Arc::clone(&wake_event);
    let on_open = move || {
        open_req1.store(true, Ordering::SeqCst);
        wake_ev0.signal();
    };

    let stop_ev1 = Arc::clone(&stop_event);
    let wake_ev1 = Arc::clone(&wake_event);
    let stop_req1 = Arc::clone(&stop_req);
    let on_stop = move || {
        stop_req1.store(true, Ordering::SeqCst);
        stop_ev1.signal();
        wake_ev1.signal();
    };

    let stop_ev2 = Arc::clone(&stop_event);
    let wake_ev2 = Arc::clone(&wake_event);
    let quit_req2 = Arc::clone(&quit_req);
    let on_quit = move || {
        quit_req2.store(true, Ordering::SeqCst);
        stop_ev2.signal();
        wake_ev2.signal();
    };

    let tray = match win::tray::TrayHandle::start_with_open(
        TrayState::Idle,
        "starting brain".into(),
        on_open,
        on_stop,
        on_quit,
    ) {
        Ok(t) => Arc::new(t),
        Err(e) => {
            gui_error(&e, show_popup);
            return 1;
        }
    };

    let idle_detail = Arc::new(Mutex::new("starting brain".to_string()));
    let store = win::secrets::CredentialStore;
    let initial_model = if settings.model.trim().is_empty() {
        default_model_for_provider(&settings.provider).to_string()
    } else {
        settings.model.clone()
    };
    let initial_stt = effective_stt_for(&settings);
    let initial_snapshot = win::window::UiSnapshot {
        provider: settings.provider.clone(),
        model: initial_model,
        disclosure_accepted: settings.disclosure_accepted,
        disclosure_summary: disclosure_summary(&settings.provider, &initial_stt),
        key_status: key_status_for_provider(&settings.provider, &store),
        apps: win::probe::list_selectable_apps(),
        tray_state: TrayState::Idle,
        header_detail: "starting brain".into(),
        status: StatusCardState {
            heard: String::new(),
            doing: "Ready".into(),
            result: if settings.disclosure_accepted {
                "Hold Ctrl+Space to speak, or type a command above + Enter (Practice mode clicks nothing).".into()
            } else {
                "Step 1: Choose an AI provider (or Demo) and click Accept above.".into()
            },
            warning: None,
        },
        models_list: Vec::new(),
        running_task: false,
    };

    let (cmd_tx, cmd_rx) = mpsc::channel::<win::window::UiCommand>();
    let ui = match win::window::MainWindow::start(
        initial_snapshot,
        !settings.disclosure_accepted,
        Some(Arc::clone(&wake_event)),
        move |cmd| {
            let _ = cmd_tx.send(cmd);
        },
    ) {
        Ok(w) => Arc::new(w),
        Err(e) => {
            gui_error(&e, show_popup);
            return 1;
        }
    };

    let mut supervisor: Option<win::brain::BrainSupervisor> = None;
    start_supervisor_if_ready(&mut supervisor, &settings, &tray, &ui, &idle_detail);

    struct LogOnlyEscStub;
    impl freefall_client_core::ptt::SingleEscHandler for LogOnlyEscStub {
        fn clear_drawings(&mut self) {
            eprintln!("single-esc: clear drawings (stub)");
        }
        fn stop_speech(&mut self) {
            eprintln!("single-esc: stop speech (stub)");
        }
    }
    let mut esc_stub = LogOnlyEscStub;
    let mut paused = false;
    // Lazy microphone stream: None when idle (no audio thread, no mic DLLs loaded).
    let mut active_mic: Option<win::audio::WasapiCapture> = None;
    let mut mic_buffer = audio_cli::BoundedAudioBuffer::default();
    let mut active_mode = Mode::DryRun;
    let mut active_target_binding: Option<freefall_client_core::privacy::TargetBinding> = None;
    let mut active_target_label: Option<String> = None;
    let aux_busy = Arc::new(AtomicBool::new(false));
    let active_run_busy = Arc::new(AtomicBool::new(false));
    let mut active_run_cancel: Option<Arc<AtomicBool>> = None;
    let mut active_run_join: Option<std::thread::JoinHandle<()>> = None;

    loop {
        if quit_req.load(Ordering::SeqCst) {
            break;
        }
        if open_req.swap(false, Ordering::SeqCst) {
            ui.show();
        }
        if !active_run_busy.load(Ordering::SeqCst)
            && let Some(j) = active_run_join.take()
        {
            let _ = j.join();
            active_run_cancel = None;
        }

        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                win::window::UiCommand::RefreshApps => {
                    ui.post_update(win::window::UiUpdate::SetApps(win::probe::list_selectable_apps()));
                }
                win::window::UiCommand::RefreshModels { provider } => {
                    if aux_busy.swap(true, Ordering::SeqCst) {
                        continue;
                    }
                    let busy_flag = Arc::clone(&aux_busy);
                    let ui_w = Arc::clone(&ui);
                    let wake_w = Arc::clone(&wake_event);
                    let _ = std::thread::Builder::new()
                        .name("windowsfall-models".into())
                        .spawn(move || {
                            let is_local = provider_by_name(&provider).vendor == "ollama";
                            let res = if is_local {
                                win::brain::query_ollama_models()
                            } else {
                                win::brain::fetch_catalog_models(&provider, true)
                            };
                            match res {
                                Ok(list) => {
                                    let note = if is_local {
                                        if list.is_empty() {
                                            "Ollama is running with 0 models installed.".into()
                                        } else {
                                            format!(
                                                "{} Ollama model(s) loaded (vision requires a vision model such as qwen2.5vl).",
                                                list.len()
                                            )
                                        }
                                    } else {
                                        format!("Loaded {} model(s) for {provider}.", list.len())
                                    };
                                    ui_w.post_update(win::window::UiUpdate::SetModels {
                                        models: list,
                                        status_note: Some(note),
                                    });
                                }
                                Err(err) => {
                                    ui_w.post_update(win::window::UiUpdate::SetStatus {
                                        status: StatusCardState {
                                            heard: String::new(),
                                            doing: "Model refresh".into(),
                                            result: err,
                                            warning: None,
                                        },
                                        tray_state: TrayState::Idle,
                                        header_detail: "model refresh".into(),
                                        running_task: false,
                                    });
                                }
                            }
                            busy_flag.store(false, Ordering::SeqCst);
                            wake_w.signal();
                        });
                }
                win::window::UiCommand::SelectProvider { provider, model }
                | win::window::UiCommand::ApplyModel { provider, model } => {
                    let prev_provider = settings.provider.clone();
                    let prev_model = settings.model.clone();
                    settings.provider = provider;
                    settings.model = model;
                    if let Err(e) = settings.validate() {
                        settings.provider = prev_provider;
                        settings.model = prev_model;
                        ui.post_update(win::window::UiUpdate::SetStatus {
                            status: StatusCardState {
                                heard: String::new(),
                                doing: "Validation".into(),
                                result: e,
                                warning: None,
                            },
                            tray_state: TrayState::Idle,
                            header_detail: "invalid selection".into(),
                            running_task: false,
                        });
                        continue;
                    }
                    let _ = settings.save_atomic(&settings_path);
                    let ks = key_status_for_provider(&settings.provider, &store);
                    ui.post_update(win::window::UiUpdate::SetKeyStatus(ks));
                    ui.post_update(win::window::UiUpdate::SetConsent {
                        accepted: settings.disclosure_accepted,
                        summary: disclosure_summary(&settings.provider, &effective_stt_for(&settings)),
                        status_note: format!("Selected {} ({}).", settings.provider, settings.model),
                    });
                    paused = false;
                    let _ = monitor.clear_stop();
                    start_supervisor_if_ready(&mut supervisor, &settings, &tray, &ui, &idle_detail);
                }
                win::window::UiCommand::SaveKey { provider, mut key } => {
                    let Some(env_name) = provider_by_name(&provider).key_env else {
                        freefall_client_core::secrets::zero_string(&mut key);
                        continue;
                    };
                    let save_res = SecretValue::new(&key).and_then(|sv| store.set(env_name, &sv));
                    freefall_client_core::secrets::zero_string(&mut key);
                    match save_res {
                        Ok(()) => {
                            settings.provider = provider;
                            let _ = settings.save_atomic(&settings_path);
                            ui.post_update(win::window::UiUpdate::SetKeyStatus(
                                "Saved in Credential Manager".into(),
                            ));
                            ui.post_update(win::window::UiUpdate::SetStatus {
                                status: StatusCardState {
                                    heard: String::new(),
                                    doing: "API key saved".into(),
                                    result: format!("Saved {env_name} safely in Windows Credential Manager."),
                                    warning: None,
                                },
                                tray_state: TrayState::Idle,
                                header_detail: "starting brain".into(),
                                running_task: false,
                            });
                            paused = false;
                            let _ = monitor.clear_stop();
                            start_supervisor_if_ready(&mut supervisor, &settings, &tray, &ui, &idle_detail);
                        }
                        Err(e) => {
                            ui.post_update(win::window::UiUpdate::SetStatus {
                                status: StatusCardState {
                                    heard: String::new(),
                                    doing: "Save key failed".into(),
                                    result: redact(&e, &[]),
                                    warning: None,
                                },
                                tray_state: TrayState::Idle,
                                header_detail: "key error".into(),
                                running_task: false,
                            });
                        }
                    }
                }
                win::window::UiCommand::DeleteKey { provider } => {
                    let Some(env_name) = provider_by_name(&provider).key_env else {
                        continue;
                    };
                    match store.delete(env_name) {
                        Ok(_deleted) => {
                            ui.post_update(win::window::UiUpdate::SetKeyStatus("Not saved yet".into()));
                            ui.post_update(win::window::UiUpdate::SetStatus {
                                status: StatusCardState {
                                    heard: String::new(),
                                    doing: "API key deleted".into(),
                                    result: format!("Removed {env_name} from Windows Credential Manager."),
                                    warning: None,
                                },
                                tray_state: TrayState::Idle,
                                header_detail: "key removed".into(),
                                running_task: false,
                            });
                            start_supervisor_if_ready(&mut supervisor, &settings, &tray, &ui, &idle_detail);
                        }
                        Err(e) => {
                            ui.post_update(win::window::UiUpdate::SetKeyStatus(format!(
                                "Delete error: {}",
                                redact(&e, &[])
                            )));
                        }
                    }
                }
                win::window::UiCommand::TestKey {
                    provider,
                    model,
                    mut unsaved_key,
                } => {
                    if aux_busy.swap(true, Ordering::SeqCst) {
                        freefall_client_core::secrets::zero_string(&mut unsaved_key);
                        continue;
                    }
                    ui.post_update(win::window::UiUpdate::SetStatus {
                        status: StatusCardState {
                            heard: String::new(),
                            doing: format!("Testing {provider} key (one tiny request)..."),
                            result: "Contacting provider...".into(),
                            warning: None,
                        },
                        tray_state: TrayState::Thinking,
                        header_detail: "testing key".into(),
                        running_task: false,
                    });
                    let busy_flag = Arc::clone(&aux_busy);
                    let ui_w = Arc::clone(&ui);
                    let detail_w = Arc::clone(&idle_detail);
                    let wake_w = Arc::clone(&wake_event);
                    let _ = std::thread::Builder::new()
                        .name("windowsfall-key-test".into())
                        .spawn(move || {
                            let test_store = win::secrets::CredentialStore;
                            let opt_key = (!unsaved_key.is_empty()).then_some(unsaved_key.as_str());
                            let outcome = win::brain::test_provider_key(&provider, &model, &test_store, opt_key);
                            freefall_client_core::secrets::zero_string(&mut unsaved_key);
                            let msg = outcome.display_text();
                            let detail = detail_w.lock().map(|g| g.clone()).unwrap_or_default();
                            ui_w.post_update(win::window::UiUpdate::SetStatus {
                                status: StatusCardState {
                                    heard: String::new(),
                                    doing: "Key test finished".into(),
                                    result: msg,
                                    warning: None,
                                },
                                tray_state: TrayState::Idle,
                                header_detail: detail,
                                running_task: false,
                            });
                            busy_flag.store(false, Ordering::SeqCst);
                            wake_w.signal();
                        });
                }
                win::window::UiCommand::ShowGeminiHelp => {
                    ui.post_update(win::window::UiUpdate::ShowInfoBox {
                        title: "Get a free Gemini API key".into(),
                        body: win::window::gemini_help_body().into(),
                    });
                }
                win::window::UiCommand::AcceptConsent { provider, model } => {
                    settings.provider = provider;
                    settings.model = model;
                    let stt_eff = effective_stt_for(&settings);
                    settings.disclosure_accepted = true;
                    settings.disclosure_providers = consent_recipients(&settings.provider, &stt_eff);
                    let _ = settings.save_atomic(&settings_path);
                    ui.post_update(win::window::UiUpdate::SetConsent {
                        accepted: true,
                        summary: disclosure_summary(&settings.provider, &stt_eff),
                        status_note: "Consent accepted. Hold Ctrl+Space to speak or type below.".into(),
                    });
                    if supervisor.is_none() || paused {
                        paused = false;
                        let _ = monitor.clear_stop();
                        start_supervisor_if_ready(&mut supervisor, &settings, &tray, &ui, &idle_detail);
                    }
                }
                win::window::UiCommand::RevokeConsent => {
                    settings.disclosure_accepted = false;
                    settings.disclosure_providers.clear();
                    let _ = settings.save_atomic(&settings_path);
                    if let Some(cancel) = &active_run_cancel {
                        cancel.store(true, Ordering::SeqCst);
                    }
                    stop_event.signal();
                    paused = true;
                    if let Some(mut sup) = supervisor.take() {
                        sup.stop();
                    }
                    tray.set_state(TrayState::Paused, "consent revoked");
                    ui.post_update(win::window::UiUpdate::SetConsent {
                        accepted: false,
                        summary: disclosure_summary(&settings.provider, &effective_stt_for(&settings)),
                        status_note: "Consent revoked — commands are paused until you click Accept.".into(),
                    });
                }
                win::window::UiCommand::ModeChanged {
                    mode,
                    target_binding,
                    target_label,
                } => {
                    active_mode = mode;
                    active_target_binding = target_binding;
                    active_target_label = target_label;
                }
                win::window::UiCommand::RunText {
                    provider,
                    model,
                    mode,
                    target_binding,
                    target_label,
                    text,
                } => {
                    let config_changed = settings.provider != provider || settings.model != model;
                    if config_changed {
                        let prev_p = settings.provider.clone();
                        let prev_m = settings.model.clone();
                        settings.provider = provider;
                        settings.model = model;
                        if let Err(e) = settings.validate() {
                            settings.provider = prev_p;
                            settings.model = prev_m;
                            ui.post_update(win::window::UiUpdate::SetStatus {
                                status: StatusCardState {
                                    heard: text,
                                    doing: "Validation".into(),
                                    result: e,
                                    warning: None,
                                },
                                tray_state: TrayState::Idle,
                                header_detail: "invalid model".into(),
                                running_task: false,
                            });
                            continue;
                        }
                        let _ = settings.save_atomic(&settings_path);
                    }
                    let (valid_mode, valid_target, clean_text) =
                        match validate_ui_run(&settings, mode, target_label.as_deref(), &text) {
                            Ok(v) => v,
                            Err(msg) => {
                                ui.post_update(win::window::UiUpdate::SetStatus {
                                    status: StatusCardState {
                                        heard: text,
                                        doing: "Cannot start".into(),
                                        result: msg,
                                        warning: None,
                                    },
                                    tray_state: TrayState::Idle,
                                    header_detail: "check setup".into(),
                                    running_task: false,
                                });
                                continue;
                            }
                        };
                    if freefall_client_core::ui::provider_needs_key(&settings.provider)
                        && provider_by_name(&settings.provider)
                            .key_env
                            .is_some_and(|env_name| matches!(store.get(env_name), Ok(None) | Err(_)))
                    {
                        ui.post_update(win::window::UiUpdate::SetStatus {
                            status: StatusCardState {
                                heard: clean_text,
                                doing: "API key required".into(),
                                result: format!(
                                    "Save your {} API key first (or switch Provider to Demo).",
                                    settings.provider
                                ),
                                warning: None,
                            },
                            tray_state: TrayState::Idle,
                            header_detail: "waiting for API key".into(),
                            running_task: false,
                        });
                        continue;
                    }
                    if active_run_busy.swap(true, Ordering::SeqCst) {
                        ui.post_update(win::window::UiUpdate::SetStatus {
                            status: StatusCardState {
                                heard: clean_text,
                                doing: "Busy".into(),
                                result: "A command is already running — wait or click Stop first.".into(),
                                warning: None,
                            },
                            tray_state: TrayState::Thinking,
                            header_detail: "busy".into(),
                            running_task: true,
                        });
                        continue;
                    }
                    if config_changed || supervisor.is_none() || paused || monitor.is_stopped() {
                        paused = false;
                        if !monitor.clear_stop() {
                            active_run_busy.store(false, Ordering::SeqCst);
                            ui.post_update(win::window::UiUpdate::SetStatus {
                                status: StatusCardState {
                                    heard: clean_text,
                                    doing: "Hooks unavailable".into(),
                                    result: "Global safety hooks lost; restart WindowsFall.".into(),
                                    warning: None,
                                },
                                tray_state: TrayState::Paused,
                                header_detail: "restart required".into(),
                                running_task: false,
                            });
                            continue;
                        }
                        start_supervisor_if_ready(&mut supervisor, &settings, &tray, &ui, &idle_detail);
                    }

                    ui.post_update(win::window::UiUpdate::ClearCommandBox);
                    let mode_label = if valid_mode == freefall_client_core::protocol::Mode::Background {
                        format!("Background ({})", valid_target.as_deref().unwrap_or("target"))
                    } else {
                        "Practice mode (dry-run)".into()
                    };
                    ui.post_update(win::window::UiUpdate::SetStatus {
                        status: StatusCardState {
                            heard: clean_text.clone(),
                            doing: format!("Running in {mode_label}..."),
                            result: "Waiting for brain response...".into(),
                            warning: None,
                        },
                        tray_state: TrayState::Thinking,
                        header_detail: mode_label.clone(),
                        running_task: true,
                    });
                    tray.set_state(TrayState::Thinking, clean_text.clone());

                    active_mode = valid_mode;
                    active_target_binding = target_binding;
                    active_target_label = valid_target.clone();
                    active_run_join = spawn_command_worker(
                        WorkerLaunch {
                            brain_url: settings.brain_url.clone(),
                            mode: valid_mode,
                            target_binding,
                            target_label: valid_target,
                            input: WorkerInput::Text(clean_text),
                            monitor: Arc::clone(&monitor),
                            quit_req: Arc::clone(&quit_req),
                            busy: Arc::clone(&active_run_busy),
                            tray: Arc::clone(&tray),
                            ui: Arc::clone(&ui),
                            idle_detail: Arc::clone(&idle_detail),
                            wake_event: Arc::clone(&wake_event),
                        },
                        &mut active_run_cancel,
                    );
                }
                win::window::UiCommand::Stop => {
                    if let Some(cancel) = &active_run_cancel {
                        cancel.store(true, Ordering::SeqCst);
                    }
                    stop_req.store(true, Ordering::SeqCst);
                    stop_event.signal();
                }
                win::window::UiCommand::Quit => {
                    if let Some(cancel) = &active_run_cancel {
                        cancel.store(true, Ordering::SeqCst);
                    }
                    quit_req.store(true, Ordering::SeqCst);
                    stop_event.signal();
                }
            }
        }

        if quit_req.load(Ordering::SeqCst) {
            break;
        }
        if !paused && (stop_req.swap(false, Ordering::SeqCst) || monitor.is_stopped()) {
            paused = true;
            if let Some(cancel) = &active_run_cancel {
                cancel.store(true, Ordering::SeqCst);
            }
            if let Some(mut mic) = active_mic.take() {
                freefall_client_core::audio::AudioSource::stop(&mut mic);
            }
            freefall_client_core::audio::AudioSource::stop(&mut mic_buffer);
            if let Some(mut sup) = supervisor.take() {
                sup.stop();
            }
            tray.set_state(TrayState::Paused, "stopped");
            ui.post_update(win::window::UiUpdate::SetStatus {
                status: StatusCardState {
                    heard: String::new(),
                    doing: "Stopped".into(),
                    result: "Stopped by user (Esc twice or Stop). Run a command or save settings to resume.".into(),
                    warning: None,
                },
                tray_state: TrayState::Paused,
                header_detail: "stopped".into(),
                running_task: false,
            });
            continue;
        }
        if monitor.take_single_esc_count() > 0 {
            if let Some(mut mic) = active_mic.take() {
                freefall_client_core::audio::AudioSource::stop(&mut mic);
            }
            freefall_client_core::audio::AudioSource::stop(&mut mic_buffer);
            freefall_client_core::ptt::handle_single_esc(&mut esc_stub);
        }
        let ptt_flags = monitor.poll_ptt();
        if !paused && ptt_flags != 0 {
            if monitor.is_ptt_held() {
                if active_run_busy.load(Ordering::SeqCst) {
                    ui.post_update(win::window::UiUpdate::SetStatus {
                        status: StatusCardState {
                            heard: String::new(),
                            doing: "Busy".into(),
                            result: "Wait for the current command to finish or click Stop first.".into(),
                            warning: None,
                        },
                        tray_state: TrayState::Thinking,
                        header_detail: "busy".into(),
                        running_task: true,
                    });
                } else if let Err(err) = check_audio_consent(&settings) {
                    eprintln!("ptt audio refused: {err}");
                    ui.show();
                    ui.post_update(win::window::UiUpdate::SetStatus {
                        status: StatusCardState {
                            heard: String::new(),
                            doing: "Consent needed".into(),
                            result: "Click Accept above first before using Ctrl+Space voice commands.".into(),
                            warning: None,
                        },
                        tray_state: TrayState::Idle,
                        header_detail: "consent required".into(),
                        running_task: false,
                    });
                    tray.set_state(TrayState::Idle, "consent required: accept in WindowsFall window");
                } else if active_mode == Mode::Background && active_target_binding.is_none() {
                    ui.post_update(win::window::UiUpdate::SetStatus {
                        status: StatusCardState {
                            heard: String::new(),
                            doing: "Pick Target app".into(),
                            result: "Pick an open app in Target app first (or switch to Practice mode).".into(),
                            warning: None,
                        },
                        tray_state: TrayState::Idle,
                        header_detail: "pick target app".into(),
                        running_task: false,
                    });
                } else if provider_needs_key(&settings.provider)
                    && provider_by_name(&settings.provider)
                        .key_env
                        .is_some_and(|env_name| matches!(store.get(env_name), Ok(None) | Err(_)))
                {
                    ui.post_update(win::window::UiUpdate::SetStatus {
                        status: StatusCardState {
                            heard: String::new(),
                            doing: "API key required".into(),
                            result: format!(
                                "Save your {} API key first (or switch Provider to Demo).",
                                settings.provider
                            ),
                            warning: None,
                        },
                        tray_state: TrayState::Idle,
                        header_detail: "waiting for API key".into(),
                        running_task: false,
                    });
                } else if effective_stt_for(&settings).is_empty() {
                    ui.post_update(win::window::UiUpdate::SetStatus {
                        status: StatusCardState {
                            heard: String::new(),
                            doing: "Speech-to-text unavailable".into(),
                            result: "Pick Gemini (uses your Gemini key) or type your command below.".into(),
                            warning: None,
                        },
                        tray_state: TrayState::Idle,
                        header_detail: "no voice stt".into(),
                        running_task: false,
                    });
                } else {
                    mic_buffer = audio_cli::BoundedAudioBuffer::default();
                    let dev = (!settings.audio_device.is_empty()).then_some(settings.audio_device.as_str());
                    match win::audio::WasapiCapture::start(dev) {
                        Ok(cap) => {
                            active_mic = Some(cap);
                            tray.set_state(TrayState::Listening, "Ctrl+Space held — speak now");
                            ui.post_update(win::window::UiUpdate::SetStatus {
                                status: StatusCardState {
                                    heard: String::new(),
                                    doing: "Listening (Ctrl+Space held)...".into(),
                                    result: "Speak your command now, then release Ctrl+Space.".into(),
                                    warning: None,
                                },
                                tray_state: TrayState::Listening,
                                header_detail: "listening".into(),
                                running_task: true,
                            });
                        }
                        Err(err) => {
                            eprintln!("ptt audio error: {err}");
                            tray.set_state(TrayState::Idle, err.to_string());
                            ui.post_update(win::window::UiUpdate::SetStatus {
                                status: StatusCardState {
                                    heard: String::new(),
                                    doing: "Microphone error".into(),
                                    result: err.to_string(),
                                    warning: None,
                                },
                                tray_state: TrayState::Idle,
                                header_detail: "mic error".into(),
                                running_task: false,
                            });
                        }
                    }
                }
            } else if let Some(mut mic) = active_mic.take() {
                drain_mic_into(&mic, &mut mic_buffer);
                freefall_client_core::audio::AudioSource::stop(&mut mic);
                drain_mic_into(&mic, &mut mic_buffer);
                drop(mic);
                let mut captured = std::mem::take(&mut mic_buffer);
                let peak = captured.peak_dbfs();
                let mic_warn = low_mic_warning(peak).map(str::to_string);
                if captured.is_empty() {
                    let d = idle_detail.lock().map(|g| g.clone()).unwrap_or_default();
                    tray.set_state(TrayState::Idle, d.clone());
                    ui.post_update(win::window::UiUpdate::SetStatus {
                        status: StatusCardState {
                            heard: String::new(),
                            doing: "Ready".into(),
                            result: "Too short — hold Ctrl+Space while speaking your command.".into(),
                            warning: mic_warn,
                        },
                        tray_state: TrayState::Idle,
                        header_detail: d,
                        running_task: false,
                    });
                } else if active_run_busy.swap(true, Ordering::SeqCst) {
                    freefall_client_core::audio::AudioSource::stop(&mut captured);
                } else {
                    tray.set_state(TrayState::Thinking, "understanding voice command");
                    ui.post_update(win::window::UiUpdate::SetStatus {
                        status: StatusCardState {
                            heard: "(sending voice...)".into(),
                            doing: "Understanding what you said...".into(),
                            result: "Transcribing speech & reading screen...".into(),
                            warning: mic_warn,
                        },
                        tray_state: TrayState::Thinking,
                        header_detail: "thinking".into(),
                        running_task: true,
                    });
                    active_run_join = spawn_command_worker(
                        WorkerLaunch {
                            brain_url: settings.brain_url.clone(),
                            mode: active_mode,
                            target_binding: active_target_binding,
                            target_label: active_target_label.clone(),
                            input: WorkerInput::Voice {
                                source: captured,
                                pointer: win::probe::cursor_pos(),
                            },
                            monitor: Arc::clone(&monitor),
                            quit_req: Arc::clone(&quit_req),
                            busy: Arc::clone(&active_run_busy),
                            tray: Arc::clone(&tray),
                            ui: Arc::clone(&ui),
                            idle_detail: Arc::clone(&idle_detail),
                            wake_event: Arc::clone(&wake_event),
                        },
                        &mut active_run_cancel,
                    );
                }
            } else {
                let d = idle_detail.lock().map(|g| g.clone()).unwrap_or_default();
                tray.set_state(TrayState::Idle, d);
            }
        }
        if let Some(mic) = active_mic.as_mut() {
            drain_mic_into(mic, &mut mic_buffer);
        }
        let wait_ms = if active_mic.is_some() { 80 } else { 1000 };
        let _ = monitor.wait_for_wake(Duration::from_millis(wait_ms));
    }
    if let Some(cancel) = &active_run_cancel {
        cancel.store(true, Ordering::SeqCst);
    }
    if let Some(mut mic) = active_mic.take() {
        freefall_client_core::audio::AudioSource::stop(&mut mic);
    }
    freefall_client_core::audio::AudioSource::stop(&mut mic_buffer);
    if let Some(j) = active_run_join.take() {
        let _ = j.join();
    }
    if let Some(mut sup) = supervisor.take() {
        sup.stop();
    }
    drop(ui);
    drop(tray);
    drop(monitor);
    0
}

#[cfg(not(windows))]
fn run_tray_cli(_: &[String]) -> i32 {
    eprintln!("WindowsFall tray mode is available on Windows only");
    2
}

#[cfg(windows)]
fn run_open_cli(args: &[String]) -> i32 {
    use freefall_client_core::backend::Opener;
    use freefall_client_core::open::OPEN_TIMEOUT;
    use freefall_client_core::protocol::Mode;

    let mut target: Option<String> = None;
    let mut mode = Mode::DryRun;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--mode" => {
                let Some(v) = args.get(i + 1) else {
                    eprintln!("missing value for --mode");
                    return 2;
                };
                mode = match v.as_str() {
                    "dry-run" => Mode::DryRun,
                    "background" => Mode::Background,
                    "guide" => Mode::Guide,
                    "drive" => Mode::Drive,
                    other => {
                        eprintln!("unknown mode: {other}");
                        return 2;
                    }
                };
                i += 2;
            }
            other if target.is_none() => {
                target = Some(other.to_string());
                i += 1;
            }
            other => {
                eprintln!("unexpected argument: {other}");
                return 2;
            }
        }
    }
    let Some(name) = target else {
        eprintln!("usage: windowsfall open <name|url> [--mode dry-run|background|drive|guide]");
        return 2;
    };
    let mut opener = win::open::WinOpener;
    match opener.open(&name, mode, OPEN_TIMEOUT) {
        Ok(out) => {
            println!(
                "ok via={} target={} hwnd={:?} pid={:?} focus_moved={:?}",
                out.via, out.target, out.hwnd, out.pid, out.focus_moved
            );
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

#[cfg(not(windows))]
fn run_open_cli(_: &[String]) -> i32 {
    eprintln!("WindowsFall open is available on Windows only");
    2
}

#[cfg(windows)]
fn real(a: &Args, output: impl FnMut(String)) -> Result<(), String> {
    win::init()?;
    let target = a.private.as_deref().map(win::find_target).transpose()?;
    let monitor = win::monitor::Monitor::start()?;
    let backends = win::backends_with_stop(target, Some(monitor.stop_event()))?;
    let hooks = RunHooks {
        // Unused without --private (full screen binds nothing).
        target: target.unwrap_or(FAKE_TARGET),
        // The session owns the monitor; the hooks come off when it ends.
        user_events: Box::new(move || monitor.drain()),
    };
    runner::run_with_output(CLIENT_NAME, a, backends, hooks, output)
}

#[cfg(not(windows))]
fn real(_: &Args, _: impl FnMut(String)) -> Result<(), String> {
    let _ = RunHooks {
        target: FAKE_TARGET,
        user_events: Box::new(Vec::new),
    };
    Err("the real Windows backends run on Windows only; use --fake here".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_disclosure_names_what_is_shared() {
        let full = runner::parse_args(&["--fake".to_string()]).unwrap();
        assert!(disclosure(&full).contains("full screen"));
        assert!(disclosure(&full).contains("Esc twice"));
        assert!(
            disclosure(&full).contains("running as administrator has focus"),
            "the hooks' known gap is said"
        );
        let private = runner::parse_args(&["--private".to_string(), "notepad".to_string()]).unwrap();
        assert!(disclosure(&private).contains("only the windows of notepad"));
    }

    #[test]
    fn real_backends_say_where_they_run() {
        #[cfg(not(windows))]
        assert!(
            real(&runner::parse_args(&[]).unwrap(), |_| {})
                .unwrap_err()
                .contains("Windows only")
        );
    }
}
