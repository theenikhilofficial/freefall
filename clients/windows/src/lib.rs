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
fn run_tray_cli_inner(args: &[String], show_popup: bool) -> i32 {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Duration;

    use freefall_client_core::brain::TrayState;
    use freefall_client_core::settings::Settings;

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
    let mut settings = match Settings::load(&dir.join("settings.json")) {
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

    let mut brain_cfg = match win::brain::BrainConfig::new(
        settings.brain_url.clone(),
        settings.provider.clone(),
        settings.model.clone(),
    ) {
        Ok(c) => c,
        Err(e) => {
            gui_error(&e, show_popup);
            return 1;
        }
    };
    brain_cfg.stt = settings.stt.clone();
    brain_cfg.stt_language = settings.voice_language.clone();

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
        Ok(m) => m,
        Err(e) => {
            gui_error(&e, show_popup);
            return 1;
        }
    };
    let stop_event = monitor.stop_event();
    let wake_event = monitor.wake_event();
    let stop_req = Arc::new(AtomicBool::new(false));
    let quit_req = Arc::new(AtomicBool::new(false));
    let wake = Arc::new((Mutex::new(false), Condvar::new()));

    let stop_ev1 = Arc::clone(&stop_event);
    let wake_ev1 = Arc::clone(&wake_event);
    let stop_req1 = Arc::clone(&stop_req);
    let wake1 = Arc::clone(&wake);
    let on_stop = move || {
        stop_req1.store(true, Ordering::SeqCst);
        stop_ev1.signal();
        wake_ev1.signal();
        let (lock, cv) = &*wake1;
        if let Ok(mut g) = lock.lock() {
            *g = true;
            cv.notify_all();
        }
    };

    let stop_ev2 = Arc::clone(&stop_event);
    let wake_ev2 = Arc::clone(&wake_event);
    let quit_req2 = Arc::clone(&quit_req);
    let wake2 = Arc::clone(&wake);
    let on_quit = move || {
        quit_req2.store(true, Ordering::SeqCst);
        stop_ev2.signal();
        wake_ev2.signal();
        let (lock, cv) = &*wake2;
        if let Ok(mut g) = lock.lock() {
            *g = true;
            cv.notify_all();
        }
    };

    let tray = match win::tray::TrayHandle::start(TrayState::Idle, "starting brain".into(), on_stop, on_quit) {
        Ok(t) => Arc::new(t),
        Err(e) => {
            gui_error(&e, show_popup);
            return 1;
        }
    };
    let idle_detail = Arc::new(Mutex::new("starting brain".to_string()));
    let tray_status = Arc::clone(&tray);
    let detail_status = Arc::clone(&idle_detail);
    let mut supervisor = Some(win::brain::BrainSupervisor::start(
        brain_cfg,
        Arc::new(win::secrets::CredentialStore),
        move |status| match status {
            win::brain::SupervisorStatus::Running { port, .. } => {
                let d = format!("brain ready on :{port}");
                if let Ok(mut g) = detail_status.lock() {
                    *g = d.clone();
                }
                tray_status.set_state(TrayState::Idle, d);
            }
            win::brain::SupervisorStatus::ExternalRunning(msg) => {
                if let Ok(mut g) = detail_status.lock() {
                    *g = msg.clone();
                }
                tray_status.set_state(TrayState::Idle, msg);
            }
            win::brain::SupervisorStatus::Error(msg) => {
                let _ = win::brain::write_startup_error(&msg);
                if let Ok(mut g) = detail_status.lock() {
                    *g = msg.clone();
                }
                tray_status.set_state(TrayState::Paused, msg);
            }
        },
    ));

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
    loop {
        if quit_req.load(Ordering::SeqCst) {
            break;
        }
        if !paused && (stop_req.swap(false, Ordering::SeqCst) || monitor.is_stopped()) {
            paused = true;
            if let Some(mut mic) = active_mic.take() {
                freefall_client_core::audio::AudioSource::stop(&mut mic);
            }
            if let Some(mut sup) = supervisor.take() {
                sup.stop();
            }
            tray.set_state(TrayState::Paused, "stopped");
            continue;
        }
        if monitor.take_single_esc_count() > 0 {
            if let Some(mut mic) = active_mic.take() {
                freefall_client_core::audio::AudioSource::stop(&mut mic);
            }
            freefall_client_core::ptt::handle_single_esc(&mut esc_stub);
        }
        let ptt_flags = monitor.poll_ptt();
        if !paused && ptt_flags != 0 {
            if monitor.is_ptt_held() {
                if let Err(err) = freefall_client_core::audio::check_audio_consent(&settings) {
                    eprintln!("ptt audio refused: {err}");
                    tray.set_state(TrayState::Idle, "consent required: run windowsfall consent accept");
                } else {
                    let dev = (!settings.audio_device.is_empty()).then_some(settings.audio_device.as_str());
                    match win::audio::WasapiCapture::start(dev) {
                        Ok(cap) => {
                            active_mic = Some(cap);
                            tray.set_state(TrayState::Listening, "push-to-talk");
                        }
                        Err(err) => {
                            eprintln!("ptt audio error: {err}");
                            tray.set_state(TrayState::Idle, err.to_string());
                        }
                    }
                }
            } else {
                if let Some(mut mic) = active_mic.take() {
                    freefall_client_core::audio::AudioSource::stop(&mut mic);
                }
                let d = idle_detail.lock().map(|g| g.clone()).unwrap_or_default();
                tray.set_state(TrayState::Idle, d);
            }
        }
        // Drain bounded chunks while held so memory stays flat (WS audio stream wires into popover in M9).
        if let Some(mic) = active_mic.as_mut() {
            let _ = mic.drain_chunks();
        }
        if paused {
            let (lock, cv) = &*wake;
            if let Ok(g) = lock.lock() {
                let _ = cv.wait_timeout(g, Duration::from_secs(1));
            }
        } else {
            let _ = monitor.wait_for_wake(Duration::from_secs(1));
        }
    }
    if let Some(mut mic) = active_mic.take() {
        freefall_client_core::audio::AudioSource::stop(&mut mic);
    }
    if let Some(mut sup) = supervisor.take() {
        sup.stop();
    }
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
