//! Low-level keyboard and mouse hook data to the core's user events, pure.
//! The real monitor (`win::monitor`) installs WH_KEYBOARD_LL and WH_MOUSE_LL
//! on a thread of its own, never swallows an event (always CallNextHookEx),
//! and feeds these to the session: Esc twice stops everything, other user
//! input while the agent works takes over.
//!
//! The agent's own SendInput records carry `EVENT_TAG` in dwExtraInfo, so the
//! arbiter ignores them. Input injected by any other program has another tag
//! and counts as the user's, which is the safe side. Background mode posts
//! window messages that never pass through these hooks.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU64, Ordering};

use freefall_client_core::ptt::{PTT_MAX_HOLD_MS, PttBinding, PttEvent, PttStep, modifier_bit};
use freefall_client_core::safety::{EVENT_TAG, UserEvent, UserEventKind};

/// Window for two Esc presses to stop everything (matches core `KillSwitch`).
pub const ESCAPE_WINDOW_MS: u64 = 1_000;
const NO_ESCAPE_MS: u64 = u64::MAX;

/// Lock-free Esc-twice detector evaluated directly inside the low-level hook
/// callback, so stopping never waits on the session thread or a full queue.
pub struct AtomicKillSwitch {
    last_escape_ms: AtomicU64,
    stopped: AtomicBool,
}

impl Default for AtomicKillSwitch {
    fn default() -> Self {
        Self::new()
    }
}

impl AtomicKillSwitch {
    pub const fn new() -> Self {
        AtomicKillSwitch {
            last_escape_ms: AtomicU64::new(NO_ESCAPE_MS),
            stopped: AtomicBool::new(false),
        }
    }

    /// Returns `true` when this event triggers a stop (second untagged Esc
    /// within [`ESCAPE_WINDOW_MS`]). Agent-tagged events are always ignored.
    pub fn observe(&self, e: &UserEvent) -> bool {
        if e.tag == EVENT_TAG {
            return false;
        }
        if !matches!(e.kind, UserEventKind::KeyDown { escape: true }) {
            return false;
        }
        if !e.t.is_finite() || e.t < 0.0 {
            return false;
        }
        let ms = (e.t * 1000.0).min((NO_ESCAPE_MS - 1) as f64) as u64;
        let prev = self.last_escape_ms.swap(ms, Ordering::AcqRel);
        if prev != NO_ESCAPE_MS && ms >= prev && ms - prev <= ESCAPE_WINDOW_MS {
            self.stopped.store(true, Ordering::Release);
            self.last_escape_ms.store(NO_ESCAPE_MS, Ordering::Release);
            return true;
        }
        false
    }

    /// Latch a stop unconditionally (for example when the hook loop fails).
    pub fn trigger(&self) {
        self.stopped.store(true, Ordering::Release);
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    pub fn reset(&self) {
        self.last_escape_ms.store(NO_ESCAPE_MS, Ordering::Release);
        self.stopped.store(false, Ordering::Release);
    }
}

pub const PTT_FLAG_DOWN: u8 = 0b0001;
pub const PTT_FLAG_UP: u8 = 0b0010;
pub const PTT_FLAG_TIMEOUT: u8 = 0b0100;
pub const PTT_FLAG_FOCUS_LOST: u8 = 0b1000;

/// Lock-free, allocation-free PTT detector evaluated directly inside
/// `WH_KEYBOARD_LL`. Mirrors [`freefall_client_core::ptt::PttStateMachine`].
pub struct AtomicPttDetector {
    enabled: AtomicBool,
    target_vk: AtomicU16,
    target_mods: AtomicU8,
    mods_down: AtomicU8,
    held: AtomicBool,
    pressed_at_ms: AtomicU64,
    pending: AtomicU8,
}

impl Default for AtomicPttDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl AtomicPttDetector {
    pub const fn new() -> Self {
        AtomicPttDetector {
            enabled: AtomicBool::new(false),
            target_vk: AtomicU16::new(0),
            target_mods: AtomicU8::new(0),
            mods_down: AtomicU8::new(0),
            held: AtomicBool::new(false),
            pressed_at_ms: AtomicU64::new(0),
            pending: AtomicU8::new(0),
        }
    }

    pub fn configure(&self, binding: Option<PttBinding>) {
        self.mods_down.store(0, Ordering::Release);
        self.held.store(false, Ordering::Release);
        self.pressed_at_ms.store(0, Ordering::Release);
        self.pending.store(0, Ordering::Release);
        match binding {
            Some(b) => {
                self.target_vk.store(b.vk, Ordering::Release);
                self.target_mods.store(b.mods, Ordering::Release);
                self.enabled.store(true, Ordering::Release);
            }
            None => {
                self.enabled.store(false, Ordering::Release);
            }
        }
    }

    pub fn is_held(&self) -> bool {
        self.held.load(Ordering::Acquire)
    }

    pub fn on_key(&self, wparam: u32, vk: u32, extra: usize, now_ms: u64) -> PttStep {
        if !self.enabled.load(Ordering::Acquire) {
            return PttStep {
                event: None,
                swallow: false,
            };
        }
        if extra as i64 == EVENT_TAG {
            return PttStep {
                event: None,
                swallow: false,
            };
        }
        let is_down = match wparam {
            WM_KEYDOWN | WM_SYSKEYDOWN => true,
            WM_KEYUP | WM_SYSKEYUP => false,
            _ => {
                return PttStep {
                    event: None,
                    swallow: false,
                };
            }
        };
        let vk16 = vk as u16;
        let mod_bit = modifier_bit(vk16);
        let need_mods = self.target_mods.load(Ordering::Acquire);
        if mod_bit != 0 {
            if is_down {
                self.mods_down.fetch_or(mod_bit, Ordering::AcqRel);
                return PttStep {
                    event: None,
                    swallow: false,
                };
            }
            self.mods_down.fetch_and(!mod_bit, Ordering::AcqRel);
            if (need_mods & mod_bit) != 0 && self.held.swap(false, Ordering::AcqRel) {
                self.pending.fetch_or(PTT_FLAG_UP, Ordering::Release);
                return PttStep {
                    event: Some(PttEvent::Up),
                    swallow: false,
                };
            }
            return PttStep {
                event: None,
                swallow: false,
            };
        }
        if vk16 != self.target_vk.load(Ordering::Acquire) {
            return PttStep {
                event: None,
                swallow: false,
            };
        }
        if is_down {
            if self.held.load(Ordering::Acquire) {
                return PttStep {
                    event: None,
                    swallow: true,
                };
            }
            if self.mods_down.load(Ordering::Acquire) == need_mods {
                self.pressed_at_ms.store(now_ms, Ordering::Release);
                self.held.store(true, Ordering::Release);
                self.pending.fetch_or(PTT_FLAG_DOWN, Ordering::Release);
                return PttStep {
                    event: Some(PttEvent::Down),
                    swallow: true,
                };
            }
            PttStep {
                event: None,
                swallow: false,
            }
        } else if self.held.swap(false, Ordering::AcqRel) {
            self.pending.fetch_or(PTT_FLAG_UP, Ordering::Release);
            PttStep {
                event: Some(PttEvent::Up),
                swallow: true,
            }
        } else {
            PttStep {
                event: None,
                swallow: false,
            }
        }
    }

    /// Release PTT if held past the 60 s stuck-key safety timeout.
    pub fn check_timeout(&self, now_ms: u64) -> bool {
        if self.held.load(Ordering::Acquire) {
            let started = self.pressed_at_ms.load(Ordering::Acquire);
            if now_ms.saturating_sub(started) >= PTT_MAX_HOLD_MS && self.held.swap(false, Ordering::AcqRel) {
                self.pending.fetch_or(PTT_FLAG_TIMEOUT, Ordering::Release);
                return true;
            }
        }
        false
    }

    /// Release PTT on foreground focus loss while held.
    pub fn on_focus_lost(&self) -> bool {
        if self.held.swap(false, Ordering::AcqRel) {
            self.pending.fetch_or(PTT_FLAG_FOCUS_LOST, Ordering::Release);
            true
        } else {
            false
        }
    }

    pub fn take_pending(&self) -> u8 {
        self.pending.swap(0, Ordering::AcqRel)
    }
}

/// Maximum queued user-input events before oldest entries are dropped.
pub const MAX_QUEUE_LEN: usize = 256;

/// Bounded FIFO ring for hook events: drops the oldest entry when full so a
/// stalled consumer can never grow memory without bound.
#[derive(Debug, Clone)]
pub struct EventQueue {
    cap: usize,
    buf: VecDeque<UserEvent>,
    dropped: u64,
}

impl Default for EventQueue {
    fn default() -> Self {
        Self::new(MAX_QUEUE_LEN)
    }
}

impl EventQueue {
    pub fn new(cap: usize) -> Self {
        let cap = cap.max(1);
        EventQueue {
            cap,
            buf: VecDeque::with_capacity(cap),
            dropped: 0,
        }
    }

    pub fn push(&mut self, e: UserEvent) {
        if self.buf.len() == self.cap {
            self.buf.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.buf.push_back(e);
    }

    pub fn drain(&mut self) -> Vec<UserEvent> {
        self.buf.drain(..).collect()
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_KEYUP: u32 = 0x0101;
pub const WM_SYSKEYDOWN: u32 = 0x0104;
pub const WM_SYSKEYUP: u32 = 0x0105;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_MBUTTONDOWN: u32 = 0x0207;
pub const WM_MBUTTONUP: u32 = 0x0208;
pub const WM_MOUSEWHEEL: u32 = 0x020A;
pub const WM_XBUTTONDOWN: u32 = 0x020B;
pub const WM_XBUTTONUP: u32 = 0x020C;
pub const WM_MOUSEHWHEEL: u32 = 0x020E;
pub const VK_ESCAPE: u32 = 0x1B;

/// What a GetMessageW return value means for a message loop: a message to
/// dispatch (non-zero), WM_QUIT (0), or an error (-1). Treating -1 as a
/// message, as `BOOL::as_bool` does, spins the loop forever.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pumped {
    Message,
    Quit,
    Failed,
}

pub fn pumped(get_message: i32) -> Pumped {
    match get_message {
        0 => Pumped::Quit,
        -1 => Pumped::Failed,
        _ => Pumped::Message,
    }
}

/// When the hook thread dies, Esc twice can no longer be seen: the session
/// stops as if the user pressed it (fail-safe), and the run ends.
pub fn hooks_lost(t: f64) -> [UserEvent; 2] {
    let esc = |t| UserEvent {
        kind: UserEventKind::KeyDown { escape: true },
        tag: 0,
        t,
    };
    [esc(t), esc(t + 0.01)]
}

/// KBDLLHOOKSTRUCT fields to an event. `extra` is dwExtraInfo.
pub fn keyboard(wparam: u32, vk: u32, extra: usize, t: f64) -> Option<UserEvent> {
    let kind = match wparam {
        WM_KEYDOWN | WM_SYSKEYDOWN => UserEventKind::KeyDown {
            escape: vk == VK_ESCAPE,
        },
        WM_KEYUP | WM_SYSKEYUP => UserEventKind::KeyUp,
        _ => return None,
    };
    Some(UserEvent {
        kind,
        tag: extra as i64,
        t,
    })
}

/// MSLLHOOKSTRUCT fields to an event. `extra` is dwExtraInfo.
pub fn mouse(wparam: u32, extra: usize, t: f64) -> Option<UserEvent> {
    let kind = match wparam {
        WM_MOUSEMOVE => UserEventKind::MouseMove,
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => UserEventKind::MouseDown,
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP => UserEventKind::MouseUp,
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => UserEventKind::Scroll,
        _ => return None,
    };
    Some(UserEvent {
        kind,
        tag: extra as i64,
        t,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::EXTRA_INFO;
    use freefall_client_core::safety::{Decision, InputArbiter};

    #[test]
    fn user_escape_twice_kills_and_agent_input_is_ignored() {
        let mut a = InputArbiter::new();
        let esc = |t| keyboard(WM_KEYDOWN, VK_ESCAPE, 0, t).unwrap();
        assert_eq!(a.observe(esc(0.0), true), Decision::Interrupt);
        assert_eq!(a.observe(esc(0.4), true), Decision::KillAll);
        // The agent's own Esc (tagged) never counts toward Esc twice.
        let mut a = InputArbiter::new();
        let ours = |t| keyboard(WM_KEYDOWN, VK_ESCAPE, EXTRA_INFO, t).unwrap();
        assert_eq!(a.observe(ours(0.0), true), Decision::Ignore);
        assert_eq!(a.observe(ours(0.1), true), Decision::Ignore);
        assert!(!a.kill.stopped());
    }

    #[test]
    fn a_failed_message_loop_stops_instead_of_spinning() {
        assert_eq!(pumped(1), Pumped::Message);
        assert_eq!(pumped(0), Pumped::Quit);
        assert_eq!(pumped(-1), Pumped::Failed, "-1 is an error, not a message");
        let mut a = InputArbiter::new();
        let d: Vec<Decision> = hooks_lost(5.0).into_iter().map(|e| a.observe(e, false)).collect();
        assert_eq!(d.last(), Some(&Decision::KillAll), "losing the hooks stops the session");
    }

    #[test]
    fn user_clicks_take_over_and_unknown_messages_are_skipped() {
        let mut a = InputArbiter::new();
        assert_eq!(
            a.observe(mouse(WM_LBUTTONDOWN, 0, 1.0).unwrap(), true),
            Decision::Interrupt
        );
        assert_eq!(
            a.observe(mouse(WM_LBUTTONDOWN, EXTRA_INFO, 1.1).unwrap(), true),
            Decision::Ignore
        );
        assert_eq!(
            keyboard(WM_SYSKEYDOWN, 0x12, 0, 0.0).unwrap().kind,
            UserEventKind::KeyDown { escape: false }
        );
        assert_eq!(mouse(WM_MOUSEHWHEEL, 0, 0.0).unwrap().kind, UserEventKind::Scroll);
        assert!(mouse(0x0999, 0, 0.0).is_none());
        assert!(keyboard(0x0999, VK_ESCAPE, 0, 0.0).is_none());
    }

    #[test]
    fn event_queue_is_bounded_and_drops_oldest() {
        let mut q = EventQueue::new(4);
        for i in 0..10 {
            q.push(mouse(WM_MOUSEMOVE, 0, i as f64).unwrap());
        }
        assert_eq!(q.len(), 4);
        assert_eq!(q.dropped(), 6);
        let drained = q.drain();
        assert!(q.is_empty());
        let times: Vec<f64> = drained.iter().map(|e| e.t).collect();
        assert_eq!(times, vec![6.0, 7.0, 8.0, 9.0]);
        assert!(EventQueue::default().is_empty());
    }

    #[test]
    fn atomic_kill_switch_ignores_agent_esc_and_triggers_on_user_double_esc() {
        let ks = AtomicKillSwitch::new();
        let ours = |t| keyboard(WM_KEYDOWN, VK_ESCAPE, EXTRA_INFO, t).unwrap();
        let user = |t| keyboard(WM_KEYDOWN, VK_ESCAPE, 0, t).unwrap();
        assert!(!ks.observe(&ours(0.0)));
        assert!(!ks.observe(&ours(0.1)));
        assert!(!ks.is_stopped());

        // t = 0.0 works (NO_ESCAPE_MS sentinel is u64::MAX).
        assert!(!ks.observe(&user(0.0)));
        assert!(!ks.is_stopped());
        // Gap > 1.0 s does not trip, but arms the new timestamp.
        assert!(!ks.observe(&user(1.5)));
        assert!(!ks.is_stopped());
        // Second press within 1.0 s trips immediately.
        assert!(ks.observe(&user(2.2)));
        assert!(ks.is_stopped());

        ks.reset();
        assert!(!ks.is_stopped());
        ks.trigger();
        assert!(ks.is_stopped());
    }

    #[test]
    fn atomic_kill_switch_survives_event_queue_flood() {
        let ks = AtomicKillSwitch::new();
        let mut q = EventQueue::new(4);
        let esc1 = keyboard(WM_KEYDOWN, VK_ESCAPE, 0, 1.0).unwrap();
        let esc2 = keyboard(WM_KEYDOWN, VK_ESCAPE, 0, 1.3).unwrap();
        let _ = ks.observe(&esc1);
        q.push(esc1);
        assert!(ks.observe(&esc2));
        q.push(esc2);
        // Flood the queue so both Esc events are evicted.
        for i in 0..1000 {
            let mv = mouse(WM_MOUSEMOVE, 0, 2.0 + i as f64 * 0.001).unwrap();
            let _ = ks.observe(&mv);
            q.push(mv);
        }
        assert_eq!(q.len(), 4);
        assert!(ks.is_stopped(), "stop latch must survive queue overflow");
    }

    #[test]
    fn atomic_ptt_matches_state_machine_and_never_swallows_typing() {
        let ptt = AtomicPttDetector::new();
        ptt.configure(Some(PttBinding::default_binding()));
        // Normal typing + Ctrl+C/V pass through.
        assert!(!ptt.on_key(WM_KEYDOWN, b'A' as u32, 0, 10).swallow);
        assert!(!ptt.on_key(WM_KEYDOWN, 0x20, 0, 20).swallow);
        assert!(!ptt.on_key(WM_KEYDOWN, 0xA2, 0, 30).swallow);
        assert!(!ptt.on_key(WM_KEYDOWN, b'C' as u32, 0, 35).swallow);
        assert!(!ptt.on_key(WM_KEYDOWN, b'V' as u32, 0, 40).swallow);
        // Agent-tagged Ctrl+Space ignored.
        assert_eq!(ptt.on_key(WM_KEYDOWN, 0x20, EXTRA_INFO, 45).event, None);
        // Hold, repeat, release.
        let d = ptt.on_key(WM_KEYDOWN, 0x20, 0, 100);
        assert_eq!(d.event, Some(PttEvent::Down));
        assert!(d.swallow);
        let rep = ptt.on_key(WM_KEYDOWN, 0x20, 0, 150);
        assert_eq!(rep.event, None);
        assert!(rep.swallow);
        let u = ptt.on_key(WM_KEYUP, 0x20, 0, 200);
        assert_eq!(u.event, Some(PttEvent::Up));
        assert!(u.swallow);
        assert_eq!(ptt.take_pending(), PTT_FLAG_DOWN | PTT_FLAG_UP);
        // 60 s timeout.
        assert_eq!(ptt.on_key(WM_KEYDOWN, 0x20, 0, 1_000).event, Some(PttEvent::Down));
        assert!(ptt.check_timeout(61_000));
        assert!(!ptt.is_held());
        assert_eq!(ptt.take_pending(), PTT_FLAG_DOWN | PTT_FLAG_TIMEOUT);
        // Focus loss.
        assert_eq!(ptt.on_key(WM_KEYDOWN, 0x20, 0, 62_000).event, Some(PttEvent::Down));
        assert!(ptt.on_focus_lost());
        assert_eq!(ptt.take_pending(), PTT_FLAG_DOWN | PTT_FLAG_FOCUS_LOST);
    }
}
