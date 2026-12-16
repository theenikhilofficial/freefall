//! WindowsFall design tokens (OS-neutral single source of truth).
//!
//! Candidate A (Cobalt) blue-and-white identity with original shapes and
//! WCAG 2.1-verified contrast across Light, Dark, and High-Contrast modes.
//! Never rely on colour alone: every [`CompanionState`] pairs a distinct colour
//! with a distinct [`StateGlyph`].
//!
//! `warning` is reserved exclusively for rare safety notices (for example an
//! elevated UAC window warning); never use it in window chrome, the tray, the
//! companion cursor, or the app icon.

use crate::brain::TrayState;

/// Opaque sRGB colour (`0xRRGGBB`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb(pub u32);

impl Rgb {
    pub const fn new(hex: u32) -> Self {
        Rgb(hex & 0x00FF_FFFF)
    }

    pub const fn from_bytes(r: u8, g: u8, b: u8) -> Self {
        Rgb(((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
    }

    pub const fn r(self) -> u8 {
        ((self.0 >> 16) & 0xFF) as u8
    }

    pub const fn g(self) -> u8 {
        ((self.0 >> 8) & 0xFF) as u8
    }

    pub const fn b(self) -> u8 {
        (self.0 & 0xFF) as u8
    }

    pub const fn tuple(self) -> (u8, u8, u8) {
        (self.r(), self.g(), self.b())
    }

    /// Win32 `COLORREF` (`0x00BBGGRR`).
    pub const fn to_colorref(self) -> u32 {
        ((self.b() as u32) << 16) | ((self.g() as u32) << 8) | (self.r() as u32)
    }

    /// Premultiplied BGRA pixel for 32-bit top-down Win32 DIB sections.
    pub const fn to_premultiplied_bgra(self, alpha: u8) -> u32 {
        let a = alpha as u16;
        let pr = (self.r() as u16 * a) / 255;
        let pg = (self.g() as u16 * a) / 255;
        let pb = (self.b() as u16 * a) / 255;
        ((alpha as u32) << 24) | ((pr as u32) << 16) | ((pg as u32) << 8) | (pb as u32)
    }

    /// Straight ARGB (`0xAARRGGBB`).
    pub const fn to_argb(self, alpha: u8) -> u32 {
        ((alpha as u32) << 24) | (self.0 & 0x00FF_FFFF)
    }

    /// WCAG 2.1 relative luminance (`0.0` black .. `1.0` white).
    pub fn relative_luminance(self) -> f64 {
        fn channel(v: u8) -> f64 {
            let c = v as f64 / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * channel(self.r()) + 0.7152 * channel(self.g()) + 0.0722 * channel(self.b())
    }

    /// WCAG 2.1 contrast ratio (`1.0` .. `21.0`).
    pub fn contrast_ratio(self, other: Rgb) -> f64 {
        let l1 = self.relative_luminance();
        let l2 = other.relative_luminance();
        (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
    }

    /// Linear blend toward `other` (`t` clamped `0.0..=1.0`).
    pub fn mix(self, other: Rgb, t: f64) -> Rgb {
        let t = t.clamp(0.0, 1.0);
        let ch = |a: u8, b: u8| (a as f64 + (b as f64 - a as f64) * t).round().clamp(0.0, 255.0) as u8;
        Rgb::from_bytes(
            ch(self.r(), other.r()),
            ch(self.g(), other.g()),
            ch(self.b(), other.b()),
        )
    }
}

/// Pure white and pure black utility constants.
pub const WHITE: Rgb = Rgb::new(0xFFFFFF);
pub const BLACK: Rgb = Rgb::new(0x000000);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorScheme {
    Light,
    Dark,
    HighContrast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AccessibilityFlags {
    pub high_contrast: bool,
    pub reduce_motion: bool,
}

/// Complete colour token set for one scheme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub scheme: ColorScheme,
    pub primary: Rgb,
    pub primary_hover: Rgb,
    pub primary_pressed: Rgb,
    pub primary_subtle: Rgb,
    pub on_primary: Rgb,
    pub surface: Rgb,
    pub surface_raised: Rgb,
    pub border: Rgb,
    pub text: Rgb,
    pub text_muted: Rgb,
    pub focus_ring: Rgb,
    pub info: Rgb,
    /// `done` uses primary blue + check glyph (never green).
    pub success: Rgb,
    /// Reserved ONLY for rare safety notices (e.g. elevated UAC window warning).
    pub warning: Rgb,
    pub danger: Rgb,
    /// Distinct cool indigo for attention-requiring confirmation pills.
    pub confirm: Rgb,
    /// Distinct companion/tray state fills.
    pub state_idle: Rgb,
    pub state_listening: Rgb,
    pub state_thinking: Rgb,
    pub state_working: Rgb,
    pub state_waiting: Rgb,
    pub state_paused: Rgb,
    pub state_error: Rgb,
    pub state_done: Rgb,
    /// High-contrast rim around icons/companion so marks stay legible on any wallpaper.
    pub icon_rim: Rgb,
}

impl Palette {
    /// Approved Candidate A (Cobalt) Light palette.
    pub const fn light() -> Self {
        Palette {
            scheme: ColorScheme::Light,
            primary: Rgb::new(0x1D4ED8),
            primary_hover: Rgb::new(0x1E40AF),
            primary_pressed: Rgb::new(0x1E3A8A),
            primary_subtle: Rgb::new(0xEBF2FE),
            on_primary: Rgb::new(0xFFFFFF),
            surface: Rgb::new(0xFFFFFF),
            surface_raised: Rgb::new(0xF3F6FB),
            border: Rgb::new(0xCBD5E1),
            text: Rgb::new(0x0F172A),
            text_muted: Rgb::new(0x475569),
            focus_ring: Rgb::new(0x1D4ED8),
            info: Rgb::new(0x1D4ED8),
            success: Rgb::new(0x1D4ED8),
            warning: Rgb::new(0x92400E),
            danger: Rgb::new(0xB91C1C),
            confirm: Rgb::new(0x4338CA),
            state_idle: Rgb::new(0x3B6291),
            state_listening: Rgb::new(0x0369A1),
            state_thinking: Rgb::new(0x1D4ED8),
            state_working: Rgb::new(0x1E3A8A),
            state_waiting: Rgb::new(0x4338CA),
            state_paused: Rgb::new(0x475569),
            state_error: Rgb::new(0xB91C1C),
            state_done: Rgb::new(0x1D4ED8),
            icon_rim: Rgb::new(0xFFFFFF),
        }
    }

    /// Approved Candidate A (Cobalt) Dark palette.
    pub const fn dark() -> Self {
        Palette {
            scheme: ColorScheme::Dark,
            primary: Rgb::new(0x60A5FA),
            primary_hover: Rgb::new(0x93C5FD),
            primary_pressed: Rgb::new(0x3B82F6),
            primary_subtle: Rgb::new(0x172554),
            on_primary: Rgb::new(0x0B1220),
            surface: Rgb::new(0x0B1220),
            surface_raised: Rgb::new(0x131E33),
            border: Rgb::new(0x334155),
            text: Rgb::new(0xF1F5F9),
            text_muted: Rgb::new(0x94A3B8),
            focus_ring: Rgb::new(0x60A5FA),
            info: Rgb::new(0x60A5FA),
            success: Rgb::new(0x60A5FA),
            warning: Rgb::new(0xFBBF24),
            danger: Rgb::new(0xF87171),
            confirm: Rgb::new(0xA5B4FC),
            state_idle: Rgb::new(0x7DA7D9),
            state_listening: Rgb::new(0x38BDF8),
            state_thinking: Rgb::new(0x60A5FA),
            state_working: Rgb::new(0x93C5FD),
            state_waiting: Rgb::new(0xA5B4FC),
            state_paused: Rgb::new(0x94A3B8),
            state_error: Rgb::new(0xF87171),
            state_done: Rgb::new(0x60A5FA),
            icon_rim: Rgb::new(0x0B1220),
        }
    }

    /// Canonical Windows High-Contrast Black baseline for tests and contact
    /// sheets. On Windows at runtime, `win::theme::high_contrast_palette()`
    /// reads live `GetSysColor` values via [`Palette::from_system_colors`].
    pub const fn high_contrast_baseline() -> Self {
        Self::from_system_colors(
            Rgb::new(0x000000), // COLOR_WINDOW
            Rgb::new(0xFFFFFF), // COLOR_WINDOWTEXT
            Rgb::new(0x1AEBFF), // COLOR_HIGHLIGHT
            Rgb::new(0x000000), // COLOR_HIGHLIGHTTEXT
            Rgb::new(0xFFFF00), // COLOR_HOTLIGHT
            Rgb::new(0x3FF23F), // COLOR_GRAYTEXT
            Rgb::new(0x000000), // COLOR_BTNFACE
            Rgb::new(0xFFFFFF), // COLOR_BTNTEXT
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub const fn from_system_colors(
        window: Rgb,
        window_text: Rgb,
        highlight: Rgb,
        highlight_text: Rgb,
        hotlight: Rgb,
        gray_text: Rgb,
        btn_face: Rgb,
        btn_text: Rgb,
    ) -> Self {
        Palette {
            scheme: ColorScheme::HighContrast,
            primary: highlight,
            primary_hover: hotlight,
            primary_pressed: window_text,
            primary_subtle: btn_face,
            on_primary: highlight_text,
            surface: window,
            surface_raised: btn_face,
            border: btn_text,
            text: window_text,
            text_muted: gray_text,
            focus_ring: highlight,
            info: hotlight,
            success: highlight,
            warning: hotlight,
            danger: Rgb::new(0xFF6B6B),
            confirm: hotlight,
            state_idle: window_text,
            state_listening: highlight,
            state_thinking: highlight,
            state_working: hotlight,
            state_waiting: hotlight,
            state_paused: gray_text,
            state_error: Rgb::new(0xFF6B6B),
            state_done: highlight,
            icon_rim: window,
        }
    }

    pub fn for_state(&self, state: CompanionState) -> StateVisual {
        let color = match state {
            CompanionState::Idle => self.state_idle,
            CompanionState::Listening => self.state_listening,
            CompanionState::Thinking => self.state_thinking,
            CompanionState::Working => self.state_working,
            CompanionState::Waiting => self.state_waiting,
            CompanionState::Paused => self.state_paused,
            CompanionState::Error => self.state_error,
            CompanionState::Done => self.state_done,
        };
        StateVisual {
            state,
            color,
            glyph: state.glyph(),
            word: state.word(),
        }
    }

    /// Contrast of text drawn directly on a filled badge/icon of `state` colour.
    pub fn glyph_on_state(&self, state: CompanionState) -> Rgb {
        let bg = self.for_state(state).color;
        if WHITE.contrast_ratio(bg) >= self.on_primary.contrast_ratio(bg) {
            WHITE
        } else {
            self.on_primary
        }
    }

    /// Text/icon colour pairs checked by the contrast test suite.
    pub fn contrast_checks(&self) -> Vec<(&'static str, Rgb, Rgb, f64)> {
        let mut checks = vec![
            ("text on surface", self.text, self.surface, 4.5),
            ("text on surface_raised", self.text, self.surface_raised, 4.5),
            ("text_muted on surface", self.text_muted, self.surface, 4.5),
            (
                "text_muted on surface_raised",
                self.text_muted,
                self.surface_raised,
                4.5,
            ),
            ("on_primary on primary", self.on_primary, self.primary, 4.5),
            ("on_primary on primary_hover", self.on_primary, self.primary_hover, 4.5),
            (
                "on_primary on primary_pressed",
                self.on_primary,
                self.primary_pressed,
                4.5,
            ),
            ("primary text on surface", self.primary, self.surface, 4.5),
            ("primary text on primary_subtle", self.primary, self.primary_subtle, 4.5),
            ("focus_ring on surface", self.focus_ring, self.surface, 3.0),
            (
                "focus_ring on surface_raised",
                self.focus_ring,
                self.surface_raised,
                3.0,
            ),
            ("info on surface", self.info, self.surface, 4.5),
            ("success on surface", self.success, self.surface, 4.5),
            ("warning on surface", self.warning, self.surface, 4.5),
            ("danger on surface", self.danger, self.surface, 4.5),
            ("confirm on surface", self.confirm, self.surface, 4.5),
            ("state_idle on surface", self.state_idle, self.surface, 3.0),
            ("state_listening on surface", self.state_listening, self.surface, 3.0),
            ("state_thinking on surface", self.state_thinking, self.surface, 3.0),
            ("state_working on surface", self.state_working, self.surface, 3.0),
            ("state_waiting on surface", self.state_waiting, self.surface, 3.0),
            ("state_paused on surface", self.state_paused, self.surface, 3.0),
            ("state_error on surface", self.state_error, self.surface, 3.0),
            ("state_done on surface", self.state_done, self.surface, 3.0),
        ];
        // In Light/Dark our focus ring also clears the border colour; in OS
        // High Contrast, Windows defines COLOR_HIGHLIGHT vs COLOR_BTNTEXT and
        // focus rings are drawn offset directly onto COLOR_WINDOW.
        if self.scheme != ColorScheme::HighContrast {
            checks.push(("focus_ring vs border", self.focus_ring, self.border, 3.0));
        }
        checks
    }
}

/// Distinct visual glyph for every state so colour is never the sole indicator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StateGlyph {
    CursorDot,
    VoiceRings,
    ShimmerDots,
    TrailArrow,
    CountdownRing,
    PauseBars,
    Exclamation,
    Check,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompanionState {
    Idle,
    Listening,
    Thinking,
    Working,
    Waiting,
    Paused,
    Error,
    Done,
}

impl CompanionState {
    pub const ALL: [CompanionState; 8] = [
        CompanionState::Idle,
        CompanionState::Listening,
        CompanionState::Thinking,
        CompanionState::Working,
        CompanionState::Waiting,
        CompanionState::Paused,
        CompanionState::Error,
        CompanionState::Done,
    ];

    pub const fn from_tray(state: TrayState) -> Self {
        match state {
            TrayState::Idle => CompanionState::Idle,
            TrayState::Listening => CompanionState::Listening,
            TrayState::Thinking => CompanionState::Thinking,
            TrayState::Acting => CompanionState::Working,
            TrayState::Paused => CompanionState::Paused,
        }
    }

    pub const fn glyph(self) -> StateGlyph {
        match self {
            CompanionState::Idle => StateGlyph::CursorDot,
            CompanionState::Listening => StateGlyph::VoiceRings,
            CompanionState::Thinking => StateGlyph::ShimmerDots,
            CompanionState::Working => StateGlyph::TrailArrow,
            CompanionState::Waiting => StateGlyph::CountdownRing,
            CompanionState::Paused => StateGlyph::PauseBars,
            CompanionState::Error => StateGlyph::Exclamation,
            CompanionState::Done => StateGlyph::Check,
        }
    }

    pub const fn word(self) -> &'static str {
        match self {
            CompanionState::Idle => "Idle",
            CompanionState::Listening => "Listening",
            CompanionState::Thinking => "Thinking",
            CompanionState::Working => "Working",
            CompanionState::Waiting => "Waiting for you",
            CompanionState::Paused => "Paused",
            CompanionState::Error => "Error",
            CompanionState::Done => "Done",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateVisual {
    pub state: CompanionState,
    pub color: Rgb,
    pub glyph: StateGlyph,
    pub word: &'static str,
}

/// Ensure a protocol-supplied draw overlay ink colour stays legible (`>= min_ratio`)
/// against `bg`; blends toward black or white (whichever reaches higher contrast).
pub fn clamp_draw_color(ink: Rgb, bg: Rgb, min_ratio: f64) -> Rgb {
    if ink.contrast_ratio(bg) >= min_ratio {
        return ink;
    }
    let target = if WHITE.contrast_ratio(bg) >= BLACK.contrast_ratio(bg) {
        WHITE
    } else {
        BLACK
    };
    for step in 1..=20 {
        let candidate = ink.mix(target, step as f64 / 20.0);
        if candidate.contrast_ratio(bg) >= min_ratio {
            return candidate;
        }
    }
    target
}

/// Corner radii in DIP.
pub struct Radius;
impl Radius {
    pub const KEYCAP: f32 = 5.0;
    pub const BUTTON: f32 = 7.0;
    pub const SEGMENT: f32 = 7.0;
    pub const FIELD: f32 = 8.0;
    pub const CARD: f32 = 10.0;
    pub const WINDOW: f32 = 12.0;
    pub const BUBBLE: f32 = 14.0;
    pub const POPOVER: f32 = 14.0;
}

/// Spacing scale in DIP.
pub struct Space;
impl Space {
    pub const S4: f32 = 4.0;
    pub const S6: f32 = 6.0;
    pub const S8: f32 = 8.0;
    pub const S12: f32 = 12.0;
    pub const S16: f32 = 16.0;
    pub const S20: f32 = 20.0;
    pub const S24: f32 = 24.0;
    pub const S32: f32 = 32.0;
    pub const POPOVER_PADDING: f32 = 14.0;
}

/// Type scale in DIP (`Segoe UI Variable` / `Segoe UI`, `Cascadia Mono` / `Consolas`).
pub struct TypeScale;
impl TypeScale {
    pub const DISPLAY: f32 = 26.0;
    pub const TITLE: f32 = 15.0;
    pub const HEADLINE: f32 = 13.0;
    pub const BODY: f32 = 13.0;
    pub const BUBBLE: f32 = 13.5;
    pub const LABEL: f32 = 12.0;
    pub const CALLOUT: f32 = 12.0;
    pub const CAPTION: f32 = 11.0;
    pub const MONO: f32 = 11.0;
}

/// Elevation shadow tokens (never used as flat borders in High-Contrast mode).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    pub offset_y: f32,
    pub blur: f32,
    pub alpha: u8,
}

impl Shadow {
    pub const POPOVER: Shadow = Shadow {
        offset_y: 6.0,
        blur: 18.0,
        alpha: 40,
    };
    pub const CARD: Shadow = Shadow {
        offset_y: 1.0,
        blur: 3.0,
        alpha: 24,
    };
}

/// Motion durations in milliseconds (collapsed to zero when `reduce_motion` is true).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Motion {
    pub micro_ms: u32,
    pub fast_ms: u32,
    pub base_ms: u32,
    pub slow_ms: u32,
    pub shimmer_period_ms: u32,
    pub breath_period_ms: u32,
}

impl Motion {
    pub const fn for_flags(flags: AccessibilityFlags) -> Self {
        if flags.reduce_motion {
            Motion {
                micro_ms: 0,
                fast_ms: 0,
                base_ms: 0,
                slow_ms: 0,
                shimmer_period_ms: 0,
                breath_period_ms: 0,
            }
        } else {
            Motion {
                micro_ms: 120,
                fast_ms: 180,
                base_ms: 240,
                slow_ms: 400,
                shimmer_period_ms: 1_100,
                breath_period_ms: 3_600,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_palette_meets_wcag_thresholds() {
        for palette in [Palette::light(), Palette::dark(), Palette::high_contrast_baseline()] {
            for (label, fg, bg, min_ratio) in palette.contrast_checks() {
                let ratio = fg.contrast_ratio(bg);
                assert!(
                    ratio >= min_ratio,
                    "{:?} {label}: {ratio:.2}:1 < {min_ratio:.1}:1 (#{:06X} on #{:06X})",
                    palette.scheme,
                    fg.0,
                    bg.0
                );
            }
        }
    }

    #[test]
    fn every_state_has_distinct_glyph_and_expected_brand_rules() {
        let light = Palette::light();
        let dark = Palette::dark();
        let mut glyphs = HashSet::new();
        for st in CompanionState::ALL {
            assert!(glyphs.insert(st.glyph()), "duplicate glyph for {st:?}");
        }
        assert_eq!(glyphs.len(), CompanionState::ALL.len());
        // Done uses primary blue + check glyph (not green).
        assert_eq!(light.for_state(CompanionState::Done).color, light.primary);
        assert_eq!(dark.for_state(CompanionState::Done).color, dark.primary);
        assert_eq!(light.for_state(CompanionState::Done).glyph, StateGlyph::Check);
        // Paused is calm slate (not amber/warning).
        assert_ne!(light.for_state(CompanionState::Paused).color, light.warning);
        assert_ne!(dark.for_state(CompanionState::Paused).color, dark.warning);
        // Confirm uses distinct indigo.
        assert_ne!(light.confirm, light.primary);
        assert_ne!(light.confirm, light.warning);
        // Error stays red and differs from primary.
        assert_ne!(light.state_error, light.primary);
        // Tray states map 1:1 to companion states.
        for t in [
            TrayState::Idle,
            TrayState::Listening,
            TrayState::Thinking,
            TrayState::Acting,
            TrayState::Paused,
        ] {
            let _ = light.for_state(CompanionState::from_tray(t));
        }
    }

    #[test]
    fn clamp_draw_color_lifts_unreadable_model_ink() {
        let faint = Rgb::new(0xEEEEEE);
        let bg = Rgb::new(0xFFFFFF);
        let clamped = clamp_draw_color(faint, bg, 3.0);
        assert!(clamped.contrast_ratio(bg) >= 3.0, "got {}", clamped.contrast_ratio(bg));
        // Already-readable colours stay untouched.
        let primary = Palette::light().primary;
        assert_eq!(clamp_draw_color(primary, bg, 3.0), primary);
    }

    #[test]
    fn reduce_motion_zeroes_all_durations() {
        let reduced = Motion::for_flags(AccessibilityFlags {
            high_contrast: false,
            reduce_motion: true,
        });
        assert_eq!(reduced.base_ms, 0);
        assert_eq!(reduced.shimmer_period_ms, 0);
        assert_eq!(reduced.breath_period_ms, 0);
    }
}
