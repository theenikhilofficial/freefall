//! Windows `open` backend: resolves targets strictly from trusted sources
//! (curated alias table, `HKCU`/`HKLM` `App Paths`, Start Menu `.lnk` files
//! verified via `IShellLinkW`, Store `AppsFolder` AUMIDs, and known folders),
//! launches via `ShellExecuteExW` (`SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI`,
//! never `cmd.exe`, never PowerShell, never `runas`), and confirms a new, newly
//! visible, or newly focused top-level window within 3 s.
//!
//! Focus note (Background mode): even with `SW_SHOWNOACTIVATE`, several Windows
//! apps (Win11 packaged Notepad, Calculator via `ApplicationFrameHost`, and File
//! Explorer) explicitly call `SetForegroundWindow` on startup, so
//! `focus_moved=Some(true)` means Windows or the launched app pulled focus away
//! from whatever you were typing. Edge, Chrome, and `https://` links stayed
//! `focus_moved=Some(false)` in testing on Win11.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use freefall_client_core::backend::{OpenOutcome, Opener};
use freefall_client_core::open::{
    AppPathEntry, KnownFolder, OPEN_POLL_INTERVAL, OpenSources, ResolvedTarget, ShortcutEntry, WindowSnapshot,
    execute_with, wait_for_window_change,
};
use freefall_client_core::protocol::Mode;
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, STGM,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::System::Threading::GetProcessId;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, IEnumShellItems, IShellItem, IShellLinkW,
    KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SHCreateItemFromParsingName, SHELLEXECUTEINFOW,
    SHGetKnownFolderPath, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, SLGP_RAWPATH, ShellExecuteExW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW, SW_SHOWNOACTIVATE, SW_SHOWNORMAL};
use windows::core::{HSTRING, Interface, PCWSTR, w};

use super::probe;

const MAX_SHORTCUT_DEPTH: usize = 4;
const MAX_ENUM_ITEMS: usize = 2_048;

/// Live Windows discovery implementation for [`OpenSources`].
pub struct WinOpenSources;

fn reg_read_sz(root: HKEY, subkey: &str, value_name: Option<&str>) -> Option<String> {
    let sk = HSTRING::from(subkey);
    let vn = value_name.map(HSTRING::from);
    let vn_ptr = vn.as_ref().map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr()));
    let mut buf = [0u16; 520];
    let mut bytes = (buf.len() * size_of::<u16>()) as u32;
    // SAFETY: reads a bounded REG_SZ value into a fixed stack buffer.
    let status = unsafe {
        RegGetValueW(
            root,
            &sk,
            vn_ptr,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if status.is_err() {
        return None;
    }
    let len = (bytes as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..len])
        .trim_end_matches('\0')
        .trim()
        .to_string();
    (!text.is_empty()).then_some(text)
}

/// Split an `App Paths` REG_SZ value into `(exe_path, trailing_args)`.
fn split_reg_command(raw: &str) -> (PathBuf, String) {
    let s = raw.trim();
    if let Some(rest) = s.strip_prefix('"')
        && let Some((path, args)) = rest.split_once('"')
    {
        return (PathBuf::from(path.trim()), args.trim().to_string());
    }
    let lower = s.to_ascii_lowercase();
    if let Some(pos) = lower.find(".exe ") {
        let (path, args) = s.split_at(pos + 4);
        return (PathBuf::from(path.trim()), args.trim().to_string());
    }
    (PathBuf::from(s), String::new())
}

fn read_app_path(root: HKEY, exe_name: &str) -> Option<AppPathEntry> {
    let subkey = format!("Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{exe_name}");
    let text = reg_read_sz(root, &subkey, None)?;
    let (path, args) = split_reg_command(&text);
    path.is_file().then_some(AppPathEntry { path, args })
}

/// Resolve a `.lnk` file's target path and argument string via `IShellLinkW`.
fn resolve_lnk(lnk_path: &Path) -> Option<(PathBuf, String)> {
    // SAFETY: ensures COM on this thread (tolerates RPC_E_CHANGED_MODE) and
    // reads the shortcut via ShellLink + IPersistFile without executing it.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let persist: IPersistFile = link.cast().ok()?;
        let wide = HSTRING::from(lnk_path.to_string_lossy().as_ref());
        persist.Load(&wide, STGM(0)).ok()?; // STGM_READ = 0
        let mut target_buf = [0u16; 520];
        link.GetPath(&mut target_buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
            .ok()?;
        let target_len = target_buf.iter().position(|&c| c == 0).unwrap_or(target_buf.len());
        let target = String::from_utf16_lossy(&target_buf[..target_len]).trim().to_string();
        if target.is_empty() {
            return None;
        }
        let mut args_buf = [0u16; 520];
        let args = if link.GetArguments(&mut args_buf).is_ok() {
            let args_len = args_buf.iter().position(|&c| c == 0).unwrap_or(args_buf.len());
            String::from_utf16_lossy(&args_buf[..args_len]).trim().to_string()
        } else {
            String::new()
        };
        Some((PathBuf::from(target), args))
    }
}

fn walk_shortcuts(dir: &Path, depth: usize, out: &mut Vec<ShortcutEntry>) {
    if depth > MAX_SHORTCUT_DEPTH || out.len() >= MAX_ENUM_ITEMS {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= MAX_ENUM_ITEMS {
            break;
        }
        let path = entry.path();
        if path.is_dir() {
            walk_shortcuts(&path, depth + 1, out);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
            && let Some((target_path, args)) = resolve_lnk(&path)
        {
            out.push(ShortcutEntry {
                display: stem.to_string(),
                lnk_path: path,
                target_path,
                args,
            });
        }
    }
}

fn enumerate_store_apps() -> Vec<(String, String)> {
    let mut out = Vec::new();
    // SAFETY: ensures COM is available on the calling thread; tolerates RPC_E_CHANGED_MODE.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let folder: Result<IShellItem, _> = SHCreateItemFromParsingName(w!("shell:AppsFolder"), None);
        let Ok(folder) = folder else {
            return out;
        };
        let Ok(enum_items): Result<IEnumShellItems, _> = folder.BindToHandler(None, &BHID_EnumItems) else {
            return out;
        };
        let mut batch = [None; 1];
        let mut fetched = 0u32;
        while out.len() < MAX_ENUM_ITEMS && enum_items.Next(&mut batch, Some(&mut fetched)).is_ok() && fetched > 0 {
            if let Some(item) = batch[0].take() {
                let name = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok().and_then(|p| {
                    let s = p.to_string().ok();
                    CoTaskMemFree(Some(p.0.cast()));
                    s
                });
                let aumid = item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok().and_then(|p| {
                    let s = p.to_string().ok();
                    CoTaskMemFree(Some(p.0.cast()));
                    s
                });
                if let (Some(n), Some(id)) = (name, aumid) {
                    out.push((n, id));
                }
            }
        }
    }
    out
}

/// Check whether a default `mailto:` handler is registered (UserChoice ProgId
/// or classic `HKCR\mailto\shell\open\command`). Returns friendly handler name
/// when available.
fn mailto_handler() -> Option<String> {
    if let Some(prog_id) = reg_read_sz(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\mailto\UserChoice",
        Some("ProgId"),
    ) {
        let friendly = reg_read_sz(HKEY_CLASSES_ROOT, &prog_id, None).unwrap_or(prog_id);
        return Some(friendly);
    }
    reg_read_sz(HKEY_CLASSES_ROOT, r"mailto\shell\open\command", None)
}

impl OpenSources for WinOpenSources {
    fn known_folder(&self, folder: KnownFolder) -> Option<PathBuf> {
        let id = match folder {
            KnownFolder::Downloads => &FOLDERID_Downloads,
            KnownFolder::Documents => &FOLDERID_Documents,
            KnownFolder::Desktop => &FOLDERID_Desktop,
        };
        // SAFETY: queries a Windows known folder GUID and frees the returned PWSTR.
        let pwstr = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?;
        // SAFETY: valid NUL-terminated UTF-16 string until CoTaskMemFree.
        let s = unsafe { pwstr.to_string() }.ok();
        // SAFETY: allocated by SHGetKnownFolderPath.
        unsafe { CoTaskMemFree(Some(pwstr.0.cast())) };
        let path = PathBuf::from(s?);
        path.is_dir().then_some(path)
    }

    fn allowed_roots(&self) -> Vec<PathBuf> {
        let mut roots = Vec::new();
        for key in ["ProgramFiles", "ProgramFiles(x86)", "SystemRoot"] {
            if let Some(v) = std::env::var_os(key) {
                let p = PathBuf::from(v);
                if key == "ProgramFiles" {
                    roots.push(p.join("WindowsApps"));
                }
                roots.push(p);
            }
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let p = PathBuf::from(local);
            roots.push(p.join("Programs"));
            roots.push(p.join("Microsoft").join("WindowsApps"));
        }
        roots
    }

    fn app_path(&self, exe_name: &str) -> Option<AppPathEntry> {
        read_app_path(HKEY_CURRENT_USER, exe_name).or_else(|| read_app_path(HKEY_LOCAL_MACHINE, exe_name))
    }

    fn system_exe(&self, exe_name: &str) -> Option<PathBuf> {
        let sys_root = std::env::var_os("SystemRoot")?;
        for sub in ["System32", ""] {
            let p = if sub.is_empty() {
                PathBuf::from(&sys_root).join(exe_name)
            } else {
                PathBuf::from(&sys_root).join(sub).join(exe_name)
            };
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }

    fn start_menu_shortcuts(&self) -> Vec<ShortcutEntry> {
        let mut out = Vec::new();
        for env_key in ["ProgramData", "APPDATA"] {
            if let Some(base) = std::env::var_os(env_key) {
                let p = PathBuf::from(base).join(r"Microsoft\Windows\Start Menu\Programs");
                walk_shortcuts(&p, 0, &mut out);
            }
        }
        out
    }

    fn store_apps(&self) -> Vec<(String, String)> {
        enumerate_store_apps()
    }
}

fn exe_stem_of_pid(pid: u32) -> Option<String> {
    let path = probe::image_path(pid)?;
    Path::new(&path)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
}

fn window_title(h: HWND) -> String {
    let mut buf = [0u16; 128];
    // SAFETY: reads window title into a stack buffer; stale handle returns 0.
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn visible_windows() -> Vec<WindowSnapshot> {
    probe::raw_windows()
        .into_iter()
        .filter(|w| w.visible && !w.iconic && !w.cloaked)
        .map(|w| {
            let h = probe::hwnd(w.hwnd);
            // Re-attribute Store app frames to the real app process, not ApplicationFrameHost.
            let (owner_pid, _) = probe::owner_of(h);
            WindowSnapshot {
                hwnd: w.hwnd,
                pid: if owner_pid != 0 { owner_pid } else { w.pid },
                title: window_title(h),
            }
        })
        .collect()
}

/// Launch a validated, trusted [`ResolvedTarget`] via `ShellExecuteExW` and
/// wait up to `timeout` for a new, newly visible, or newly focused window.
pub fn shell_open_target(target: &ResolvedTarget, mode: Mode, timeout: Duration) -> Result<OpenOutcome, String> {
    let mail_handler = if matches!(target, ResolvedTarget::Url { scheme, .. } if scheme == "mailto") {
        match mailto_handler() {
            Some(h) => Some(h.to_ascii_lowercase()),
            None => {
                return Err("no_mail_handler: set a default mail app in Settings > Apps > Default apps".into());
            }
        }
    } else {
        None
    };

    let file_str = match target {
        ResolvedTarget::Url { url, .. } => url.clone(),
        ResolvedTarget::Folder { path, .. } => path.to_string_lossy().into_owned(),
        ResolvedTarget::Executable { path, .. } => path.to_string_lossy().into_owned(),
        ResolvedTarget::Shortcut { path, .. } => path.to_string_lossy().into_owned(),
        ResolvedTarget::StoreApp { aumid, .. } => format!("shell:AppsFolder\\{aumid}"),
    };
    let before: HashSet<isize> = visible_windows().into_iter().map(|w| w.hwnd).collect();
    // SAFETY: pure foreground window handle query.
    let fg_before = unsafe { GetForegroundWindow().0 as isize };
    let started = Instant::now();

    let verb = w!("open"); // Never "runas" (no elevation).
    let file = HSTRING::from(file_str);
    let n_show = if mode == Mode::Background {
        SW_SHOWNOACTIVATE.0
    } else {
        SW_SHOWNORMAL.0
    };
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI,
        lpVerb: verb,
        lpFile: PCWSTR(file.as_ptr()),
        nShow: n_show,
        ..Default::default()
    };
    // SAFETY: `info` is sized, `verb` and `file` stay alive for the call, and
    // any returned `hProcess` is closed below.
    let res = unsafe { ShellExecuteExW(&mut info) };
    if let Err(e) = res {
        return Err(format!("open_failed: could not open '{}': {e}", target.describe()));
    }
    let launched_pid = if !info.hProcess.is_invalid() && !info.hProcess.0.is_null() {
        // SAFETY: valid process handle owned here; closed immediately after reading PID.
        let pid = unsafe { GetProcessId(info.hProcess) };
        // SAFETY: closes the process handle returned by ShellExecuteExW.
        unsafe {
            let _ = CloseHandle(info.hProcess);
        }
        pid
    } else {
        0
    };

    let expected_stem = target.expected_exe_stem();
    let is_settings = matches!(target, ResolvedTarget::Url { scheme, .. } if scheme == "ms-settings");
    let store_display = match target {
        ResolvedTarget::StoreApp { display, .. } => Some(display.to_ascii_lowercase()),
        _ => None,
    };
    let hit = wait_for_window_change(
        &before,
        fg_before,
        timeout,
        OPEN_POLL_INTERVAL,
        visible_windows,
        // SAFETY: pure foreground window handle query.
        || unsafe { GetForegroundWindow().0 as isize },
        |w| {
            if launched_pid != 0 && w.pid == launched_pid {
                return true;
            }
            if is_settings && w.title.to_ascii_lowercase().contains("settings") {
                return true;
            }
            if let Some(ref disp) = store_display
                && w.title.to_ascii_lowercase().contains(disp)
            {
                return true;
            }
            if let Some(ref handler) = mail_handler {
                if w.title.to_ascii_lowercase().contains(handler) {
                    return true;
                }
                if let Some(actual) = exe_stem_of_pid(w.pid)
                    && (handler.contains(&actual) || actual.contains("olk") || actual.contains("outlook"))
                {
                    return true;
                }
            }
            if let Some(ref stem) = expected_stem {
                if let Some(actual) = exe_stem_of_pid(w.pid) {
                    if actual == *stem {
                        return true;
                    }
                    if stem == "calc" && actual == "calculatorapp" {
                        return true;
                    }
                    return false;
                }
                return false;
            }
            true
        },
        || started.elapsed(),
        std::thread::sleep,
    );
    // SAFETY: pure foreground window handle query.
    let fg_after = unsafe { GetForegroundWindow().0 as isize };
    let focus_moved = fg_after != fg_before;

    match hit {
        Some(w) => Ok(OpenOutcome {
            via: "shellexec",
            target: target.describe(),
            hwnd: Some(w.hwnd),
            pid: Some(w.pid),
            focus_moved: Some(focus_moved),
        }),
        None => Err(format!(
            "open_timeout: no new or newly visible window appeared for '{}' within {} ms",
            target.describe(),
            timeout.as_millis()
        )),
    }
}

/// Real Windows [`Opener`] implementation.
#[derive(Default)]
pub struct WinOpener;

impl Opener for WinOpener {
    fn open(&mut self, name: &str, mode: Mode, timeout: Duration) -> Result<OpenOutcome, String> {
        execute_with(name, mode, timeout, &WinOpenSources, shell_open_target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::open::{OPEN_TIMEOUT, resolve_target};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

    fn close_hwnd(hwnd: isize) {
        // SAFETY: sends WM_CLOSE only to the newly opened window handle created by this test.
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    #[test]
    fn app_paths_finds_edge_or_chrome_when_installed() {
        let s = WinOpenSources;
        let edge = s.app_path("msedge.exe");
        let chrome = s.app_path("chrome.exe");
        eprintln!("App Paths: edge={edge:?} chrome={chrome:?}");
        assert!(edge.is_some() || chrome.is_some());
    }

    #[test]
    fn split_reg_command_handles_quotes_and_args() {
        let (p, a) = split_reg_command(r#""C:\Program Files\App\app.exe" --flag"#);
        assert_eq!(p, PathBuf::from(r"C:\Program Files\App\app.exe"));
        assert_eq!(a, "--flag");
        let (p2, a2) = split_reg_command(r"C:\Program Files\App\app.exe");
        assert_eq!(p2, PathBuf::from(r"C:\Program Files\App\app.exe"));
        assert!(a2.is_empty());
    }

    #[test]
    #[ignore = "opens real desktop windows; run explicitly with --ignored"]
    fn real_windows_open_matrix() {
        let s = WinOpenSources;
        for name in [
            "Notepad",
            "Calculator",
            "Paint",
            "Settings",
            "Microsoft Edge",
            "NoSuchAppXYZ123",
        ] {
            let t0 = Instant::now();
            let res = WinOpener.open(name, Mode::Background, OPEN_TIMEOUT);
            let ms = t0.elapsed().as_millis();
            match &res {
                Ok(out) => {
                    eprintln!("{name}: OK ({ms} ms) focus_moved={:?}", out.focus_moved);
                    if let Some(h) = out.hwnd {
                        close_hwnd(h);
                    }
                }
                Err(e) => eprintln!("{name}: ERR ({ms} ms) {e}"),
            }
        }
        assert!(resolve_target("mailto:qa-test@example.com?subject=Draft", &s).is_ok());
    }
}
