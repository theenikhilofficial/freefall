//! The user-input monitor: WH_KEYBOARD_LL and WH_MOUSE_LL on a thread of its
//! own with a message loop. Hook callbacks do only atomics, a non-blocking
//! `try_lock` push into a bounded queue, and `SetEvent` — zero allocations,
//! zero blocking. Esc twice stops everything; single Esc raises an atomic
//! notification handled off-thread; optional PTT detects hold/release while
//! passing all other keys (normal typing, `Ctrl+C`/`V`, modifiers) through.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use freefall_client_core::ptt::{ConflictCheck, LayoutToggleState, PttBinding, check_ptt_conflicts};
use freefall_client_core::safety::{EVENT_TAG, UserEvent, UserEventKind};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HINSTANCE, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::Threading::{CreateEventW, GetCurrentThreadId, ResetEvent, SetEvent, WaitForSingleObject};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayoutList, HKL};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, MSG,
    MSLLHOOKSTRUCT, PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_QUIT,
};
use windows::core::{PCWSTR, w};

use crate::hooks::{self, AtomicKillSwitch, AtomicPttDetector, EventQueue, PTT_FLAG_DOWN, PTT_FLAG_UP, Pumped};

/// Manual-reset Win32 event signaled immediately inside the hook thread on
/// Esc twice or hook failure, so blocked threads can wake without polling.
pub struct StopEvent(HANDLE);

// SAFETY: a Win32 event HANDLE is safe to signal, wait on, and share across threads.
unsafe impl Send for StopEvent {}
unsafe impl Sync for StopEvent {}

impl StopEvent {
    #[cfg(test)]
    pub(crate) fn new_for_test() -> Result<Self, String> {
        Self::new()
    }

    fn new() -> Result<Self, String> {
        // SAFETY: anonymous manual-reset event, initially non-signaled.
        let h = unsafe { CreateEventW(None, true, false, None) }.map_err(|e| format!("monitor: stop event: {e}"))?;
        Ok(StopEvent(h))
    }

    fn new_auto_reset() -> Result<Self, String> {
        // SAFETY: anonymous auto-reset event, initially non-signaled.
        let h = unsafe { CreateEventW(None, false, false, None) }.map_err(|e| format!("monitor: wake event: {e}"))?;
        Ok(StopEvent(h))
    }

    pub fn signal(&self) {
        // SAFETY: valid event handle owned by StopEvent.
        unsafe {
            let _ = SetEvent(self.0);
        }
    }

    pub fn wait(&self, timeout: Duration) -> bool {
        let ms = timeout.as_millis().min(u32::MAX as u128) as u32;
        // SAFETY: valid event handle owned by StopEvent.
        unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
    }

    pub fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for StopEvent {
    fn drop(&mut self) {
        // SAFETY: valid handle owned exclusively by this StopEvent allocation.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct SinkState {
    queue: Arc<Mutex<EventQueue>>,
    stop_event: Arc<StopEvent>,
    wake_event: Arc<StopEvent>,
}

static SINK: OnceLock<Mutex<Option<SinkState>>> = OnceLock::new();
/// Lock-free Esc-twice detector updated directly inside the hook callback.
static STOP_KILL: AtomicKillSwitch = AtomicKillSwitch::new();
/// Lock-free PTT hold/release detector updated directly inside `WH_KEYBOARD_LL`.
static PTT: AtomicPttDetector = AtomicPttDetector::new();
/// Count of single untagged Esc presses awaiting off-thread stub handling.
static SINGLE_ESC_COUNT: AtomicU64 = AtomicU64::new(0);
/// Highest observed hook callback duration in nanoseconds.
static MAX_CALLBACK_NS: AtomicU64 = AtomicU64::new(0);
/// Set when GetMessageW fails on the hook thread (the hooks are gone).
static LOST: AtomicBool = AtomicBool::new(false);
static CLOCK: OnceLock<Instant> = OnceLock::new();

fn now_duration() -> Duration {
    CLOCK.get().map(Instant::elapsed).unwrap_or(Duration::ZERO)
}

fn now() -> f64 {
    now_duration().as_secs_f64()
}

fn now_ms() -> u64 {
    now_duration().as_millis().min(u64::MAX as u128) as u64
}

fn record_callback_ns(started: Duration) {
    let elapsed_ns = now_duration().saturating_sub(started).as_nanos().min(u64::MAX as u128) as u64;
    MAX_CALLBACK_NS.fetch_max(elapsed_ns, Ordering::Relaxed);
}

fn signal_stop() {
    if let Some(sink) = SINK.get()
        && let Ok(guard) = sink.try_lock()
        && let Some(state) = guard.as_ref()
    {
        state.stop_event.signal();
        state.wake_event.signal();
    }
}

fn signal_wake() {
    if let Some(sink) = SINK.get()
        && let Ok(guard) = sink.try_lock()
        && let Some(state) = guard.as_ref()
    {
        state.wake_event.signal();
    }
}

/// Non-blocking forward into the bounded event queue (never blocks the hook).
fn forward(e: Option<UserEvent>) {
    let Some(e) = e else { return };
    let is_user_esc = e.tag != EVENT_TAG && matches!(e.kind, UserEventKind::KeyDown { escape: true });
    let tripped = STOP_KILL.observe(&e);
    if is_user_esc && !tripped {
        SINGLE_ESC_COUNT.fetch_add(1, Ordering::Release);
        signal_wake();
    }
    if tripped {
        signal_stop();
    }
    if let Some(sink) = SINK.get()
        && let Ok(guard) = sink.try_lock()
        && let Some(state) = guard.as_ref()
        && let Ok(mut q) = state.queue.try_lock()
    {
        q.push(e);
    }
}

unsafe extern "system" fn keyboard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let t0 = now_duration();
    let mut swallow = false;
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, lparam points to a KBDLLHOOKSTRUCT.
        let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let wp = wparam.0 as u32;
        let ms = t0.as_millis().min(u64::MAX as u128) as u64;
        let ptt_step = PTT.on_key(wp, k.vkCode, k.dwExtraInfo, ms);
        swallow = ptt_step.swallow;
        if ptt_step.event.is_some() {
            signal_wake();
        }
        forward(hooks::keyboard(wp, k.vkCode, k.dwExtraInfo, t0.as_secs_f64()));
    }
    record_callback_ns(t0);
    if swallow {
        // Explicit policy: swallow ONLY the configured PTT trigger key chord.
        return LRESULT(1);
    }
    // SAFETY: pass every non-PTT key unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let t0 = now_duration();
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, lparam points to an MSLLHOOKSTRUCT.
        let m = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        forward(hooks::mouse(wparam.0 as u32, m.dwExtraInfo, t0.as_secs_f64()));
    }
    record_callback_ns(t0);
    // SAFETY: never swallows mouse events.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Read a string value from `HKCU\Keyboard Layout\Toggle` if present.
fn read_toggle_value(name: PCWSTR) -> Option<String> {
    let mut buf = [0u16; 32];
    let mut bytes = (buf.len() * size_of::<u16>()) as u32;
    // SAFETY: reads a small HKCU REG_SZ value into a fixed stack buffer.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Keyboard Layout\\Toggle"),
            name,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if status.is_err() {
        return None;
    }
    let len_u16 = (bytes as usize / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..len_u16])
        .trim_end_matches('\0')
        .to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn has_cjk_ime_layout() -> bool {
    // SAFETY: queries installed keyboard layout handles into a stack buffer.
    let count = unsafe { GetKeyboardLayoutList(None) };
    if count <= 0 {
        return false;
    }
    let mut list = vec![HKL::default(); count.min(64) as usize];
    // SAFETY: `list` is a valid mutable slice capped at 64 entries for the OS query.
    let filled = unsafe { GetKeyboardLayoutList(Some(&mut list)) }.max(0) as usize;
    list.iter().take(filled).any(|hkl| {
        let primary_lang = (hkl.0 as usize) & 0x03FF;
        // 0x04 = Chinese, 0x11 = Japanese, 0x12 = Korean (Ctrl+Space commonly toggles IME).
        matches!(primary_lang, 0x04 | 0x11 | 0x12)
    })
}

/// Inspect Windows input-language hotkeys and installed IME layouts for PTT conflicts.
pub fn detect_ptt_conflicts(requested: PttBinding) -> ConflictCheck {
    let state = LayoutToggleState {
        input_hotkey: read_toggle_value(w!("Hotkey")),
        language_hotkey: read_toggle_value(w!("Language Hotkey")),
        layout_hotkey: read_toggle_value(w!("Layout Hotkey")),
        has_cjk_ime: has_cjk_ime_layout(),
    };
    check_ptt_conflicts(requested, &state)
}

pub struct Monitor {
    queue: Arc<Mutex<EventQueue>>,
    stop_event: Arc<StopEvent>,
    wake_event: Arc<StopEvent>,
    ptt_hwnd: AtomicIsize,
    stop_reported: AtomicBool,
    thread: u32,
    join: Option<JoinHandle<()>>,
}

impl Monitor {
    /// Install both hooks with PTT disabled (default for CLI/e2e runs).
    pub fn start() -> Result<Monitor, String> {
        Self::start_inner(None)
    }

    /// Install both hooks with push-to-talk detection enabled on the hook thread.
    pub fn start_with_ptt(binding: PttBinding) -> Result<Monitor, String> {
        Self::start_inner(Some(binding))
    }

    fn start_inner(ptt: Option<PttBinding>) -> Result<Monitor, String> {
        let _ = CLOCK.get_or_init(Instant::now);
        let queue = Arc::new(Mutex::new(EventQueue::default()));
        let stop_event = Arc::new(StopEvent::new()?);
        let wake_event = Arc::new(StopEvent::new_auto_reset()?);
        STOP_KILL.reset();
        PTT.configure(ptt);
        SINGLE_ESC_COUNT.store(0, Ordering::Release);
        MAX_CALLBACK_NS.store(0, Ordering::Release);
        LOST.store(false, Ordering::SeqCst);
        let sink = SINK.get_or_init(|| Mutex::new(None));
        *sink.lock().map_err(|_| "monitor: poisoned")? = Some(SinkState {
            queue: Arc::clone(&queue),
            stop_event: Arc::clone(&stop_event),
            wake_event: Arc::clone(&wake_event),
        });
        let (ready_tx, ready_rx) = channel::<Result<u32, String>>();
        let join = std::thread::Builder::new()
            .name("windowsfall-input-monitor".into())
            .spawn(move || {
                // SAFETY: hooks are installed and removed on this thread, which
                // runs the message loop they need.
                unsafe {
                    let module = GetModuleHandleW(None).ok().map(|m| HINSTANCE(m.0));
                    let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), module, 0);
                    let ms = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), module, 0);
                    let (kb, ms) = match (kb, ms) {
                        (Ok(kb), Ok(ms)) => (kb, ms),
                        (kb, ms) => {
                            if let Ok(h) = kb {
                                let _ = UnhookWindowsHookEx(h);
                            }
                            if let Ok(h) = ms {
                                let _ = UnhookWindowsHookEx(h);
                            }
                            let _ = ready_tx.send(Err("monitor: cannot install the low-level hooks".into()));
                            return;
                        }
                    };
                    let _ = ready_tx.send(Ok(GetCurrentThreadId()));
                    let mut msg = MSG::default();
                    loop {
                        match hooks::pumped(GetMessageW(&mut msg, None, 0, 0).0) {
                            Pumped::Message => {
                                let _ = TranslateMessage(&msg);
                                DispatchMessageW(&msg);
                            }
                            Pumped::Quit => break,
                            Pumped::Failed => {
                                // Never spin on -1: end the loop and stop the session.
                                STOP_KILL.trigger();
                                LOST.store(true, Ordering::SeqCst);
                                signal_stop();
                                break;
                            }
                        }
                    }
                    let _ = UnhookWindowsHookEx(kb);
                    let _ = UnhookWindowsHookEx(ms);
                }
            })
            .map_err(|e| format!("monitor: {e}"))?;
        let thread = ready_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "monitor: hook thread did not start")??;
        Ok(Monitor {
            queue,
            stop_event,
            wake_event,
            ptt_hwnd: AtomicIsize::new(0),
            stop_reported: AtomicBool::new(false),
            thread,
            join: Some(join),
        })
    }

    /// Wait up to `timeout` for Esc-twice, single-Esc, PTT change, or tray wake.
    pub fn wait_for_wake(&self, timeout: Duration) -> bool {
        self.wake_event.wait(timeout)
    }

    /// Shared auto-reset wake event handle (signaled by hook or UI actions).
    pub fn wake_event(&self) -> Arc<StopEvent> {
        Arc::clone(&self.wake_event)
    }

    pub fn is_ptt_held(&self) -> bool {
        PTT.is_held()
    }

    /// Poll PTT transitions off the hook thread, also enforcing the 60 s
    /// stuck-key timeout and foreground-window focus-loss release.
    pub fn poll_ptt(&self) -> u8 {
        let mut flags = PTT.take_pending();
        if flags & PTT_FLAG_DOWN != 0 && flags & PTT_FLAG_UP == 0 {
            // SAFETY: reads current foreground HWND off the hook thread.
            let fg = unsafe { GetForegroundWindow().0 as isize };
            self.ptt_hwnd.store(fg, Ordering::Release);
        } else if PTT.is_held() {
            // SAFETY: reads current foreground HWND off the hook thread.
            let fg = unsafe { GetForegroundWindow().0 as isize };
            let start_fg = self.ptt_hwnd.load(Ordering::Acquire);
            let focus_lost = start_fg != 0 && fg != 0 && fg != start_fg && PTT.on_focus_lost();
            if focus_lost || PTT.check_timeout(now_ms()) {
                flags |= PTT.take_pending();
                self.ptt_hwnd.store(0, Ordering::Release);
            }
        } else if flags & PTT_FLAG_UP != 0 {
            self.ptt_hwnd.store(0, Ordering::Release);
        }
        flags
    }

    /// Drain pending untagged single-Esc count (handled off the hook thread).
    pub fn take_single_esc_count(&self) -> u64 {
        SINGLE_ESC_COUNT.swap(0, Ordering::AcqRel)
    }

    /// Highest hook callback duration observed since `start()` (nanoseconds).
    pub fn max_callback_ns(&self) -> u64 {
        MAX_CALLBACK_NS.load(Ordering::Relaxed)
    }

    /// True immediately after the hook thread sees Esc twice or fails,
    /// without waiting for `drain()` or the session thread.
    pub fn is_stopped(&self) -> bool {
        STOP_KILL.is_stopped()
    }

    /// Wait up to `timeout` for the hook thread to signal stop.
    pub fn wait_for_stop(&self, timeout: Duration) -> bool {
        self.stop_event.wait(timeout)
    }

    /// Shared handle signaled immediately on Esc twice or hook loss.
    pub fn stop_event(&self) -> Arc<StopEvent> {
        Arc::clone(&self.stop_event)
    }

    /// Re-arm the kill switch only after an explicit user action (such as clicking
    /// Run or applying config in the UI) when hooks are still healthy.
    pub fn clear_stop(&self) -> bool {
        if LOST.load(Ordering::SeqCst) {
            return false;
        }
        STOP_KILL.reset();
        self.stop_reported.store(false, Ordering::SeqCst);
        // SAFETY: manual-reset Win32 event handle owned by StopEvent.
        unsafe {
            let _ = ResetEvent(self.stop_event.0);
        }
        true
    }

    /// Everything the user did since the last call. If the hook thread died or
    /// the queue evicted an earlier Esc-twice latch, report it as pressed
    /// (fail-safe).
    pub fn drain(&self) -> Vec<UserEvent> {
        let mut events = self.queue.lock().map(|mut q| q.drain()).unwrap_or_default();
        let esc_count = events
            .iter()
            .filter(|e| e.tag != EVENT_TAG && matches!(e.kind, UserEventKind::KeyDown { escape: true }))
            .count();
        let lost = LOST.swap(false, Ordering::SeqCst);
        if lost || (STOP_KILL.is_stopped() && esc_count < 2 && !self.stop_reported.swap(true, Ordering::SeqCst)) {
            events.extend(hooks::hooks_lost(now()));
            self.stop_reported.store(true, Ordering::SeqCst);
        } else if esc_count >= 2 && STOP_KILL.is_stopped() {
            self.stop_reported.store(true, Ordering::SeqCst);
        }
        events
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        if let Some(sink) = SINK.get()
            && let Ok(mut g) = sink.lock()
        {
            *g = None;
        }
        // SAFETY: ends the hook thread's message loop; it unhooks itself.
        unsafe {
            let _ = PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_ptt_conflicts_reads_windows_state() {
        let check = detect_ptt_conflicts(PttBinding::default_binding());
        eprintln!(
            "ptt conflict check: effective={} fell_back={} warnings={:?}",
            check.effective.display(),
            check.fell_back,
            check.warnings
        );
        assert!(check.effective.vk != 0);
    }
}
