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

pub mod background;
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

/// The binary: `--fake` runs the fake backends on any OS; otherwise the real
/// Windows backends (Windows only).
pub fn main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("keys") => return run_keys_cli(&args[1..]),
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
fn run_tray_cli(args: &[String]) -> i32 {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Duration;

    use freefall_client_core::brain::TrayState;
    use freefall_client_core::settings::Settings;

    let _single = match win::tray::SingleInstance::acquire() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let dir = match win::storage::data_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    if let Err(e) = win::storage::ensure_private_dir(&dir) {
        eprintln!("{e}");
        return 1;
    }
    let mut settings = match Settings::load(&dir.join("settings.json")) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let Some(val) = it.next() else {
            eprintln!("{flag} needs a value");
            return 2;
        };
        match flag.as_str() {
            "--brain" => settings.brain_url = val.clone(),
            "--provider" => settings.provider = val.clone(),
            "--model" => settings.model = val.clone(),
            other => {
                eprintln!("unknown tray argument: {other}");
                return 2;
            }
        }
    }
    if let Err(e) = settings.validate() {
        eprintln!("{e}");
        return 2;
    }

    let brain_cfg = match win::brain::BrainConfig::new(settings.brain_url, settings.provider, settings.model) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };

    let requested_ptt = match freefall_client_core::ptt::PttBinding::parse(&settings.ptt_shortcut) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("invalid ptt_shortcut: {e}");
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
            eprintln!("{e}");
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
            eprintln!("{e}");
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
    loop {
        if quit_req.load(Ordering::SeqCst) {
            break;
        }
        if !paused && (stop_req.swap(false, Ordering::SeqCst) || monitor.is_stopped()) {
            paused = true;
            if let Some(mut sup) = supervisor.take() {
                sup.stop();
            }
            tray.set_state(TrayState::Paused, "stopped");
            continue;
        }
        if monitor.take_single_esc_count() > 0 {
            freefall_client_core::ptt::handle_single_esc(&mut esc_stub);
        }
        let ptt_flags = monitor.poll_ptt();
        if !paused && ptt_flags != 0 {
            if monitor.is_ptt_held() {
                tray.set_state(TrayState::Listening, "push-to-talk");
            } else {
                let d = idle_detail.lock().map(|g| g.clone()).unwrap_or_default();
                tray.set_state(TrayState::Idle, d);
            }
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
