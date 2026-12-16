//! Client-side safety: Esc twice stops everything, user input interrupts the
//! agent, the session mode gates every command, and confirmations default to
//! deny. Mirrors `KillSwitch` and `InputArbiter` in the Swift client.

use serde::{Deserialize, Serialize};

use crate::protocol::Mode;

/// Tag put on every input event the agent posts, so the monitor can tell agent
/// input from the user's. Same value as the Python core and the Swift client.
pub const EVENT_TAG: i64 = 0x05C7_D1FE;

#[derive(Debug, Clone, Default)]
pub struct KillSwitch {
    window_s: f64,
    last_escape: Option<f64>,
    reason: Option<String>,
}

impl KillSwitch {
    pub fn new() -> Self {
        KillSwitch {
            window_s: 1.0,
            last_escape: None,
            reason: None,
        }
    }
    pub fn stopped(&self) -> bool {
        self.reason.is_some()
    }
    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }
    /// Returns true when this Esc is the second within the window.
    pub fn on_escape(&mut self, t: f64) -> bool {
        if let Some(last) = self.last_escape
            && t - last >= 0.0
            && t - last <= self.window_s
        {
            self.trigger("Esc pressed twice");
            self.last_escape = None;
            return true;
        }
        self.last_escape = Some(t);
        false
    }
    pub fn trigger(&mut self, why: &str) {
        if self.reason.is_none() {
            self.reason = Some(why.to_string());
        }
    }
    pub fn reset(&mut self) {
        self.reason = None;
        self.last_escape = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserEventKind {
    KeyDown { escape: bool },
    KeyUp,
    MouseDown,
    MouseUp,
    MouseMove,
    Scroll,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UserEvent {
    pub kind: UserEventKind,
    /// The tag the OS reports for the event (`EVENT_TAG` for agent input).
    pub tag: i64,
    pub t: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Ignore,
    /// The user took over: NACK pending commands, release held input.
    Interrupt,
    /// Esc twice: stop everything, end Live, release everything.
    KillAll,
}

/// How much pointer motion counts as "you took control" (matches Swift `Safety.swift`).
///
/// - `Standard` (default): 3 motion events within 0.25 s, any distance.
/// - `Sensitive`: 2 motion events within 0.25 s.
/// - `Assistive`: 3 motion events within 0.5 s covering at least 48 px straight-line.
///
/// Click, key, scroll, and Esc twice always behave the same in every tolerance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PointerTolerance {
    Sensitive,
    #[default]
    Standard,
    Assistive,
}

impl PointerTolerance {
    pub fn move_threshold(self) -> usize {
        if self == PointerTolerance::Sensitive { 2 } else { 3 }
    }

    pub fn move_window(self) -> f64 {
        if self == PointerTolerance::Assistive { 0.5 } else { 0.25 }
    }

    pub fn min_travel(self) -> f64 {
        if self == PointerTolerance::Assistive { 48.0 } else { 0.0 }
    }

    /// Background mode keeps `Standard`, matching `Safety.swift::effective(for:)`.
    pub fn effective(self, mode: Mode) -> PointerTolerance {
        if mode == Mode::Background {
            PointerTolerance::Standard
        } else {
            self
        }
    }
}

const MAX_MOVES: usize = 64;

#[derive(Debug, Clone, Default)]
pub struct InputArbiter {
    pub kill: KillSwitch,
    pub move_threshold: usize,
    pub move_window: f64,
    pub min_travel: f64,
    moves: Vec<(f64, Option<(f64, f64)>)>,
    last_user_input: Option<f64>,
}

impl InputArbiter {
    pub fn new() -> Self {
        Self::with_tolerance(PointerTolerance::Standard)
    }

    pub fn with_tolerance(tolerance: PointerTolerance) -> Self {
        let mut a = InputArbiter {
            kill: KillSwitch::new(),
            move_threshold: 3,
            move_window: 0.25,
            min_travel: 0.0,
            moves: Vec::new(),
            last_user_input: None,
        };
        a.apply_tolerance(tolerance);
        a
    }

    pub fn apply_tolerance(&mut self, tolerance: PointerTolerance) {
        self.move_threshold = tolerance.move_threshold();
        self.move_window = tolerance.move_window();
        self.min_travel = tolerance.min_travel();
        self.moves.clear();
    }

    pub fn last_user_input(&self) -> Option<f64> {
        self.last_user_input
    }

    pub fn idle_for(&self, now: f64) -> f64 {
        self.last_user_input.map(|t| now - t).unwrap_or(f64::INFINITY)
    }

    pub fn observe(&mut self, e: UserEvent, agent_busy: bool) -> Decision {
        self.observe_at(e, None, agent_busy)
    }

    /// Like [`Self::observe`], with optional global pointer position for
    /// `PointerTolerance::Assistive` straight-line distance checks.
    pub fn observe_at(&mut self, e: UserEvent, pos: Option<(f64, f64)>, agent_busy: bool) -> Decision {
        if e.tag == EVENT_TAG {
            return Decision::Ignore;
        }
        self.last_user_input = Some(e.t);
        if let UserEventKind::KeyDown { escape: true } = e.kind {
            if self.kill.on_escape(e.t) {
                return Decision::KillAll;
            }
            return if agent_busy {
                Decision::Interrupt
            } else {
                Decision::Ignore
            };
        }
        if !agent_busy {
            return Decision::Ignore;
        }
        match e.kind {
            UserEventKind::KeyDown { .. } | UserEventKind::MouseDown | UserEventKind::Scroll => Decision::Interrupt,
            UserEventKind::MouseMove => {
                self.moves.retain(|(t, _)| e.t - t <= self.move_window);
                if self.moves.len() >= MAX_MOVES {
                    self.moves.remove(0);
                }
                self.moves.push((e.t, pos));
                if self.moves.len() < self.move_threshold {
                    return Decision::Ignore;
                }
                if self.min_travel > 0.0
                    && let Some((_, Some((ax, ay)))) = self.moves.first().copied()
                    && let Some((bx, by)) = pos
                {
                    let dist = (bx - ax).hypot(by - ay);
                    return if dist >= self.min_travel {
                        Decision::Interrupt
                    } else {
                        Decision::Ignore
                    };
                }
                Decision::Interrupt
            }
            UserEventKind::KeyUp | UserEventKind::MouseUp => Decision::Ignore,
        }
    }
}

/// What a client without UI answers to `confirm.request`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConfirmPolicy {
    #[default]
    Deny,
    Approve,
}

/// May a command with `cmd_mode` run in a session in `session_mode`?
/// Err is the `bad_command` reason sent back.
pub fn check_mode(session_mode: Mode, cmd_mode: Option<Mode>, drive_consent: bool, bound: bool) -> Result<(), String> {
    if let Some(m) = cmd_mode
        && m != session_mode
    {
        return Err(format!(
            "bad_command: mode {} in a {} session",
            m.as_str(),
            session_mode.as_str()
        ));
    }
    match session_mode {
        Mode::DryRun => Ok(()),
        // Defense in depth: the brain never sends acting lines in guide, and
        // the client refuses them anyway (like the Swift Executor).
        Mode::Guide => Err("bad_command: guide mode never acts".into()),
        Mode::Background if !bound => Err("no_target_app".into()),
        Mode::Background => Ok(()),
        Mode::Drive if !drive_consent => Err("bad_command: drive needs consent".into()),
        Mode::Drive => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(escape: bool, t: f64) -> UserEvent {
        UserEvent {
            kind: UserEventKind::KeyDown { escape },
            tag: 0,
            t,
        }
    }

    #[test]
    fn escape_twice_within_a_second_kills() {
        let mut a = InputArbiter::new();
        assert_eq!(a.observe(key(true, 0.0), false), Decision::Ignore);
        assert_eq!(a.observe(key(true, 1.5), false), Decision::Ignore); // too slow: starts again
        assert_eq!(a.observe(key(true, 2.2), true), Decision::KillAll);
        assert!(a.kill.stopped());
    }

    #[test]
    fn agent_input_is_ignored_and_user_input_interrupts() {
        let mut a = InputArbiter::new();
        let ours = UserEvent {
            kind: UserEventKind::MouseDown,
            tag: EVENT_TAG,
            t: 0.0,
        };
        assert_eq!(a.observe(ours, true), Decision::Ignore);
        assert_eq!(
            a.observe(
                UserEvent {
                    kind: UserEventKind::MouseDown,
                    tag: 0,
                    t: 0.1
                },
                true
            ),
            Decision::Interrupt
        );
        assert_eq!(a.observe(key(false, 0.2), false), Decision::Ignore);
        let mv = |t| UserEvent {
            kind: UserEventKind::MouseMove,
            tag: 0,
            t,
        };
        assert_eq!(a.observe(mv(1.0), true), Decision::Ignore);
        assert_eq!(a.observe(mv(1.1), true), Decision::Ignore);
        assert_eq!(a.observe(mv(1.2), true), Decision::Interrupt);
    }

    #[test]
    fn modes_gate_commands() {
        assert!(check_mode(Mode::DryRun, Some(Mode::DryRun), false, false).is_ok());
        assert!(check_mode(Mode::DryRun, Some(Mode::Drive), true, true).is_err());
        assert_eq!(
            check_mode(Mode::Background, None, false, false),
            Err("no_target_app".into())
        );
        assert!(check_mode(Mode::Drive, None, false, true).is_err());
        assert!(check_mode(Mode::Drive, None, true, false).is_ok());
        assert!(
            check_mode(Mode::Guide, None, true, true).is_err(),
            "guide never acts, even bound and consented"
        );
        assert!(check_mode(Mode::Guide, Some(Mode::Guide), true, true).is_err());
        assert_eq!(ConfirmPolicy::default(), ConfirmPolicy::Deny);
    }

    #[test]
    fn pointer_tolerance_matches_safety_swift_semantics() {
        assert_eq!(PointerTolerance::default(), PointerTolerance::Standard);
        assert_eq!(
            PointerTolerance::Assistive.effective(Mode::Background),
            PointerTolerance::Standard
        );
        assert_eq!(
            PointerTolerance::Assistive.effective(Mode::Drive),
            PointerTolerance::Assistive
        );

        let mv = |t| UserEvent {
            kind: UserEventKind::MouseMove,
            tag: 0,
            t,
        };

        // Sensitive: 2 moves within 0.25 s.
        let mut sens = InputArbiter::with_tolerance(PointerTolerance::Sensitive);
        assert_eq!(sens.observe_at(mv(0.0), Some((0.0, 0.0)), true), Decision::Ignore);
        assert_eq!(sens.observe_at(mv(0.1), Some((1.0, 0.0)), true), Decision::Interrupt);

        // Assistive: jitter under 48 px in 0.5 s does not interrupt.
        let mut asst = InputArbiter::with_tolerance(PointerTolerance::Assistive);
        assert_eq!(asst.observe_at(mv(0.0), Some((100.0, 100.0)), true), Decision::Ignore);
        assert_eq!(asst.observe_at(mv(0.2), Some((120.0, 100.0)), true), Decision::Ignore);
        assert_eq!(asst.observe_at(mv(0.4), Some((135.0, 120.0)), true), Decision::Ignore); // ~40.3 px
        // Deliberate move >= 48 px straight-line interrupts.
        assert_eq!(
            asst.observe_at(mv(0.45), Some((148.0, 100.0)), true),
            Decision::Interrupt
        );
        // Without coordinates, count alone decides (matches Safety.swift).
        let mut asst_no_pos = InputArbiter::with_tolerance(PointerTolerance::Assistive);
        assert_eq!(asst_no_pos.observe(mv(0.0), true), Decision::Ignore);
        assert_eq!(asst_no_pos.observe(mv(0.2), true), Decision::Ignore);
        assert_eq!(asst_no_pos.observe(mv(0.4), true), Decision::Interrupt);
    }
}
