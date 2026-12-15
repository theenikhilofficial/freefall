//! The user-input monitor: WH_KEYBOARD_LL and WH_MOUSE_LL on a thread of its
//! own with a message loop. Every event is passed on (CallNextHookEx); a copy
//! goes to the session through a channel, via [`crate::hooks`]. Esc twice
//! stops everything; other user input while the agent works takes over.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use freefall_client_core::safety::{EVENT_TAG, UserEvent, UserEventKind};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HINSTANCE, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateEventW, GetCurrentThreadId, SetEvent, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT, PostThreadMessageW,
    SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_QUIT,
};

use crate::hooks::{self, AtomicKillSwitch, EventQueue, Pumped};

/// Manual-reset Win32 event signaled immediately inside the hook thread on
/// Esc twice or hook failure, so blocked threads can wake without polling.
pub struct StopEvent(HANDLE);

// SAFETY: a Win32 event HANDLE is safe to signal, wait on, and share across threads.
unsafe impl Send for StopEvent {}
unsafe impl Sync for StopEvent {}

impl StopEvent {
    fn new() -> Result<Self, String> {
        // SAFETY: anonymous manual-reset event, initially non-signaled.
        let h = unsafe { CreateEventW(None, true, false, None) }.map_err(|e| format!("monitor: stop event: {e}"))?;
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
}

static SINK: OnceLock<Mutex<Option<SinkState>>> = OnceLock::new();
/// Lock-free Esc-twice detector updated directly inside the hook callback.
static STOP_KILL: AtomicKillSwitch = AtomicKillSwitch::new();
/// Set when GetMessageW fails on the hook thread (the hooks are gone).
static LOST: AtomicBool = AtomicBool::new(false);
static CLOCK: OnceLock<Instant> = OnceLock::new();

fn now() -> f64 {
    CLOCK.get_or_init(Instant::now).elapsed().as_secs_f64()
}

fn signal_stop() {
    if let Some(sink) = SINK.get()
        && let Ok(guard) = sink.lock()
        && let Some(state) = guard.as_ref()
    {
        state.stop_event.signal();
    }
}

fn forward(e: Option<UserEvent>) {
    let Some(e) = e else { return };
    // Lock-free stop check first: never waits on the session thread or queue.
    let tripped = STOP_KILL.observe(&e);
    if let Some(sink) = SINK.get()
        && let Ok(guard) = sink.lock()
        && let Some(state) = guard.as_ref()
    {
        if tripped {
            state.stop_event.signal();
        }
        if let Ok(mut q) = state.queue.lock() {
            q.push(e);
        }
    }
}

unsafe extern "system" fn keyboard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, lparam points to a KBDLLHOOKSTRUCT.
        let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        forward(hooks::keyboard(wparam.0 as u32, k.vkCode, k.dwExtraInfo, now()));
    }
    // SAFETY: always pass the event on; the monitor never swallows input.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, lparam points to an MSLLHOOKSTRUCT.
        let m = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        forward(hooks::mouse(wparam.0 as u32, m.dwExtraInfo, now()));
    }
    // SAFETY: as above.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

pub struct Monitor {
    queue: Arc<Mutex<EventQueue>>,
    stop_event: Arc<StopEvent>,
    stop_reported: AtomicBool,
    thread: u32,
    join: Option<JoinHandle<()>>,
}

impl Monitor {
    /// Install both hooks. One monitor per process.
    pub fn start() -> Result<Monitor, String> {
        let queue = Arc::new(Mutex::new(EventQueue::default()));
        let stop_event = Arc::new(StopEvent::new()?);
        STOP_KILL.reset();
        LOST.store(false, Ordering::SeqCst);
        let sink = SINK.get_or_init(|| Mutex::new(None));
        *sink.lock().map_err(|_| "monitor: poisoned")? = Some(SinkState {
            queue: Arc::clone(&queue),
            stop_event: Arc::clone(&stop_event),
        });
        now();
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
            stop_reported: AtomicBool::new(false),
            thread,
            join: Some(join),
        })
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
