//! Native Win32 Cobalt UI window for WindowsFall (M9-mini).
//!
//! Styled exclusively from [`crate::win::theme::active_palette`] (zero colour
//! literals here), runs its message loop on a dedicated UI thread with zero
//! polling timers, never runs network/Python/capture calls on the UI thread,
//! hides on `[X]` so tray + shortcuts keep running, and frees every GDI/HWND
//! handle cleanly on quit.

use std::collections::VecDeque;
use std::ptr;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use freefall_client_core::brain::{PROVIDERS, TrayState};
use freefall_client_core::privacy::TargetBinding;
use freefall_client_core::protocol::Mode;
use freefall_client_core::secrets::zero_string;
use freefall_client_core::theme::ColorScheme;
use freefall_client_core::ui::{
    CREDIT_FOOTER, DRIVE_DISABLED_NOTE, GEMINI_KEY_HELP, MODE_BACKGROUND_LABEL, MODE_PRACTICE_LABEL, StatusCardState,
    default_model_for_provider, provider_needs_key,
};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DEFAULT_PITCH,
    DT_LEFT, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, EndPaint, FW_BOLD, FW_NORMAL, FillRect, HBRUSH, HDC,
    HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;
use windows::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, BS_AUTORADIOBUTTON, BS_PUSHBUTTON, CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL,
    CBN_KILLFOCUS, CBN_SELCHANGE, CBS_AUTOHSCROLL, CBS_DROPDOWN, CBS_DROPDOWNLIST, CallWindowProcW, CreateWindowExW,
    DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE,
    ES_PASSWORD, ES_READONLY, GWLP_USERDATA, GWLP_WNDPROC, GetClientRect, GetDlgCtrlID, GetDlgItem, GetMessageW,
    GetParent, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, HICON, HMENU, ICON_BIG, ICON_SMALL, IDC_ARROW,
    IsDialogMessageW, LoadCursorW, MB_ICONINFORMATION, MB_OK, MSG, MessageBoxW, PostMessageW, PostQuitMessage,
    RegisterClassW, SW_HIDE, SW_SHOWNORMAL, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowTextW,
    ShowWindow, TranslateMessage, UnregisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CHAR, WM_CLOSE,
    WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLORDLG, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DESTROY,
    WM_ERASEBKGND, WM_KEYDOWN, WM_PAINT, WM_SETFONT, WM_SETICON, WNDCLASSW, WNDPROC, WS_BORDER, WS_CAPTION, WS_CHILD,
    WS_GROUP, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{PCWSTR, w};

use crate::win::monitor::StopEvent;
use crate::win::probe::SelectableApp;
use crate::win::theme::{active_palette, colorref};

const WM_APP_UPDATE: u32 = WM_APP + 20;
const WM_APP_SHOW: u32 = WM_APP + 21;
const WM_APP_DESTROY: u32 = WM_APP + 22;

const BM_GETCHECK_MSG: u32 = 240;
const BM_SETCHECK_MSG: u32 = 241;
const BST_CHECKED_VAL: usize = 1;
const BST_UNCHECKED_VAL: usize = 0;

const CLIENT_W: i32 = 560;
const CLIENT_H: i32 = 720;
const HEADER_H: i32 = 50;

const ID_COMBO_PROVIDER: i32 = 2001;
const ID_COMBO_MODEL: i32 = 2002;
const ID_BTN_REFRESH_MODELS: i32 = 2003;
const ID_EDIT_KEY: i32 = 2004;
const ID_LBL_KEY_STATE: i32 = 2005;
const ID_BTN_SAVE_KEY: i32 = 2006;
const ID_BTN_DELETE_KEY: i32 = 2007;
const ID_BTN_TEST_KEY: i32 = 2008;
const ID_BTN_GEMINI_HELP: i32 = 2009;
const ID_BTN_CONSENT_ACCEPT: i32 = 2010;
const ID_BTN_CONSENT_REVOKE: i32 = 2011;
const ID_EDIT_DISCLOSURE: i32 = 2012;
const ID_RADIO_PRACTICE: i32 = 2013;
const ID_RADIO_BACKGROUND: i32 = 2014;
const ID_LBL_DRIVE: i32 = 2015;
const ID_COMBO_TARGET: i32 = 2016;
const ID_BTN_REFRESH_APPS: i32 = 2017;
const ID_EDIT_COMMAND: i32 = 2018;
const ID_BTN_SEND: i32 = 2019;
const ID_EDIT_STATUS: i32 = 2020;
const ID_BTN_STOP: i32 = 2021;
const ID_BTN_QUIT: i32 = 2022;
const ID_LBL_FOOTER: i32 = 2023;
const ID_LBL_STATIC_BASE: i32 = 2100;

/// User action sent asynchronously from the Win32 UI thread to the controller loop.
#[derive(Debug, Clone)]
pub enum UiCommand {
    RefreshApps,
    RefreshModels {
        provider: String,
    },
    SaveKey {
        provider: String,
        key: String,
    },
    DeleteKey {
        provider: String,
    },
    TestKey {
        provider: String,
        model: String,
        unsaved_key: String,
    },
    ShowGeminiHelp,
    AcceptConsent {
        provider: String,
        model: String,
    },
    RevokeConsent,
    SelectProvider {
        provider: String,
        model: String,
    },
    ApplyModel {
        provider: String,
        model: String,
    },
    ModeChanged {
        mode: Mode,
        target_binding: Option<TargetBinding>,
        target_label: Option<String>,
    },
    RunText {
        provider: String,
        model: String,
        mode: Mode,
        target_binding: Option<TargetBinding>,
        target_label: Option<String>,
        text: String,
    },
    Stop,
    Quit,
}

/// Complete state snapshot displayed inside the WindowsFall window.
#[derive(Debug, Clone)]
pub struct UiSnapshot {
    pub provider: String,
    pub model: String,
    pub disclosure_accepted: bool,
    pub disclosure_summary: String,
    pub key_status: String,
    pub apps: Vec<SelectableApp>,
    pub tray_state: TrayState,
    pub header_detail: String,
    pub status: StatusCardState,
    pub models_list: Vec<String>,
    pub running_task: bool,
}

/// State update posted from controller/worker threads back to the UI thread.
#[derive(Debug, Clone)]
pub enum UiUpdate {
    ShowWindow,
    SetSnapshot(UiSnapshot),
    SetStatus {
        status: StatusCardState,
        tray_state: TrayState,
        header_detail: String,
        running_task: bool,
    },
    SetHeader {
        tray_state: TrayState,
        header_detail: String,
    },
    SetKeyStatus(String),
    SetApps(Vec<SelectableApp>),
    SetModels {
        models: Vec<String>,
        status_note: Option<String>,
    },
    SetConsent {
        accepted: bool,
        summary: String,
        status_note: String,
    },
    ShowInfoBox {
        title: String,
        body: String,
    },
    ClearCommandBox,
}

/// Handle to the running Win32 main window thread.
pub struct MainWindow {
    hwnd: isize,
    updates: Arc<Mutex<VecDeque<UiUpdate>>>,
    join: Option<JoinHandle<()>>,
}

impl MainWindow {
    /// Start the Cobalt Win32 main window on its own message-loop thread.
    pub fn start(
        initial: UiSnapshot,
        show_immediately: bool,
        wake_event: Option<Arc<StopEvent>>,
        on_cmd: impl Fn(UiCommand) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let updates = Arc::new(Mutex::new(VecDeque::new()));
        let updates_ui = Arc::clone(&updates);
        let cmd_cb: Arc<dyn Fn(UiCommand) + Send + Sync> = Arc::new(on_cmd);
        let (ready_tx, ready_rx) = channel::<Result<isize, String>>();

        let join = std::thread::Builder::new()
            .name("windowsfall-ui".into())
            .spawn(move || {
                run_ui_thread(initial, show_immediately, updates_ui, cmd_cb, wake_event, ready_tx);
            })
            .map_err(|e| format!("failed to spawn UI thread: {e}"))?;

        let hwnd = ready_rx
            .recv()
            .map_err(|_| "UI thread exited before window creation".to_string())??;

        Ok(MainWindow {
            hwnd,
            updates,
            join: Some(join),
        })
    }

    pub fn show(&self) {
        if self.hwnd == 0 {
            return;
        }
        // SAFETY: self.hwnd is our live window until shutdown posts WM_APP_DESTROY.
        unsafe {
            let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), WM_APP_SHOW, WPARAM(0), LPARAM(0));
        }
    }

    pub fn post_update(&self, update: UiUpdate) {
        if self.hwnd == 0 {
            return;
        }
        if let Ok(mut q) = self.updates.lock() {
            if q.len() >= 128 {
                let _ = q.pop_front();
            }
            q.push_back(update);
        }
        // SAFETY: wakes the UI thread to drain updates on its own message loop.
        unsafe {
            let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), WM_APP_UPDATE, WPARAM(0), LPARAM(0));
        }
    }

    pub fn shutdown(&mut self) {
        if self.hwnd != 0 {
            // SAFETY: asks the UI thread to DestroyWindow and exit its GetMessageW loop.
            unsafe {
                let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), WM_APP_DESTROY, WPARAM(0), LPARAM(0));
            }
            self.hwnd = 0;
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }

    #[cfg(test)]
    pub(crate) fn raw_hwnd(&self) -> isize {
        self.hwnd
    }
}

impl Drop for MainWindow {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct WindowState {
    dpi: u32,
    updates: Arc<Mutex<VecDeque<UiUpdate>>>,
    on_cmd: Arc<dyn Fn(UiCommand) + Send + Sync>,
    wake_event: Option<Arc<StopEvent>>,
    snapshot: UiSnapshot,
    updating_controls: bool,
    last_sent_model: String,
    font_body: HFONT,
    font_bold: HFONT,
    font_title: HFONT,
    brush_surface: HBRUSH,
    brush_raised: HBRUSH,
    brush_primary: HBRUSH,
    brush_border: HBRUSH,
    icon_sm: HICON,
    icon_lg: HICON,
}

impl WindowState {
    fn free_gdi_objects(&mut self) {
        // SAFETY: destroys GDI objects created by this WindowState once on WM_DESTROY.
        unsafe {
            for font in [&mut self.font_body, &mut self.font_bold, &mut self.font_title] {
                if !font.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(font.0));
                    font.0 = ptr::null_mut();
                }
            }
            for brush in [
                &mut self.brush_surface,
                &mut self.brush_raised,
                &mut self.brush_primary,
                &mut self.brush_border,
            ] {
                if !brush.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(brush.0));
                    brush.0 = ptr::null_mut();
                }
            }
            for icon in [&mut self.icon_sm, &mut self.icon_lg] {
                if !icon.0.is_null() {
                    let _ = DestroyIcon(*icon);
                    icon.0 = ptr::null_mut();
                }
            }
        }
    }

    fn emit(&self, cmd: UiCommand) {
        (self.on_cmd)(cmd);
        if let Some(w) = &self.wake_event {
            w.signal();
        }
    }
}

fn px(dpi: u32, logical: i32) -> i32 {
    ((logical as f32 * dpi as f32) / 96.0).round() as i32
}

/// Normalize LF newlines into CRLF for Win32 multiline `EDIT` controls.
pub fn to_win32_lines(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    let mut prev_cr = false;
    for ch in s.chars() {
        if ch == '\n' && !prev_cr {
            out.push('\r');
        }
        out.push(ch);
        prev_cr = ch == '\r';
    }
    out
}

fn create_ui_font(dpi: u32, pt: i32, bold: bool) -> HFONT {
    let height = -((pt * dpi as i32) / 72);
    let weight = if bold { FW_BOLD.0 } else { FW_NORMAL.0 };
    // SAFETY: creates a Segoe UI font matching Windows DPI scaling.
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH.0 as u32,
            w!("Segoe UI"),
        )
    }
}

fn read_ctrl_text(parent: HWND, id: i32) -> String {
    // SAFETY: reads text from an owned child control into a UTF-16 buffer.
    unsafe {
        let Ok(child) = GetDlgItem(Some(parent), id) else {
            return String::new();
        };
        let len = GetWindowTextLengthW(child);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(child, &mut buf);
        let text = String::from_utf16_lossy(&buf[..copied.max(0) as usize]);
        buf.fill(0);
        text
    }
}

fn set_ctrl_text(parent: HWND, id: i32, text: &str) {
    let wide = windows::core::HSTRING::from(text);
    // SAFETY: sets text on an owned child control.
    unsafe {
        if let Ok(child) = GetDlgItem(Some(parent), id) {
            let _ = SetWindowTextW(child, &wide);
        }
    }
}

fn set_radio(parent: HWND, id: i32, checked: bool) {
    let val = if checked { BST_CHECKED_VAL } else { BST_UNCHECKED_VAL };
    // SAFETY: sends BM_SETCHECK to our own radio button control.
    unsafe {
        if let Ok(child) = GetDlgItem(Some(parent), id) {
            let _ = SendMessageW(child, BM_SETCHECK_MSG, Some(WPARAM(val)), Some(LPARAM(0)));
        }
    }
}

fn is_checked(parent: HWND, id: i32) -> bool {
    // SAFETY: sends BM_GETCHECK to our own radio button control.
    unsafe {
        GetDlgItem(Some(parent), id)
            .map(|c| SendMessageW(c, BM_GETCHECK_MSG, Some(WPARAM(0)), Some(LPARAM(0))).0 as usize == BST_CHECKED_VAL)
            .unwrap_or(false)
    }
}

fn add_combo_item(combo: HWND, label: &str) {
    let mut wide: Vec<u16> = label.encode_utf16().chain(Some(0)).collect();
    // SAFETY: sends CB_ADDSTRING to an owned ComboBox control with NUL-terminated UTF-16.
    unsafe {
        let _ = SendMessageW(
            combo,
            CB_ADDSTRING,
            Some(WPARAM(0)),
            Some(LPARAM(wide.as_mut_ptr() as isize)),
        );
    }
}

fn build_controls(hwnd: HWND, state: &WindowState) -> Result<(), String> {
    let dpi = state.dpi;
    let mut next_lbl = ID_LBL_STATIC_BASE;
    let mut label = |text: &str, x: i32, y: i32, w: i32, h: i32, font: HFONT| -> Result<HWND, String> {
        let id = next_lbl;
        next_lbl += 1;
        create_child(hwnd, dpi, w!("STATIC"), text, 0, id, [x, y, w, h], font)
    };

    label("Provider:", 16, 63, 75, 20, state.font_bold)?;
    create_child(
        hwnd,
        dpi,
        w!("COMBOBOX"),
        "",
        CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0 | WS_TABSTOP.0,
        ID_COMBO_PROVIDER,
        [95, 60, 145, 220],
        state.font_body,
    )?;
    label("Model:", 250, 63, 46, 20, state.font_bold)?;
    create_child(
        hwnd,
        dpi,
        w!("COMBOBOX"),
        "",
        CBS_DROPDOWN as u32 | CBS_AUTOHSCROLL as u32 | WS_VSCROLL.0 | WS_TABSTOP.0,
        ID_COMBO_MODEL,
        [300, 60, 142, 220],
        state.font_body,
    )?;
    create_child(
        hwnd,
        dpi,
        w!("BUTTON"),
        "Refresh",
        BS_PUSHBUTTON as u32 | WS_TABSTOP.0,
        ID_BTN_REFRESH_MODELS,
        [450, 59, 94, 26],
        state.font_body,
    )?;

    label("API key:", 16, 99, 75, 20, state.font_bold)?;
    create_child(
        hwnd,
        dpi,
        w!("EDIT"),
        "",
        ES_PASSWORD as u32 | ES_AUTOHSCROLL as u32 | WS_BORDER.0 | WS_TABSTOP.0,
        ID_EDIT_KEY,
        [95, 96, 255, 24],
        state.font_body,
    )?;
    create_child(
        hwnd,
        dpi,
        w!("STATIC"),
        "",
        0,
        ID_LBL_KEY_STATE,
        [358, 99, 186, 20],
        state.font_body,
    )?;

    create_child(
        hwnd,
        dpi,
        w!("BUTTON"),
        "Save key",
        BS_PUSHBUTTON as u32 | WS_TABSTOP.0,
        ID_BTN_SAVE_KEY,
        [95, 128, 80, 26],
        state.font_body,
    )?;
    create_child(
        hwnd,
        dpi,
        w!("BUTTON"),
        "Delete key",
        BS_PUSHBUTTON as u32 | WS_TABSTOP.0,
        ID_BTN_DELETE_KEY,
        [181, 128, 86, 26],
        state.font_body,
    )?;
    create_child(
        hwnd,
        dpi,
        w!("BUTTON"),
        "Test key",
        BS_PUSHBUTTON as u32 | WS_TABSTOP.0,
        ID_BTN_TEST_KEY,
        [273, 128, 80, 26],
        state.font_body,
    )?;
    create_child(
        hwnd,
        dpi,
        w!("BUTTON"),
        "Get a free Gemini key",
        BS_PUSHBUTTON as u32 | WS_TABSTOP.0,
        ID_BTN_GEMINI_HELP,
        [361, 128, 183, 26],
        state.font_body,
    )?;

    label("What leaves your computer:", 16, 166, 300, 18, state.font_bold)?;
    create_child(
        hwnd,
        dpi,
        w!("BUTTON"),
        "Accept",
        BS_PUSHBUTTON as u32 | WS_TABSTOP.0,
        ID_BTN_CONSENT_ACCEPT,
        [392, 161, 72, 24],
        state.font_body,
    )?;
    create_child(
        hwnd,
        dpi,
        w!("BUTTON"),
        "Revoke",
        BS_PUSHBUTTON as u32 | WS_TABSTOP.0,
        ID_BTN_CONSENT_REVOKE,
        [472, 161, 72, 24],
        state.font_body,
    )?;
    create_child(
        hwnd,
        dpi,
        w!("EDIT"),
        "",
        ES_MULTILINE as u32 | ES_READONLY as u32 | ES_AUTOVSCROLL as u32 | WS_BORDER.0 | WS_VSCROLL.0,
        ID_EDIT_DISCLOSURE,
        [16, 190, 528, 72],
        state.font_body,
    )?;

    label("How WindowsFall should act:", 16, 274, 300, 18, state.font_bold)?;
    create_child(
        hwnd,
        dpi,
        w!("BUTTON"),
        MODE_PRACTICE_LABEL,
        BS_AUTORADIOBUTTON as u32 | WS_GROUP.0 | WS_TABSTOP.0,
        ID_RADIO_PRACTICE,
        [16, 296, 528, 22],
        state.font_body,
    )?;
    create_child(
        hwnd,
        dpi,
        w!("BUTTON"),
        MODE_BACKGROUND_LABEL,
        BS_AUTORADIOBUTTON as u32 | WS_TABSTOP.0,
        ID_RADIO_BACKGROUND,
        [16, 320, 528, 22],
        state.font_body,
    )?;
    create_child(
        hwnd,
        dpi,
        w!("STATIC"),
        DRIVE_DISABLED_NOTE,
        0,
        ID_LBL_DRIVE,
        [34, 344, 510, 18],
        state.font_body,
    )?;

    label("Target app:", 16, 370, 75, 20, state.font_bold)?;
    create_child(
        hwnd,
        dpi,
        w!("COMBOBOX"),
        "",
        CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0 | WS_TABSTOP.0,
        ID_COMBO_TARGET,
        [95, 367, 365, 240],
        state.font_body,
    )?;
    create_child(
        hwnd,
        dpi,
        w!("BUTTON"),
        "Refresh",
        BS_PUSHBUTTON as u32 | WS_TABSTOP.0,
        ID_BTN_REFRESH_APPS,
        [468, 366, 76, 26],
        state.font_body,
    )?;

    label(
        "Hold Ctrl+Space and speak, or type a command + Enter:",
        16,
        406,
        490,
        18,
        state.font_bold,
    )?;
    let cmd_edit = create_child(
        hwnd,
        dpi,
        w!("EDIT"),
        "",
        ES_AUTOHSCROLL as u32 | WS_BORDER.0 | WS_TABSTOP.0,
        ID_EDIT_COMMAND,
        [16, 428, 442, 28],
        state.font_body,
    )?;
    subclass_command_edit(cmd_edit);

    create_child(
        hwnd,
        dpi,
        w!("BUTTON"),
        "Send",
        BS_PUSHBUTTON as u32 | WS_TABSTOP.0,
        ID_BTN_SEND,
        [466, 427, 78, 30],
        state.font_bold,
    )?;

    label("Status:", 16, 468, 200, 18, state.font_bold)?;
    create_child(
        hwnd,
        dpi,
        w!("EDIT"),
        "",
        ES_MULTILINE as u32 | ES_READONLY as u32 | ES_AUTOVSCROLL as u32 | WS_BORDER.0 | WS_VSCROLL.0,
        ID_EDIT_STATUS,
        [16, 490, 528, 134],
        state.font_body,
    )?;

    create_child(
        hwnd,
        dpi,
        w!("BUTTON"),
        "Stop",
        BS_PUSHBUTTON as u32 | WS_TABSTOP.0,
        ID_BTN_STOP,
        [16, 636, 90, 28],
        state.font_body,
    )?;
    create_child(
        hwnd,
        dpi,
        w!("BUTTON"),
        "Quit WindowsFall",
        BS_PUSHBUTTON as u32 | WS_TABSTOP.0,
        ID_BTN_QUIT,
        [116, 636, 134, 28],
        state.font_body,
    )?;
    create_child(
        hwnd,
        dpi,
        w!("STATIC"),
        CREDIT_FOOTER,
        0,
        ID_LBL_FOOTER,
        [16, 674, 528, 34],
        state.font_body,
    )?;

    set_radio(hwnd, ID_RADIO_PRACTICE, true);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn create_child(
    parent: HWND,
    dpi: u32,
    class: PCWSTR,
    text: &str,
    style: u32,
    id: i32,
    rect: [i32; 4],
    font: HFONT,
) -> Result<HWND, String> {
    let text_w = windows::core::HSTRING::from(text);
    // SAFETY: creates a child control inside our own window and assigns its font.
    unsafe {
        let instance = GetModuleHandleW(None).ok().map(|h| HINSTANCE(h.0));
        let child = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            &text_w,
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
            px(dpi, rect[0]),
            px(dpi, rect[1]),
            px(dpi, rect[2]),
            px(dpi, rect[3]),
            Some(parent),
            Some(HMENU(id as isize as *mut _)),
            instance,
            None,
        )
        .map_err(|e| format!("CreateWindowExW child {id}: {e}"))?;
        let _ = SendMessageW(child, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        Ok(child)
    }
}

extern "system" fn cmd_edit_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: GWLP_USERDATA on ID_EDIT_COMMAND stores its original Win32 WNDPROC.
    unsafe {
        if msg == WM_KEYDOWN && wparam.0 == VK_RETURN.0 as usize {
            if let Ok(parent) = GetParent(hwnd) {
                let cmd_param = (BN_CLICKED as usize) << 16 | (ID_BTN_SEND as usize);
                let _ = PostMessageW(Some(parent), WM_COMMAND, WPARAM(cmd_param), LPARAM(0));
            }
            return LRESULT(0);
        }
        if msg == WM_CHAR && wparam.0 == b'\r' as usize {
            return LRESULT(0);
        }
        let orig = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
        if orig != 0 {
            let proc: WNDPROC = std::mem::transmute(orig);
            CallWindowProcW(proc, hwnd, msg, wparam, lparam)
        } else {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

fn subclass_command_edit(cmd_edit: HWND) {
    // SAFETY: replaces WNDPROC on our own ID_EDIT_COMMAND control, saving old proc in GWLP_USERDATA.
    unsafe {
        let prev = SetWindowLongPtrW(cmd_edit, GWLP_WNDPROC, cmd_edit_proc as *const () as usize as isize);
        SetWindowLongPtrW(cmd_edit, GWLP_USERDATA, prev);
    }
}

fn apply_snapshot(hwnd: HWND, state: &mut WindowState, snap: UiSnapshot) {
    state.updating_controls = true;

    // Providers combo
    if let Ok(combo) = unsafe { GetDlgItem(Some(hwnd), ID_COMBO_PROVIDER) } {
        unsafe {
            let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        }
        let mut selected = 0usize;
        for (idx, p) in PROVIDERS.iter().enumerate() {
            add_combo_item(combo, p.name);
            if p.name.eq_ignore_ascii_case(&snap.provider) {
                selected = idx;
            }
        }
        unsafe {
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(selected)), Some(LPARAM(0)));
        }
    }

    // Models editable combo
    populate_models_combo(hwnd, &snap.models_list, &snap.model, &snap.provider);
    state.last_sent_model = snap.model.clone();

    // Key status & consent
    update_key_label(hwnd, &snap.provider, &snap.key_status);
    update_disclosure_box(hwnd, snap.disclosure_accepted, &snap.disclosure_summary);

    // Target apps combo
    populate_apps_combo(hwnd, &snap.apps, None);

    // Status card & header
    set_ctrl_text(hwnd, ID_EDIT_STATUS, &to_win32_lines(&snap.status.render()));
    state.snapshot = snap;
    state.updating_controls = false;
    // SAFETY: repaints header text with current tray_state / header_detail.
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
    }
}

fn populate_models_combo(hwnd: HWND, models: &[String], current_model: &str, provider: &str) {
    let Ok(combo) = (unsafe { GetDlgItem(Some(hwnd), ID_COMBO_MODEL) }) else {
        return;
    };
    unsafe {
        let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
    }
    let fallback = default_model_for_provider(provider);
    if !fallback.is_empty() && !models.iter().any(|m| m == fallback) {
        add_combo_item(combo, fallback);
    }
    for m in models.iter().take(120) {
        add_combo_item(combo, m);
    }
    let shown = if current_model.trim().is_empty() {
        fallback
    } else {
        current_model.trim()
    };
    set_ctrl_text(hwnd, ID_COMBO_MODEL, shown);
}

fn populate_apps_combo(hwnd: HWND, apps: &[SelectableApp], keep_binding: Option<TargetBinding>) {
    let Ok(combo) = (unsafe { GetDlgItem(Some(hwnd), ID_COMBO_TARGET) }) else {
        return;
    };
    unsafe {
        let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
    }
    add_combo_item(combo, "(Pick an open app...)");
    let mut selected = 0usize;
    for (idx, app) in apps.iter().enumerate() {
        add_combo_item(combo, &app.display_label());
        if keep_binding == Some(app.binding) {
            selected = idx + 1;
        }
    }
    unsafe {
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(selected)), Some(LPARAM(0)));
    }
}

fn selected_app(hwnd: HWND, state: &WindowState) -> (Option<TargetBinding>, Option<String>) {
    let Ok(combo) = (unsafe { GetDlgItem(Some(hwnd), ID_COMBO_TARGET) }) else {
        return (None, None);
    };
    let idx = unsafe { SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))) }.0;
    if idx <= 0 {
        return (None, None);
    }
    state
        .snapshot
        .apps
        .get((idx - 1) as usize)
        .map_or((None, None), |app| (Some(app.binding), Some(app.exe_name.clone())))
}

fn update_key_label(hwnd: HWND, provider: &str, key_status: &str) {
    let shown = if !provider_needs_key(provider) {
        "No API key needed".to_string()
    } else {
        key_status.to_string()
    };
    set_ctrl_text(hwnd, ID_LBL_KEY_STATE, &shown);
    let needs = provider_needs_key(provider);
    // SAFETY: enables/disables key controls according to whether provider needs a key.
    unsafe {
        for id in [ID_EDIT_KEY, ID_BTN_SAVE_KEY, ID_BTN_DELETE_KEY] {
            if let Ok(c) = GetDlgItem(Some(hwnd), id) {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(c, needs);
            }
        }
    }
}

fn update_disclosure_box(hwnd: HWND, accepted: bool, summary: &str) {
    let state_line = if accepted {
        "Consent status: Accepted (click Revoke any time to pause)"
    } else {
        "Consent status: Not accepted yet — click Accept below to enable running commands"
    };
    let text = format!("{summary}\n\n{state_line}");
    set_ctrl_text(hwnd, ID_EDIT_DISCLOSURE, &to_win32_lines(&text));
}

fn apply_update(hwnd: HWND, state: &mut WindowState, update: UiUpdate) {
    match update {
        UiUpdate::ShowWindow => {
            // SAFETY: shows and focuses the existing window.
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
                let _ = SetForegroundWindow(hwnd);
            }
        }
        UiUpdate::SetSnapshot(snap) => apply_snapshot(hwnd, state, snap),
        UiUpdate::SetStatus {
            status,
            tray_state,
            header_detail,
            running_task,
        } => {
            state.snapshot.status = status.clone();
            state.snapshot.tray_state = tray_state;
            state.snapshot.header_detail = header_detail;
            state.snapshot.running_task = running_task;
            set_ctrl_text(hwnd, ID_EDIT_STATUS, &to_win32_lines(&status.render()));
            // SAFETY: triggers repaint of the top Cobalt header bar only.
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
            }
        }
        UiUpdate::SetHeader {
            tray_state,
            header_detail,
        } => {
            state.snapshot.tray_state = tray_state;
            state.snapshot.header_detail = header_detail;
            // SAFETY: triggers repaint of the top Cobalt header bar only.
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
            }
        }
        UiUpdate::SetKeyStatus(status) => {
            state.snapshot.key_status = status.clone();
            update_key_label(hwnd, &state.snapshot.provider, &status);
        }
        UiUpdate::SetApps(apps) => {
            let keep = selected_app(hwnd, state).0;
            state.snapshot.apps = apps.clone();
            populate_apps_combo(hwnd, &apps, keep);
        }
        UiUpdate::SetModels { models, status_note } => {
            state.updating_controls = true;
            state.snapshot.models_list = models.clone();
            let current_model = read_ctrl_text(hwnd, ID_COMBO_MODEL);
            let chosen = if current_model.trim().is_empty() {
                models
                    .first()
                    .cloned()
                    .unwrap_or_else(|| default_model_for_provider(&state.snapshot.provider).to_string())
            } else {
                current_model
            };
            populate_models_combo(hwnd, &models, &chosen, &state.snapshot.provider);
            state.updating_controls = false;
            if let Some(note) = status_note {
                state.snapshot.status.result = note;
                set_ctrl_text(hwnd, ID_EDIT_STATUS, &to_win32_lines(&state.snapshot.status.render()));
            }
        }
        UiUpdate::SetConsent {
            accepted,
            summary,
            status_note,
        } => {
            state.snapshot.disclosure_accepted = accepted;
            state.snapshot.disclosure_summary = summary.clone();
            update_disclosure_box(hwnd, accepted, &summary);
            state.snapshot.status.result = status_note;
            set_ctrl_text(hwnd, ID_EDIT_STATUS, &to_win32_lines(&state.snapshot.status.render()));
        }
        UiUpdate::ShowInfoBox { title, body } => {
            let wtitle = windows::core::HSTRING::from(title);
            let wbody = windows::core::HSTRING::from(body);
            // SAFETY: modal informational popup parented cleanly to our UI window.
            unsafe {
                let _ = MessageBoxW(Some(hwnd), &wbody, &wtitle, MB_OK | MB_ICONINFORMATION);
            }
        }
        UiUpdate::ClearCommandBox => {
            set_ctrl_text(hwnd, ID_EDIT_COMMAND, "");
        }
    }
}

fn handle_command(hwnd: HWND, state: &mut WindowState, wparam: WPARAM) {
    if state.updating_controls {
        return;
    }
    let id = (wparam.0 & 0xFFFF) as i32;
    let notify = ((wparam.0 >> 16) & 0xFFFF) as u32;

    match id {
        ID_COMBO_PROVIDER if notify == CBN_SELCHANGE => {
            let provider = read_ctrl_text(hwnd, ID_COMBO_PROVIDER);
            let default_model = default_model_for_provider(&provider).to_string();
            state.updating_controls = true;
            state.snapshot.provider = provider.clone();
            state.snapshot.model = default_model.clone();
            state.last_sent_model = default_model.clone();
            set_ctrl_text(hwnd, ID_EDIT_KEY, "");
            populate_models_combo(hwnd, &[], &default_model, &provider);
            update_key_label(hwnd, &provider, "Checking...");
            state.updating_controls = false;
            state.emit(UiCommand::SelectProvider {
                provider,
                model: default_model,
            });
        }
        ID_COMBO_MODEL if notify == CBN_SELCHANGE || notify == CBN_KILLFOCUS => {
            let model = read_ctrl_text(hwnd, ID_COMBO_MODEL);
            let trimmed = model.trim().to_string();
            if !trimmed.is_empty() && trimmed != state.last_sent_model {
                state.last_sent_model = trimmed.clone();
                state.snapshot.model = trimmed.clone();
                state.emit(UiCommand::ApplyModel {
                    provider: state.snapshot.provider.clone(),
                    model: trimmed,
                });
            }
        }
        ID_BTN_REFRESH_MODELS if notify == BN_CLICKED => {
            let provider = read_ctrl_text(hwnd, ID_COMBO_PROVIDER);
            state.emit(UiCommand::RefreshModels { provider });
        }
        ID_BTN_SAVE_KEY if notify == BN_CLICKED => {
            let provider = read_ctrl_text(hwnd, ID_COMBO_PROVIDER);
            let mut key = read_ctrl_text(hwnd, ID_EDIT_KEY);
            if key.trim().is_empty() {
                state.snapshot.status.result = "Paste or type your API key first, then click Save key.".into();
                set_ctrl_text(hwnd, ID_EDIT_STATUS, &to_win32_lines(&state.snapshot.status.render()));
                return;
            }
            set_ctrl_text(hwnd, ID_EDIT_KEY, "");
            let cmd = UiCommand::SaveKey {
                provider,
                key: key.trim().to_string(),
            };
            zero_string(&mut key);
            state.emit(cmd);
        }
        ID_BTN_DELETE_KEY if notify == BN_CLICKED => {
            let provider = read_ctrl_text(hwnd, ID_COMBO_PROVIDER);
            set_ctrl_text(hwnd, ID_EDIT_KEY, "");
            state.emit(UiCommand::DeleteKey { provider });
        }
        ID_BTN_TEST_KEY if notify == BN_CLICKED => {
            let provider = read_ctrl_text(hwnd, ID_COMBO_PROVIDER);
            let model = read_ctrl_text(hwnd, ID_COMBO_MODEL);
            let mut unsaved_key = read_ctrl_text(hwnd, ID_EDIT_KEY);
            let trimmed_key = unsaved_key.trim().to_string();
            zero_string(&mut unsaved_key);
            state.emit(UiCommand::TestKey {
                provider,
                model,
                unsaved_key: trimmed_key,
            });
        }
        ID_BTN_GEMINI_HELP if notify == BN_CLICKED => {
            state.emit(UiCommand::ShowGeminiHelp);
        }
        ID_BTN_CONSENT_ACCEPT if notify == BN_CLICKED => {
            let provider = read_ctrl_text(hwnd, ID_COMBO_PROVIDER);
            let model = read_ctrl_text(hwnd, ID_COMBO_MODEL);
            state.emit(UiCommand::AcceptConsent { provider, model });
        }
        ID_BTN_CONSENT_REVOKE if notify == BN_CLICKED => {
            state.emit(UiCommand::RevokeConsent);
        }
        ID_BTN_REFRESH_APPS if notify == BN_CLICKED => {
            state.emit(UiCommand::RefreshApps);
        }
        ID_RADIO_PRACTICE | ID_RADIO_BACKGROUND if notify == BN_CLICKED => {
            let mode = if is_checked(hwnd, ID_RADIO_BACKGROUND) {
                Mode::Background
            } else {
                Mode::DryRun
            };
            let (target_binding, target_label) = if mode == Mode::Background {
                selected_app(hwnd, state)
            } else {
                (None, None)
            };
            state.emit(UiCommand::ModeChanged {
                mode,
                target_binding,
                target_label,
            });
        }
        ID_COMBO_TARGET if notify == CBN_SELCHANGE => {
            let mode = if is_checked(hwnd, ID_RADIO_BACKGROUND) {
                Mode::Background
            } else {
                Mode::DryRun
            };
            let (target_binding, target_label) = selected_app(hwnd, state);
            state.emit(UiCommand::ModeChanged {
                mode,
                target_binding,
                target_label,
            });
        }
        ID_BTN_SEND if notify == BN_CLICKED => {
            let provider = read_ctrl_text(hwnd, ID_COMBO_PROVIDER);
            let model = read_ctrl_text(hwnd, ID_COMBO_MODEL);
            let text = read_ctrl_text(hwnd, ID_EDIT_COMMAND);
            let mode = if is_checked(hwnd, ID_RADIO_BACKGROUND) {
                Mode::Background
            } else {
                Mode::DryRun
            };
            let (target_binding, target_label) = if mode == Mode::Background {
                selected_app(hwnd, state)
            } else {
                (None, None)
            };
            state.emit(UiCommand::RunText {
                provider,
                model,
                mode,
                target_binding,
                target_label,
                text,
            });
        }
        ID_BTN_STOP if notify == BN_CLICKED => {
            state.emit(UiCommand::Stop);
        }
        ID_BTN_QUIT if notify == BN_CLICKED => {
            state.emit(UiCommand::Quit);
        }
        _ => {}
    }
}

fn paint_header(hwnd: HWND, state: &WindowState) {
    let mut ps = PAINTSTRUCT::default();
    // SAFETY: standard BeginPaint/EndPaint inside WM_PAINT using WindowState brushes/fonts.
    unsafe {
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let hdr_h = px(state.dpi, HEADER_H);
        let hdr_rc = RECT {
            left: 0,
            top: 0,
            right: rc.right,
            bottom: hdr_h,
        };
        let _ = FillRect(hdc, &hdr_rc, state.brush_primary);
        let body_rc = RECT {
            left: 0,
            top: hdr_h,
            right: rc.right,
            bottom: rc.bottom,
        };
        let _ = FillRect(hdc, &body_rc, state.brush_surface);
        let sep_rc = RECT {
            left: 0,
            top: hdr_h,
            right: rc.right,
            bottom: hdr_h + 1,
        };
        let _ = FillRect(hdc, &sep_rc, state.brush_border);

        let (palette, _) = active_palette(ColorScheme::Light);
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, colorref(palette.on_primary));

        let old_font = SelectObject(hdc, HGDIOBJ(state.font_title.0));
        let mut title_rc = RECT {
            left: px(state.dpi, 16),
            top: px(state.dpi, 6),
            right: rc.right - px(state.dpi, 16),
            bottom: px(state.dpi, 28),
        };
        let mut title_w: Vec<u16> = "WindowsFall".encode_utf16().collect();
        let _ = DrawTextW(hdc, &mut title_w, &mut title_rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

        let _ = SelectObject(hdc, HGDIOBJ(state.font_body.0));
        let subtitle = if state.snapshot.header_detail.trim().is_empty() {
            state.snapshot.tray_state.label().to_string()
        } else {
            format!(
                "{} — {}",
                state.snapshot.tray_state.label(),
                state.snapshot.header_detail
            )
        };
        let mut sub_rc = RECT {
            left: px(state.dpi, 16),
            top: px(state.dpi, 27),
            right: rc.right - px(state.dpi, 16),
            bottom: px(state.dpi, 46),
        };
        let mut sub_w: Vec<u16> = subtitle.encode_utf16().collect();
        let _ = DrawTextW(hdc, &mut sub_w, &mut sub_rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
        let _ = SelectObject(hdc, old_font);

        let _ = EndPaint(hwnd, &ps);
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: GWLP_USERDATA stores the Box<WindowState> owned by this HWND until WM_DESTROY.
    unsafe {
        let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowState;
        if state_ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let state = &mut *state_ptr;
        match msg {
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                paint_header(hwnd, state);
                LRESULT(0)
            }
            WM_CTLCOLORDLG => LRESULT(state.brush_surface.0 as isize),
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
                let hdc = HDC(wparam.0 as *mut _);
                let ctrl = HWND(lparam.0 as *mut _);
                let id = GetDlgCtrlID(ctrl);
                let (palette, _) = active_palette(ColorScheme::Light);
                if id == ID_EDIT_DISCLOSURE || id == ID_EDIT_STATUS {
                    SetBkColor(hdc, colorref(palette.surface_raised));
                    SetTextColor(hdc, colorref(palette.text));
                    LRESULT(state.brush_raised.0 as isize)
                } else if id == ID_LBL_DRIVE || id == ID_LBL_FOOTER || id == ID_LBL_KEY_STATE {
                    SetBkColor(hdc, colorref(palette.surface));
                    SetTextColor(hdc, colorref(palette.text_muted));
                    LRESULT(state.brush_surface.0 as isize)
                } else {
                    SetBkColor(hdc, colorref(palette.surface));
                    SetTextColor(hdc, colorref(palette.text));
                    LRESULT(state.brush_surface.0 as isize)
                }
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                let hdc = HDC(wparam.0 as *mut _);
                let (palette, _) = active_palette(ColorScheme::Light);
                SetBkColor(hdc, colorref(palette.surface_raised));
                SetTextColor(hdc, colorref(palette.text));
                LRESULT(state.brush_raised.0 as isize)
            }
            WM_APP_SHOW => {
                let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
                let _ = SetForegroundWindow(hwnd);
                state.emit(UiCommand::RefreshApps);
                LRESULT(0)
            }
            WM_APP_UPDATE => {
                loop {
                    let next = state.updates.lock().ok().and_then(|mut q| q.pop_front());
                    let Some(up) = next else { break };
                    apply_update(hwnd, state, up);
                }
                LRESULT(0)
            }
            WM_APP_DESTROY => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_COMMAND => {
                handle_command(hwnd, state, wparam);
                LRESULT(0)
            }
            WM_CLOSE => {
                // Closing [X] minimizes/hides cleanly to the tray instead of quitting.
                let _ = ShowWindow(hwnd, SW_HIDE);
                LRESULT(0)
            }
            WM_DESTROY => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let mut boxed = Box::from_raw(state_ptr);
                boxed.free_gdi_objects();
                drop(boxed);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn run_ui_thread(
    initial: UiSnapshot,
    show_immediately: bool,
    updates: Arc<Mutex<VecDeque<UiUpdate>>>,
    on_cmd: Arc<dyn Fn(UiCommand) + Send + Sync>,
    wake_event: Option<Arc<StopEvent>>,
    ready_tx: std::sync::mpsc::Sender<Result<isize, String>>,
) {
    // SAFETY: owns window class, GDI brushes/fonts/icons, and message loop on this thread.
    unsafe {
        let instance = GetModuleHandleW(None).ok().map(|h| HINSTANCE(h.0));
        let class_name = windows::core::HSTRING::from(format!("WindowsFallMainWindow_{}", std::process::id()));
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            let _ = ready_tx.send(Err("RegisterClassW failed for WindowsFall window".into()));
            return;
        }
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            w!("WindowsFall"),
            style,
            80,
            60,
            CLIENT_W,
            CLIENT_H,
            None,
            None,
            instance,
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), instance);
                let _ = ready_tx.send(Err(format!("CreateWindowExW failed: {e}")));
                return;
            }
        };

        let dpi = GetDpiForWindow(hwnd).max(96);
        let mut adj = RECT {
            left: 0,
            top: 0,
            right: px(dpi, CLIENT_W),
            bottom: px(dpi, CLIENT_H),
        };
        let _ = AdjustWindowRectExForDpi(&mut adj, style, false, WINDOW_EX_STYLE(0), dpi);
        let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
            hwnd,
            None,
            0,
            0,
            adj.right - adj.left,
            adj.bottom - adj.top,
            windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
        );

        let (palette, _) = active_palette(ColorScheme::Light);
        let icon_sm = crate::win::tray::create_state_icon_sized(TrayState::Idle, 16).unwrap_or_default();
        let icon_lg = crate::win::tray::create_state_icon_sized(TrayState::Idle, 32).unwrap_or_default();
        if !icon_sm.0.is_null() {
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_SMALL as usize)),
                Some(LPARAM(icon_sm.0 as isize)),
            );
        }
        if !icon_lg.0.is_null() {
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(icon_lg.0 as isize)),
            );
        }

        let mut state = Box::new(WindowState {
            dpi,
            updates,
            on_cmd,
            wake_event,
            snapshot: initial.clone(),
            updating_controls: false,
            last_sent_model: initial.model.clone(),
            font_body: create_ui_font(dpi, 9, false),
            font_bold: create_ui_font(dpi, 9, true),
            font_title: create_ui_font(dpi, 13, true),
            brush_surface: CreateSolidBrush(colorref(palette.surface)),
            brush_raised: CreateSolidBrush(colorref(palette.surface_raised)),
            brush_primary: CreateSolidBrush(colorref(palette.primary)),
            brush_border: CreateSolidBrush(colorref(palette.border)),
            icon_sm,
            icon_lg,
        });

        if let Err(e) = build_controls(hwnd, &state) {
            state.free_gdi_objects();
            let _ = DestroyWindow(hwnd);
            let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), instance);
            let _ = ready_tx.send(Err(e));
            return;
        }
        apply_snapshot(hwnd, &mut state, initial);
        let state_raw = Box::into_raw(state);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_raw as isize);

        if show_immediately {
            let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(hwnd);
        } else {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        let _ = ready_tx.send(Ok(hwnd.0 as isize));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if !IsDialogMessageW(hwnd, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), instance);
    }
}

/// Informational popup text wrapper (callable from `UiCommand::ShowGeminiHelp`).
pub fn gemini_help_body() -> &'static str {
    GEMINI_KEY_HELP
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_win32_lines_normalizes_newlines() {
        assert_eq!(to_win32_lines("a\nb\r\nc"), "a\r\nb\r\nc");
    }

    #[test]
    fn hidden_window_starts_updates_and_shuts_down_cleanly() {
        let initial = UiSnapshot {
            provider: "Demo".into(),
            model: "demo".into(),
            disclosure_accepted: false,
            disclosure_summary: "Demo disclosure".into(),
            key_status: "No API key needed".into(),
            apps: Vec::new(),
            tray_state: TrayState::Idle,
            header_detail: "brain ready".into(),
            status: StatusCardState {
                heard: String::new(),
                doing: "Ready".into(),
                result: "Waiting".into(),
                warning: None,
            },
            models_list: vec!["demo".into()],
            running_task: false,
        };
        let mut win = MainWindow::start(initial, false, None, |_| {}).expect("window start");
        assert_ne!(win.raw_hwnd(), 0);
        win.post_update(UiUpdate::SetStatus {
            status: StatusCardState {
                heard: "test".into(),
                doing: "Done".into(),
                result: "OK".into(),
                warning: None,
            },
            tray_state: TrayState::Idle,
            header_detail: "ready".into(),
            running_task: false,
        });
        win.shutdown();
        assert_eq!(win.raw_hwnd(), 0);
    }
}
