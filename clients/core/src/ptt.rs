//! OS-neutral push-to-talk binding parsing, conflict checks, single-Esc stub
//! actions, and hold/release state machine.
//!
//! Swallowing policy (explicit):
//! - Modifier keys (`Ctrl`, `Shift`, `Alt`, `Win`) are **never** swallowed, so
//!   `Ctrl+C`, `Ctrl+V`, `Alt+Tab`, and normal typing always reach the app.
//! - Only the configured trigger key (`Space` by default) while the exact
//!   configured modifiers are held — and its auto-repeats / release — is
//!   swallowed, preventing stray spaces or IME toggles while talking.
//! - Agent-injected keys (`EVENT_TAG`) never update modifier state, never
//!   trigger PTT, and never trigger single/double Esc.

use serde::{Deserialize, Serialize};

use crate::safety::EVENT_TAG;

/// Virtual-key codes matching Win32 constants (used OS-neutrally in tests).
pub const VK_SPACE: u16 = 0x20;
pub const VK_SHIFT: u16 = 0x10;
pub const VK_CONTROL: u16 = 0x11;
pub const VK_MENU: u16 = 0x12;
pub const VK_LSHIFT: u16 = 0xA0;
pub const VK_RSHIFT: u16 = 0xA1;
pub const VK_LCONTROL: u16 = 0xA2;
pub const VK_RCONTROL: u16 = 0xA3;
pub const VK_LMENU: u16 = 0xA4;
pub const VK_RMENU: u16 = 0xA5;
pub const VK_LWIN: u16 = 0x5B;
pub const VK_RWIN: u16 = 0x5C;

/// Modifier bitflags (packed into `u8` for lock-free atomic hook state).
pub const MOD_CTRL: u8 = 0b0001;
pub const MOD_SHIFT: u8 = 0b0010;
pub const MOD_ALT: u8 = 0b0100;
pub const MOD_WIN: u8 = 0b1000;

/// Stuck-key safety timeout: automatically releases PTT if held past 60 s.
pub const PTT_MAX_HOLD_MS: u64 = 60_000;

/// Push-to-talk key chord (`Ctrl+Space` by default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PttBinding {
    pub vk: u16,
    pub mods: u8,
}

impl Default for PttBinding {
    fn default() -> Self {
        Self::default_binding()
    }
}

impl PttBinding {
    pub const fn default_binding() -> Self {
        PttBinding {
            vk: VK_SPACE,
            mods: MOD_CTRL,
        }
    }

    pub const fn fallback_binding() -> Self {
        PttBinding {
            vk: VK_SPACE,
            mods: MOD_CTRL | MOD_SHIFT,
        }
    }

    /// Parse chords like `"Ctrl+Space"`, `"Ctrl+Shift+Space"`, `"Alt+F8"`.
    /// Requires at least one modifier (or a function key `F1`–`F12`) so plain
    /// typing keys can never be hijacked.
    pub fn parse(text: &str) -> Result<Self, String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err("PTT shortcut must not be empty".into());
        }
        let mut mods = 0u8;
        let mut trigger: Option<u16> = None;
        for part in trimmed.split('+').map(str::trim).filter(|p| !p.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => mods |= MOD_CTRL,
                "shift" => mods |= MOD_SHIFT,
                "alt" | "option" => mods |= MOD_ALT,
                "win" | "super" | "cmd" => mods |= MOD_WIN,
                other => {
                    if trigger.is_some() {
                        return Err(format!("PTT shortcut has more than one trigger key: {text}"));
                    }
                    trigger = Some(parse_trigger_vk(other)?);
                }
            }
        }
        let vk = trigger.ok_or_else(|| format!("PTT shortcut needs a trigger key: {text}"))?;
        let is_fn_key = (0x70..=0x7B).contains(&vk);
        if mods == 0 && !is_fn_key {
            return Err(format!(
                "PTT shortcut '{text}' needs a modifier (Ctrl, Shift, Alt, or Win)"
            ));
        }
        Ok(PttBinding { vk, mods })
    }

    pub fn display(self) -> String {
        let mut parts = Vec::new();
        if self.mods & MOD_CTRL != 0 {
            parts.push("Ctrl".to_string());
        }
        if self.mods & MOD_SHIFT != 0 {
            parts.push("Shift".to_string());
        }
        if self.mods & MOD_ALT != 0 {
            parts.push("Alt".to_string());
        }
        if self.mods & MOD_WIN != 0 {
            parts.push("Win".to_string());
        }
        parts.push(vk_label(self.vk));
        parts.join("+")
    }
}

fn parse_trigger_vk(token: &str) -> Result<u16, String> {
    match token {
        "space" => Ok(VK_SPACE),
        "tab" => Ok(0x09),
        "insert" => Ok(0x2D),
        "pause" => Ok(0x13),
        "capslock" => Ok(0x14),
        s if s.starts_with('f') => {
            let n: u16 = s[1..]
                .parse()
                .map_err(|_| format!("unsupported PTT trigger key: {token}"))?;
            if (1..=12).contains(&n) {
                Ok(0x70 + n - 1)
            } else {
                Err(format!("unsupported PTT function key: {token}"))
            }
        }
        s if s.len() == 1 => {
            let b = s.as_bytes()[0];
            if b.is_ascii_alphanumeric() {
                Ok(b.to_ascii_uppercase() as u16)
            } else {
                Err(format!("unsupported PTT trigger key: {token}"))
            }
        }
        _ => Err(format!("unsupported PTT trigger key: {token}")),
    }
}

fn vk_label(vk: u16) -> String {
    match vk {
        VK_SPACE => "Space".into(),
        0x09 => "Tab".into(),
        0x13 => "Pause".into(),
        0x14 => "CapsLock".into(),
        0x2D => "Insert".into(),
        0x70..=0x7B => format!("F{}", vk - 0x70 + 1),
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        _ => format!("VK_{vk:02X}"),
    }
}

/// Map a Windows modifier VK to its bitflag (0 if not a modifier).
pub const fn modifier_bit(vk: u16) -> u8 {
    match vk {
        VK_CONTROL | VK_LCONTROL | VK_RCONTROL => MOD_CTRL,
        VK_SHIFT | VK_LSHIFT | VK_RSHIFT => MOD_SHIFT,
        VK_MENU | VK_LMENU | VK_RMENU => MOD_ALT,
        VK_LWIN | VK_RWIN => MOD_WIN,
        _ => 0,
    }
}

/// Transitions emitted by the PTT state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PttEvent {
    Down,
    Up,
    Timeout,
    FocusLost,
}

/// Result of feeding one keyboard event into [`PttStateMachine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PttStep {
    pub event: Option<PttEvent>,
    /// True when the hook should suppress forwarding the trigger key (never
    /// true for modifiers or unrelated keys).
    pub swallow: bool,
}

/// Pure, zero-allocation PTT state machine used by unit tests and mirroring
/// the lock-free `AtomicPttDetector` inside `clients/windows/src/hooks.rs`.
#[derive(Debug, Clone)]
pub struct PttStateMachine {
    binding: PttBinding,
    mods_down: u8,
    held: bool,
    pressed_at_ms: u64,
}

impl PttStateMachine {
    pub const fn new(binding: PttBinding) -> Self {
        PttStateMachine {
            binding,
            mods_down: 0,
            held: false,
            pressed_at_ms: 0,
        }
    }

    pub fn is_held(&self) -> bool {
        self.held
    }

    pub fn on_key(&mut self, vk: u16, is_down: bool, tag: i64, now_ms: u64) -> PttStep {
        if tag == EVENT_TAG {
            return PttStep {
                event: None,
                swallow: false,
            };
        }
        let mod_bit = modifier_bit(vk);
        if mod_bit != 0 {
            if is_down {
                self.mods_down |= mod_bit;
                return PttStep {
                    event: None,
                    swallow: false,
                };
            } else {
                self.mods_down &= !mod_bit;
                // Modifier released before the trigger key: end PTT cleanly without swallowing.
                if self.held && (self.binding.mods & mod_bit) != 0 {
                    self.held = false;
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
        }
        if vk != self.binding.vk {
            return PttStep {
                event: None,
                swallow: false,
            };
        }
        if is_down {
            if self.held {
                // Auto-repeat while held: ignore transition, keep swallowing trigger key.
                return PttStep {
                    event: None,
                    swallow: true,
                };
            }
            if self.mods_down == self.binding.mods {
                self.held = true;
                self.pressed_at_ms = now_ms;
                return PttStep {
                    event: Some(PttEvent::Down),
                    swallow: true,
                };
            }
            PttStep {
                event: None,
                swallow: false,
            }
        } else if self.held {
            self.held = false;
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

    /// Release PTT if foreground focus is lost while held.
    pub fn on_focus_lost(&mut self) -> Option<PttEvent> {
        if self.held {
            self.held = false;
            Some(PttEvent::FocusLost)
        } else {
            None
        }
    }

    /// Stuck-key safety timeout: releases PTT after [`PTT_MAX_HOLD_MS`].
    pub fn check_timeout(&mut self, now_ms: u64) -> Option<PttEvent> {
        if self.held && now_ms.saturating_sub(self.pressed_at_ms) >= PTT_MAX_HOLD_MS {
            self.held = false;
            Some(PttEvent::Timeout)
        } else {
            None
        }
    }
}

/// Snapshot of Windows keyboard-layout / IME toggle settings read from the OS.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LayoutToggleState {
    /// `HKCU\Keyboard Layout\Toggle` `"Hotkey"` (`"1"` Alt+Shift, `"2"` Ctrl+Shift, `"3"` off).
    pub input_hotkey: Option<String>,
    /// `HKCU\Keyboard Layout\Toggle` `"Language Hotkey"`.
    pub language_hotkey: Option<String>,
    /// `HKCU\Keyboard Layout\Toggle` `"Layout Hotkey"`.
    pub layout_hotkey: Option<String>,
    /// True if a CJK IME keyboard layout is installed (where `Ctrl+Space` toggles IME).
    pub has_cjk_ime: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictCheck {
    pub effective: PttBinding,
    pub warnings: Vec<String>,
    pub fell_back: bool,
}

fn toggle_uses(code: Option<&str>, target: &str) -> bool {
    code.map(str::trim) == Some(target)
}

/// Check `requested` against Windows input-language hotkeys and IME toggles.
/// Falls back from default `Ctrl+Space` to `Ctrl+Shift+Space` if a CJK IME
/// layout is installed (unless `Ctrl+Shift` itself is bound to a language switch).
pub fn check_ptt_conflicts(requested: PttBinding, state: &LayoutToggleState) -> ConflictCheck {
    let mut warnings = Vec::new();
    let ctrl_shift_taken = toggle_uses(state.input_hotkey.as_deref(), "2")
        || toggle_uses(state.language_hotkey.as_deref(), "2")
        || toggle_uses(state.layout_hotkey.as_deref(), "2");
    let alt_shift_taken = toggle_uses(state.input_hotkey.as_deref(), "1")
        || toggle_uses(state.language_hotkey.as_deref(), "1")
        || toggle_uses(state.layout_hotkey.as_deref(), "1");
    let grave_taken = toggle_uses(state.input_hotkey.as_deref(), "4")
        || toggle_uses(state.language_hotkey.as_deref(), "4")
        || toggle_uses(state.layout_hotkey.as_deref(), "4");

    let mut effective = requested;
    let mut fell_back = false;

    if requested == PttBinding::default_binding() && state.has_cjk_ime {
        if !ctrl_shift_taken {
            effective = PttBinding::fallback_binding();
            fell_back = true;
            warnings.push(
                "Detected an IME keyboard layout that uses Ctrl+Space; switched push-to-talk to Ctrl+Shift+Space."
                    .into(),
            );
        } else {
            warnings.push(
                "Detected both a CJK IME layout (Ctrl+Space) and a Ctrl+Shift Windows language hotkey; pick another shortcut in settings."
                    .into(),
            );
        }
    }
    if ctrl_shift_taken && (effective.mods & (MOD_CTRL | MOD_SHIFT)) == (MOD_CTRL | MOD_SHIFT) {
        warnings.push(
            "Windows input-language switching is set to Ctrl+Shift, which may conflict with this push-to-talk shortcut."
                .into(),
        );
    }
    if alt_shift_taken && (effective.mods & (MOD_ALT | MOD_SHIFT)) == (MOD_ALT | MOD_SHIFT) {
        warnings.push(
            "Windows input-language switching is set to Alt+Shift, which may conflict with this push-to-talk shortcut."
                .into(),
        );
    }
    if grave_taken && effective.vk == 0xC0 {
        warnings.push("Windows input-language switching uses the grave accent key.".into());
    }
    ConflictCheck {
        effective,
        warnings,
        fell_back,
    }
}

/// Action stubs run off the hook thread on a single untagged Esc press.
/// M6 and M8 wire real speech stop and drawing clear here.
pub trait SingleEscHandler {
    fn clear_drawings(&mut self);
    fn stop_speech(&mut self);
}

pub fn handle_single_esc(handler: &mut dyn SingleEscHandler) {
    handler.clear_drawings();
    handler.stop_speech();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_chords_and_rejects_plain_keys() {
        assert_eq!(PttBinding::parse("Ctrl+Space").unwrap(), PttBinding::default_binding());
        assert_eq!(
            PttBinding::parse("ctrl+shift+space").unwrap(),
            PttBinding::fallback_binding()
        );
        assert_eq!(
            PttBinding::parse("Ctrl+Shift+Space").unwrap().display(),
            "Ctrl+Shift+Space"
        );
        assert!(PttBinding::parse("F8").is_ok());
        assert!(PttBinding::parse("Space").is_err());
        assert!(PttBinding::parse("a").is_err());
        assert!(PttBinding::parse("Ctrl+").is_err());
    }

    #[test]
    fn ptt_handles_hold_repeat_release_modifier_first_focus_loss_and_timeout() {
        let mut sm = PttStateMachine::new(PttBinding::default_binding());

        // Normal typing and Ctrl+C / Ctrl+V are never swallowed or treated as PTT.
        assert_eq!(
            sm.on_key(b'A' as u16, true, 0, 10),
            PttStep {
                event: None,
                swallow: false
            }
        );
        assert_eq!(
            sm.on_key(VK_SPACE, true, 0, 20),
            PttStep {
                event: None,
                swallow: false
            }
        );
        assert_eq!(
            sm.on_key(VK_LCONTROL, true, 0, 30),
            PttStep {
                event: None,
                swallow: false
            }
        );
        assert_eq!(
            sm.on_key(b'C' as u16, true, 0, 35),
            PttStep {
                event: None,
                swallow: false
            }
        );
        assert_eq!(
            sm.on_key(b'V' as u16, true, 0, 40),
            PttStep {
                event: None,
                swallow: false
            }
        );

        // Agent-tagged Space never triggers PTT.
        assert_eq!(
            sm.on_key(VK_SPACE, true, EVENT_TAG, 50),
            PttStep {
                event: None,
                swallow: false
            }
        );

        // Hold Ctrl+Space -> Down (swallowed), repeat -> ignored (still swallowed), Up -> Up (swallowed).
        assert_eq!(
            sm.on_key(VK_SPACE, true, 0, 100),
            PttStep {
                event: Some(PttEvent::Down),
                swallow: true
            }
        );
        assert_eq!(
            sm.on_key(VK_SPACE, true, 0, 200),
            PttStep {
                event: None,
                swallow: true
            }
        );
        assert_eq!(
            sm.on_key(VK_SPACE, false, 0, 300),
            PttStep {
                event: Some(PttEvent::Up),
                swallow: true
            }
        );

        // Extra Shift held -> does not match Ctrl+Space.
        sm.on_key(VK_LSHIFT, true, 0, 350);
        assert_eq!(
            sm.on_key(VK_SPACE, true, 0, 360),
            PttStep {
                event: None,
                swallow: false
            }
        );
        sm.on_key(VK_LSHIFT, false, 0, 370);

        // Modifier released first -> ends PTT without swallowing modifier key-up.
        assert_eq!(sm.on_key(VK_SPACE, true, 0, 400).event, Some(PttEvent::Down));
        assert_eq!(
            sm.on_key(VK_LCONTROL, false, 0, 500),
            PttStep {
                event: Some(PttEvent::Up),
                swallow: false
            }
        );

        // Focus loss while held releases PTT.
        sm.on_key(VK_LCONTROL, true, 0, 600);
        assert_eq!(sm.on_key(VK_SPACE, true, 0, 610).event, Some(PttEvent::Down));
        assert_eq!(sm.on_focus_lost(), Some(PttEvent::FocusLost));
        assert!(!sm.is_held());

        // Stuck-key safety timeout at 60 s.
        assert_eq!(sm.on_key(VK_SPACE, true, 0, 1_000).event, Some(PttEvent::Down));
        assert_eq!(sm.check_timeout(60_999), None);
        assert_eq!(sm.check_timeout(61_000), Some(PttEvent::Timeout));
        assert!(!sm.is_held());
    }

    #[test]
    fn conflicts_warn_and_fall_back_to_ctrl_shift_space_for_cjk_ime() {
        let clean = check_ptt_conflicts(PttBinding::default_binding(), &LayoutToggleState::default());
        assert!(!clean.fell_back);
        assert!(clean.warnings.is_empty());

        let ime = LayoutToggleState {
            has_cjk_ime: true,
            ..Default::default()
        };
        let res = check_ptt_conflicts(PttBinding::default_binding(), &ime);
        assert!(res.fell_back);
        assert_eq!(res.effective, PttBinding::fallback_binding());
        assert!(!res.warnings.is_empty());

        let lang_ctrl_shift = LayoutToggleState {
            language_hotkey: Some("2".into()),
            has_cjk_ime: true,
            ..Default::default()
        };
        let res2 = check_ptt_conflicts(PttBinding::default_binding(), &lang_ctrl_shift);
        assert!(!res2.fell_back);
        assert!(!res2.warnings.is_empty());

        let alt_shift = LayoutToggleState {
            input_hotkey: Some("1".into()),
            ..Default::default()
        };
        let res3 = check_ptt_conflicts(PttBinding::parse("Alt+Shift+Space").unwrap(), &alt_shift);
        assert!(!res3.fell_back);
        assert!(!res3.warnings.is_empty());
    }

    #[derive(Default)]
    struct StubEsc {
        cleared: u32,
        stopped_speech: u32,
    }
    impl SingleEscHandler for StubEsc {
        fn clear_drawings(&mut self) {
            self.cleared += 1;
        }
        fn stop_speech(&mut self) {
            self.stopped_speech += 1;
        }
    }

    #[test]
    fn single_esc_calls_draw_clear_and_speech_stop_stubs() {
        let mut h = StubEsc::default();
        handle_single_esc(&mut h);
        assert_eq!(h.cleared, 1);
        assert_eq!(h.stopped_speech, 1);
    }
}
