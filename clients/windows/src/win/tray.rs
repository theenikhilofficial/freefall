//! Win32 system tray icon (`Shell_NotifyIconW`) and single-instance mutex.
//!
//! Draws crisp 16×16 ARGB state icons purely in code (zero downloaded assets),
//! runs its message loop on a dedicated thread with **zero** polling timers,
//! and releases every icon, menu, window, class, and mutex handle on exit.

use std::ptr;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;

use freefall_client_core::brain::TrayState;
use freefall_client_core::theme::{ColorScheme, CompanionState};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, GetDC, HBITMAP,
    HGDIOBJ, ReleaseDC,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, HICON, ICONINFO, MF_GRAYED,
    MF_SEPARATOR, MF_STRING, PostMessageW, PostQuitMessage, RegisterClassW, SM_CXSMICON, SetForegroundWindow,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, TrackPopupMenuEx, TranslateMessage, UnregisterClassW,
    WINDOW_EX_STYLE, WM_APP, WM_COMMAND, WM_CONTEXTMENU, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP,
    WNDCLASSW, WS_POPUP,
};
use windows::core::{PCWSTR, w};

const SINGLE_INSTANCE_MUTEX: &str = "Local\\WindowsFall.SingleInstance";
const TRAY_CLASS: PCWSTR = w!("WindowsFallTrayWindow");
const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
const WM_TRAY_UPDATE: u32 = WM_APP + 2;
const WM_TRAY_QUIT: u32 = WM_APP + 3;
const ID_HEADER: usize = 1000;
const ID_STOP: usize = 1001;
const ID_QUIT: usize = 1002;
const ID_OPEN: usize = 1003;
const TRAY_ICON_ID: u32 = 1;

/// Named-mutex single-instance guard. Released cleanly on `Drop`.
pub struct SingleInstance(HANDLE);

// SAFETY: mutex handle owned exclusively until Drop.
unsafe impl Send for SingleInstance {}

impl SingleInstance {
    pub fn acquire() -> Result<Self, String> {
        Self::acquire_named(SINGLE_INSTANCE_MUTEX)
    }

    /// Acquire a caller-named mutex (tests use a unique name so an active
    /// desktop WindowsFall instance never breaks test runs).
    pub fn acquire_named(name: &str) -> Result<Self, String> {
        let wide = windows::core::HSTRING::from(name);
        // SAFETY: valid UTF-16 name; handle closed in Drop.
        let handle = unsafe { CreateMutexW(None, false, &wide) }.map_err(|e| format!("CreateMutexW: {e}"))?;
        // SAFETY: immediately follows CreateMutexW on this thread.
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err("WindowsFall is already running.".into());
        }
        Ok(SingleInstance(handle))
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        // SAFETY: valid handle owned by SingleInstance.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct SharedState {
    state: TrayState,
    detail: String,
    on_open: Box<dyn Fn() + Send + Sync>,
    on_stop: Box<dyn Fn() + Send + Sync>,
    on_quit: Box<dyn Fn() + Send + Sync>,
}

static SHARED: OnceLock<Mutex<Option<Arc<Mutex<SharedState>>>>> = OnceLock::new();
static ICONS: OnceLock<Mutex<Option<[isize; 5]>>> = OnceLock::new();

fn state_index(s: TrayState) -> usize {
    match s {
        TrayState::Idle => 0,
        TrayState::Listening => 1,
        TrayState::Thinking => 2,
        TrayState::Acting => 3,
        TrayState::Paused => 4,
    }
}

fn create_state_icon(state: TrayState) -> Result<HICON, String> {
    // SAFETY: GetSystemMetrics is a pure read of the taskbar small-icon metric.
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 32);
    create_state_icon_sized(state, size)
}

pub(crate) fn create_state_icon_sized(state: TrayState, size: i32) -> Result<HICON, String> {
    let size = size.clamp(16, 64);
    let (palette, _) = crate::win::theme::active_palette(ColorScheme::Light);
    let img = crate::tray_art::render_state_icon_rgba(CompanionState::from_tray(state), &palette, size as u32);
    let bgra = img.to_premultiplied_bgra();
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = ptr::null_mut();
    // SAFETY: creates a temporary DIB section sized `size x size`, copies
    // premultiplied pixels from `tray_art`, builds an HICON copy, and frees
    // every temporary GDI object before returning.
    unsafe {
        let hdc = GetDC(None);
        let color_bmp: HBITMAP =
            CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).map_err(|e| {
                ReleaseDC(None, hdc);
                format!("CreateDIBSection: {e}")
            })?;
        ReleaseDC(None, hdc);
        if bits.is_null() {
            let _ = DeleteObject(HGDIOBJ(color_bmp.0));
            return Err("CreateDIBSection returned null bits".into());
        }
        let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), (size * size) as usize);
        pixels.copy_from_slice(&bgra);
        let mask_len = ((size + 15) / 16 * 2 * size) as usize;
        let mask_bits = vec![0u8; mask_len];
        let mask_bmp: HBITMAP = CreateBitmap(size, size, 1, 1, Some(mask_bits.as_ptr().cast()));
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&info).map_err(|e| format!("CreateIconIndirect: {e}"));
        let _ = DeleteObject(HGDIOBJ(color_bmp.0));
        let _ = DeleteObject(HGDIOBJ(mask_bmp.0));
        icon
    }
}

fn fill_tip(nid: &mut NOTIFYICONDATAW, text: &str) {
    nid.szTip.fill(0);
    for (dst, ch) in nid.szTip.iter_mut().take(127).zip(text.encode_utf16()) {
        *dst = ch;
    }
}

fn current_shared() -> Option<Arc<Mutex<SharedState>>> {
    SHARED.get()?.lock().ok()?.as_ref().cloned()
}

fn icon_for(state: TrayState) -> HICON {
    let raw = ICONS
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.map(|arr| arr[state_index(state)]))
        .unwrap_or(0);
    HICON(raw as *mut _)
}

fn update_notify_icon(hwnd: HWND, add: bool) {
    let (state, detail) = match current_shared().and_then(|s| s.lock().ok().map(|g| (g.state, g.detail.clone()))) {
        Some(v) => v,
        None => return,
    };
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY_CALLBACK,
        hIcon: icon_for(state),
        ..Default::default()
    };
    fill_tip(&mut nid, &state.tooltip(&detail));
    // SAFETY: valid initialized NOTIFYICONDATAW with live HWND and HICON.
    unsafe {
        let _ = Shell_NotifyIconW(if add { NIM_ADD } else { NIM_MODIFY }, &nid);
    }
}

fn show_menu(hwnd: HWND) {
    let label = current_shared()
        .and_then(|s| s.lock().ok().map(|g| format!("WindowsFall — {}", g.state.label())))
        .unwrap_or_else(|| "WindowsFall".into());
    let label_w: Vec<u16> = label.encode_utf16().chain(Some(0)).collect();
    // SAFETY: builds a temporary menu, shows it at cursor, and destroys it.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, ID_HEADER, PCWSTR(label_w.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, ID_OPEN, w!("Open WindowsFall"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, ID_STOP, w!("Stop"));
        let _ = AppendMenuW(menu, MF_STRING, ID_QUIT, w!("Quit"));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenuEx(
            menu,
            (TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON).0,
            pt.x,
            pt.y,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY_CALLBACK => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                show_menu(hwnd);
            } else if (ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK)
                && let Some(shared) = current_shared()
                && let Ok(g) = shared.lock()
            {
                (g.on_open)();
            }
            LRESULT(0)
        }
        WM_TRAY_UPDATE => {
            update_notify_icon(hwnd, false);
            LRESULT(0)
        }
        WM_TRAY_QUIT => {
            // SAFETY: ends this tray thread's message loop cleanly.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            if id == ID_OPEN {
                if let Some(shared) = current_shared()
                    && let Ok(g) = shared.lock()
                {
                    (g.on_open)();
                }
            } else if id == ID_STOP {
                if let Some(shared) = current_shared()
                    && let Ok(g) = shared.lock()
                {
                    (g.on_stop)();
                }
            } else if id == ID_QUIT {
                if let Some(shared) = current_shared()
                    && let Ok(g) = shared.lock()
                {
                    (g.on_quit)();
                }
                // SAFETY: ends this tray thread's message loop cleanly.
                unsafe { PostQuitMessage(0) };
            }
            LRESULT(0)
        }
        // SAFETY: standard default processing for everything else.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Handle to a running tray icon thread. Dropping posts quit and joins cleanly.
pub struct TrayHandle {
    hwnd: isize,
    shared: Arc<Mutex<SharedState>>,
    join: Option<JoinHandle<()>>,
}

impl TrayHandle {
    pub fn start(
        initial: TrayState,
        detail: String,
        on_stop: impl Fn() + Send + Sync + 'static,
        on_quit: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::start_with_open(initial, detail, || {}, on_stop, on_quit)
    }

    pub fn start_with_open(
        initial: TrayState,
        detail: String,
        on_open: impl Fn() + Send + Sync + 'static,
        on_stop: impl Fn() + Send + Sync + 'static,
        on_quit: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let shared = Arc::new(Mutex::new(SharedState {
            state: initial,
            detail,
            on_open: Box::new(on_open),
            on_stop: Box::new(on_stop),
            on_quit: Box::new(on_quit),
        }));
        let slot = SHARED.get_or_init(|| Mutex::new(None));
        *slot.lock().map_err(|_| "tray shared poisoned")? = Some(Arc::clone(&shared));

        let (ready_tx, ready_rx) = channel::<Result<isize, String>>();
        let join = std::thread::Builder::new()
            .name("windowsfall-tray".into())
            .spawn(move || {
                let mut icons = [0isize; 5];
                for (idx, st) in [
                    TrayState::Idle,
                    TrayState::Listening,
                    TrayState::Thinking,
                    TrayState::Acting,
                    TrayState::Paused,
                ]
                .into_iter()
                .enumerate()
                {
                    match create_state_icon(st) {
                        Ok(h) => icons[idx] = h.0 as isize,
                        Err(e) => {
                            for prev in icons.iter().take(idx) {
                                if *prev != 0 {
                                    // SAFETY: `icons[..idx]` holds valid owned `HICON` handles created above.
                                    unsafe {
                                        let _ = DestroyIcon(HICON(*prev as *mut _));
                                    }
                                }
                            }
                            let _ = ready_tx.send(Err(e));
                            return;
                        }
                    }
                }
                let icon_slot = ICONS.get_or_init(|| Mutex::new(None));
                if let Ok(mut g) = icon_slot.lock() {
                    *g = Some(icons);
                }

                // SAFETY: creates a hidden window + tray icon on this thread and
                // removes every handle before the thread exits.
                unsafe {
                    let instance = GetModuleHandleW(None).ok().map(|m| HINSTANCE(m.0));
                    let wc = WNDCLASSW {
                        lpfnWndProc: Some(wndproc),
                        hInstance: instance.unwrap_or_default(),
                        lpszClassName: TRAY_CLASS,
                        ..Default::default()
                    };
                    let _ = RegisterClassW(&wc);
                    let hwnd = match CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        TRAY_CLASS,
                        w!("WindowsFall Tray"),
                        WS_POPUP,
                        0,
                        0,
                        0,
                        0,
                        None,
                        None,
                        instance,
                        None,
                    ) {
                        Ok(h) => h,
                        Err(e) => {
                            let _ = UnregisterClassW(TRAY_CLASS, instance);
                            destroy_icons(icon_slot);
                            let _ = ready_tx.send(Err(format!("tray window: {e}")));
                            return;
                        }
                    };
                    update_notify_icon(hwnd, true);
                    let _ = ready_tx.send(Ok(hwnd.0 as isize));

                    let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
                    while let crate::hooks::Pumped::Message = crate::hooks::pumped(GetMessageW(&mut msg, None, 0, 0).0)
                    {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }

                    let nid = NOTIFYICONDATAW {
                        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                        hWnd: hwnd,
                        uID: TRAY_ICON_ID,
                        ..Default::default()
                    };
                    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                    let _ = DestroyWindow(hwnd);
                    let _ = UnregisterClassW(TRAY_CLASS, instance);
                    destroy_icons(icon_slot);
                }
            })
            .map_err(|e| format!("tray spawn: {e}"))?;

        let hwnd = ready_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "tray thread did not start")??;
        Ok(TrayHandle {
            hwnd,
            shared,
            join: Some(join),
        })
    }

    pub fn set_state(&self, state: TrayState, detail: impl Into<String>) {
        if let Ok(mut g) = self.shared.lock() {
            g.state = state;
            g.detail = detail.into();
        }
        // SAFETY: wakes the tray window thread without polling.
        unsafe {
            let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), WM_TRAY_UPDATE, WPARAM(0), LPARAM(0));
        }
    }

    /// Expose the hidden tray HWND strictly for clean unit/smoke tests.
    pub fn hwnd_raw(&self) -> isize {
        self.hwnd
    }

    pub fn close(&mut self) {
        if let Some(join) = self.join.take() {
            // SAFETY: asks the tray message loop to exit cleanly.
            unsafe {
                let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), WM_TRAY_QUIT, WPARAM(0), LPARAM(0));
            }
            let _ = join.join();
            if let Some(slot) = SHARED.get()
                && let Ok(mut g) = slot.lock()
            {
                *g = None;
            }
        }
    }
}

impl Drop for TrayHandle {
    fn drop(&mut self) {
        self.close();
    }
}

fn destroy_icons(slot: &Mutex<Option<[isize; 5]>>) {
    if let Ok(mut g) = slot.lock()
        && let Some(icons) = g.take()
    {
        for raw in icons {
            if raw != 0 {
                // SAFETY: destroys HICON created by create_state_icon on this thread.
                unsafe {
                    let _ = DestroyIcon(HICON(raw as *mut _));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn single_instance_rejects_second_holder_and_releases_on_drop() {
        let unique = format!("Local\\WindowsFall.SingleInstance.Test.{}", std::process::id());
        let first = SingleInstance::acquire_named(&unique).expect("first mutex acquire");
        assert!(
            SingleInstance::acquire_named(&unique).is_err(),
            "second instance must be refused"
        );
        drop(first);
        let _reacquired = SingleInstance::acquire_named(&unique).expect("released mutex can be reacquired");
    }

    #[test]
    fn tray_starts_updates_states_dispatches_stop_and_cleans_up() {
        let stopped = Arc::new(AtomicBool::new(false));
        let stop_cb = Arc::clone(&stopped);
        let mut tray = TrayHandle::start(
            TrayState::Idle,
            "starting".into(),
            move || stop_cb.store(true, Ordering::SeqCst),
            || {},
        )
        .expect("start tray");
        for st in [
            TrayState::Listening,
            TrayState::Thinking,
            TrayState::Acting,
            TrayState::Paused,
            TrayState::Idle,
        ] {
            tray.set_state(st, st.label());
        }
        // Trigger menu Stop command directly via WM_COMMAND.
        // SAFETY: posts `WM_COMMAND` to this test's live hidden tray window handle.
        unsafe {
            let _ = PostMessageW(
                Some(HWND(tray.hwnd_raw() as *mut _)),
                WM_COMMAND,
                WPARAM(ID_STOP),
                LPARAM(0),
            );
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !stopped.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(stopped.load(Ordering::SeqCst), "tray Stop command did not fire");
        tray.close();
    }
}
