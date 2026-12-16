//! Thin Win32 glue for WindowsFall's single theme module.
//!
//! Reads live Windows High-Contrast (`SPI_GETHIGHCONTRAST` + `GetSysColor`)
//! and Reduce Motion (`SPI_GETCLIENTAREAANIMATION`) flags. Contains zero colour
//! literals; all token values live in `freefall_client_core::theme`.

use freefall_client_core::theme::{AccessibilityFlags, ColorScheme, Palette, Rgb};
use windows::Win32::Foundation::COLORREF;
use windows::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_WINDOW,
    COLOR_WINDOWTEXT, GetSysColor, SYS_COLOR_INDEX,
};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};

fn sys_rgb(index: SYS_COLOR_INDEX) -> Rgb {
    // SAFETY: GetSysColor is a pure system colour read; COLORREF layout is 0x00BBGGRR.
    let cr = unsafe { GetSysColor(index) };
    Rgb::from_bytes((cr & 0xFF) as u8, ((cr >> 8) & 0xFF) as u8, ((cr >> 16) & 0xFF) as u8)
}

/// Query Windows High-Contrast and client-area animation (Reduce Motion) flags.
pub fn system_flags() -> AccessibilityFlags {
    let mut hc = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: properly sized HIGHCONTRASTW out pointer for SPI_GETHIGHCONTRAST.
    let hc_ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some((&mut hc as *mut HIGHCONTRASTW).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok();
    let high_contrast = hc_ok && (hc.dwFlags & HCF_HIGHCONTRASTON) != Default::default();

    let mut animations_enabled: i32 = 1;
    // SAFETY: valid 4-byte Win32 BOOL out pointer for SPI_GETCLIENTAREAANIMATION.
    let anim_ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut animations_enabled as *mut i32).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok();
    let reduce_motion = anim_ok && animations_enabled == 0;

    AccessibilityFlags {
        high_contrast,
        reduce_motion,
    }
}

/// Live OS High-Contrast palette from `GetSysColor`.
pub fn high_contrast_palette() -> Palette {
    Palette::from_system_colors(
        sys_rgb(COLOR_WINDOW),
        sys_rgb(COLOR_WINDOWTEXT),
        sys_rgb(COLOR_HIGHLIGHT),
        sys_rgb(COLOR_HIGHLIGHTTEXT),
        sys_rgb(COLOR_HOTLIGHT),
        sys_rgb(COLOR_GRAYTEXT),
        sys_rgb(COLOR_BTNFACE),
        sys_rgb(COLOR_BTNTEXT),
    )
}

/// Resolve the active palette, always letting Windows High-Contrast override.
pub fn active_palette(preferred: ColorScheme) -> (Palette, AccessibilityFlags) {
    let flags = system_flags();
    let palette = if flags.high_contrast || preferred == ColorScheme::HighContrast {
        high_contrast_palette()
    } else if preferred == ColorScheme::Dark {
        Palette::dark()
    } else {
        Palette::light()
    };
    (palette, flags)
}

/// Convert a core design-token [`Rgb`] into a Win32 [`COLORREF`].
pub const fn colorref(c: Rgb) -> COLORREF {
    COLORREF(c.to_colorref())
}
