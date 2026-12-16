//! The user's input, watched without consuming it, for the core runner's
//! `RunHooks.user_events`.
//!
//! X11: XInput2 raw events on the root window (every key, button and motion,
//! whatever window has focus). Events from an XTest device are the agent's
//! own (drive mode posts through XTest), so they carry `EVENT_TAG` and the
//! arbiter ignores them.
//!
//! Wayland: a client can not see global keys. The GlobalShortcuts portal
//! binds a stop shortcut the user confirms in the compositor; any activation
//! stops everything at once.
//!
//! The OS side runs on its own thread and sends here through a channel.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use freefall_client_core::safety::{EVENT_TAG, UserEvent, UserEventKind};

/// Maximum queued signals between the monitor thread and `ChannelMonitor::drain`.
pub const MAX_QUEUE_LEN: usize = 256;

/// XInput2 raw event types (XI2.h).
pub const XI_RAW_KEY_PRESS: u16 = 13;
pub const XI_RAW_KEY_RELEASE: u16 = 14;
pub const XI_RAW_BUTTON_PRESS: u16 = 15;
pub const XI_RAW_BUTTON_RELEASE: u16 = 16;
pub const XI_RAW_MOTION: u16 = 17;

/// One raw XI2 event to a user event. `escape` are the keycodes that carry
/// the Escape keysym; `xtest` the XTest slave device ids.
pub fn from_raw(evtype: u16, detail: u32, sourceid: u16, escape: &[u32], xtest: &[u16], t: f64) -> Option<UserEvent> {
    let kind = match evtype {
        XI_RAW_KEY_PRESS => UserEventKind::KeyDown {
            escape: escape.contains(&detail),
        },
        XI_RAW_KEY_RELEASE => UserEventKind::KeyUp,
        XI_RAW_BUTTON_PRESS if (4..=7).contains(&detail) => UserEventKind::Scroll,
        XI_RAW_BUTTON_PRESS => UserEventKind::MouseDown,
        XI_RAW_BUTTON_RELEASE if (4..=7).contains(&detail) => return None,
        XI_RAW_BUTTON_RELEASE => UserEventKind::MouseUp,
        XI_RAW_MOTION => UserEventKind::MouseMove,
        _ => return None,
    };
    let tag = if xtest.contains(&sourceid) { EVENT_TAG } else { 0 };
    Some(UserEvent { kind, tag, t })
}

/// XTest devices are named "Virtual core XTEST pointer" / "... keyboard".
pub fn is_xtest_device(name: &str) -> bool {
    name.contains("XTEST")
}

/// Shortcut id bound through the GlobalShortcuts portal.
pub const STOP_SHORTCUT_ID: &str = "freefall-stop";
pub const STOP_SHORTCUT_TRIGGER: &str = "LOGO+Escape";

/// What the OS side sends to the session.
#[derive(Debug, Clone, PartialEq)]
pub enum Signal {
    /// A key, button or pointer event: Esc twice and user takeover are the
    /// core arbiter's call.
    User(UserEvent),
    /// The stop shortcut: stop everything at once.
    Stop,
}

pub fn shortcut_activated(id: &str) -> Option<Signal> {
    (id == STOP_SHORTCUT_ID).then_some(Signal::Stop)
}

/// The stop shortcut only counts when the compositor says which keys trigger
/// it (`trigger_description` from BindShortcuts): a binding the user never
/// confirmed, or one with no keys, is no way to stop the agent.
pub fn bound_trigger(shortcuts: &[(String, String)]) -> Result<String, String> {
    shortcuts
        .iter()
        .find(|(id, trigger)| id == STOP_SHORTCUT_ID && !trigger.trim().is_empty())
        .map(|(_, trigger)| trigger.trim().to_string())
        .ok_or_else(|| "the compositor bound no keys to the stop shortcut".into())
}

/// Two Escape presses at the same instant: the core arbiter's "Esc twice",
/// which stops everything. How a stop reaches the session through
/// `RunHooks.user_events`.
pub fn stop_events(t: f64) -> [UserEvent; 2] {
    let esc = UserEvent {
        kind: UserEventKind::KeyDown { escape: true },
        tag: 0,
        t,
    };
    [esc, esc]
}

#[derive(Debug)]
struct QueueState {
    items: VecDeque<Signal>,
    /// Latched when `Signal::Stop` arrives so a flood can never evict it.
    stop_pending: bool,
    sender_count: usize,
    receiver_alive: bool,
}

/// Returned by [`SignalSender::send`] after [`ChannelMonitor`] has been dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Disconnected;

/// Bounded, non-blocking sender side of [`ChannelMonitor`]. When full, drops
/// the oldest queued signal while keeping any pending `Signal::Stop`.
#[derive(Debug)]
pub struct SignalSender(Arc<Mutex<QueueState>>);

impl SignalSender {
    pub fn send(&self, signal: Signal) -> Result<(), Disconnected> {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if !g.receiver_alive {
            return Err(Disconnected);
        }
        if signal == Signal::Stop {
            g.stop_pending = true;
            return Ok(());
        }
        if g.items.len() >= MAX_QUEUE_LEN {
            g.items.pop_front();
        }
        g.items.push_back(signal);
        Ok(())
    }
}

impl Clone for SignalSender {
    fn clone(&self) -> Self {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.sender_count += 1;
        SignalSender(Arc::clone(&self.0))
    }
}

impl Drop for SignalSender {
    fn drop(&mut self) {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.sender_count = g.sender_count.saturating_sub(1);
    }
}

/// The session's end of the monitor thread. A thread that dies (lost X
/// connection, portal closed) is reported as a stop: the user would
/// otherwise have no way to stop the agent.
#[derive(Debug)]
pub struct ChannelMonitor {
    shared: Arc<Mutex<QueueState>>,
    start: Instant,
    dead: bool,
    /// `idle()` keeps its own sender, so the queue never disconnects.
    _keep: Option<SignalSender>,
}

impl Drop for ChannelMonitor {
    fn drop(&mut self) {
        let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        g.receiver_alive = false;
    }
}

impl ChannelMonitor {
    pub fn new() -> (ChannelMonitor, SignalSender) {
        let shared = Arc::new(Mutex::new(QueueState {
            items: VecDeque::new(),
            stop_pending: false,
            sender_count: 1,
            receiver_alive: true,
        }));
        let tx = SignalSender(Arc::clone(&shared));
        (
            ChannelMonitor {
                shared,
                start: Instant::now(),
                dead: false,
                _keep: None,
            },
            tx,
        )
    }

    /// A monitor with no OS side, for modes that post nothing (dry-run,
    /// Guide) when no real monitor could start: it never reports anything,
    /// in particular never a disconnect (which would read as a stop).
    pub fn idle() -> ChannelMonitor {
        let (mut m, tx) = Self::new();
        m._keep = Some(tx);
        m
    }

    /// Events since the last call, for `RunHooks.user_events`. Never blocks.
    pub fn drain(&mut self) -> Vec<UserEvent> {
        let (drained, stop_pending, disconnected) = {
            let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            let drained: Vec<Signal> = g.items.drain(..).collect();
            let stop_pending = std::mem::take(&mut g.stop_pending);
            let disconnected = g.sender_count == 0;
            (drained, stop_pending, disconnected)
        };
        let t = self.start.elapsed().as_secs_f64();
        let mut out = Vec::with_capacity(drained.len() + if stop_pending || disconnected { 2 } else { 0 });
        for sig in drained {
            match sig {
                Signal::User(e) => out.push(e),
                Signal::Stop => out.extend(stop_events(t)),
            }
        }
        if stop_pending {
            out.extend(stop_events(t));
        }
        if disconnected && !self.dead {
            self.dead = true;
            out.extend(stop_events(t));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::safety::{Decision, InputArbiter};

    #[test]
    fn raw_events_map_and_xtest_is_tagged() {
        let esc = [9];
        let key = from_raw(XI_RAW_KEY_PRESS, 9, 3, &esc, &[4, 5], 1.0).unwrap();
        assert_eq!((key.kind, key.tag), (UserEventKind::KeyDown { escape: true }, 0));
        let ours = from_raw(XI_RAW_KEY_PRESS, 9, 5, &esc, &[4, 5], 1.0).unwrap();
        assert_eq!(ours.tag, EVENT_TAG);
        assert_eq!(
            from_raw(XI_RAW_KEY_PRESS, 38, 3, &esc, &[], 1.0).unwrap().kind,
            UserEventKind::KeyDown { escape: false }
        );
        assert_eq!(
            from_raw(XI_RAW_BUTTON_PRESS, 4, 3, &esc, &[], 1.0).unwrap().kind,
            UserEventKind::Scroll
        );
        assert_eq!(from_raw(XI_RAW_BUTTON_RELEASE, 5, 3, &esc, &[], 1.0), None);
        assert_eq!(
            from_raw(XI_RAW_BUTTON_PRESS, 1, 3, &esc, &[], 1.0).unwrap().kind,
            UserEventKind::MouseDown
        );
        assert_eq!(
            from_raw(XI_RAW_MOTION, 0, 3, &esc, &[], 1.0).unwrap().kind,
            UserEventKind::MouseMove
        );
        assert_eq!(from_raw(2, 0, 3, &esc, &[], 1.0), None);
        assert!(is_xtest_device("Virtual core XTEST keyboard"));
        assert!(!is_xtest_device("AT Translated Set 2 keyboard"));
    }

    fn kills(events: &[UserEvent], arbiter: &mut InputArbiter) -> bool {
        events.iter().any(|e| arbiter.observe(*e, true) == Decision::KillAll)
    }

    #[test]
    fn a_stop_or_a_dead_thread_is_esc_twice_to_the_core() {
        let (mut m, tx) = ChannelMonitor::new();
        assert!(m.drain().is_empty());
        let user = from_raw(XI_RAW_KEY_PRESS, 38, 3, &[9], &[], 0.1).unwrap();
        tx.send(Signal::User(user)).unwrap();
        assert_eq!(m.drain(), vec![user]);
        // A single real Esc earlier does not change the outcome.
        let mut a = InputArbiter::new();
        assert!(!kills(
            &[UserEvent {
                kind: UserEventKind::KeyDown { escape: true },
                tag: 0,
                t: 99.0
            }],
            &mut a
        ));
        tx.send(shortcut_activated(STOP_SHORTCUT_ID).unwrap()).unwrap();
        assert!(kills(&m.drain(), &mut a), "the stop shortcut stops everything");
        assert_eq!(shortcut_activated("other"), None);
        drop(tx);
        assert!(
            kills(&m.drain(), &mut InputArbiter::new()),
            "a dead monitor stops everything"
        );
        assert!(m.drain().is_empty(), "reported once");
    }

    #[test]
    fn an_idle_monitor_never_reports_a_stop() {
        let mut m = ChannelMonitor::idle();
        for _ in 0..5 {
            assert!(m.drain().is_empty(), "no disconnect, no Esc twice");
        }
    }

    #[test]
    fn the_stop_shortcut_needs_keys_the_compositor_bound() {
        let s = |id: &str, t: &str| (id.to_string(), t.to_string());
        assert_eq!(
            bound_trigger(&[s(STOP_SHORTCUT_ID, "Super+Escape")]),
            Ok("Super+Escape".into())
        );
        assert!(bound_trigger(&[s(STOP_SHORTCUT_ID, "  ")]).is_err());
        assert!(bound_trigger(&[s("other", "Ctrl+Q")]).is_err());
        assert!(bound_trigger(&[]).is_err());
    }

    #[test]
    fn queue_is_bounded_drops_oldest_and_preserves_stop() {
        let (mut m, tx) = ChannelMonitor::new();
        tx.send(Signal::Stop).unwrap();
        for i in 0..(MAX_QUEUE_LEN + 20) {
            tx.send(Signal::User(UserEvent {
                kind: UserEventKind::MouseMove,
                tag: 0,
                t: i as f64,
            }))
            .unwrap();
        }
        let drained = m.drain();
        // Exactly MAX_QUEUE_LEN user events + 2 stop events.
        assert_eq!(drained.len(), MAX_QUEUE_LEN + 2);
        assert_eq!(drained[0].t, 20.0);
        assert_eq!(drained[MAX_QUEUE_LEN - 1].t, (MAX_QUEUE_LEN + 19) as f64);
        assert!(kills(&drained, &mut InputArbiter::new()));
    }
}
