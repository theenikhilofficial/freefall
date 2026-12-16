//! Windows `open` backend: resolves targets strictly from trusted sources
//! (alias table, `HKCU`/`HKLM` `App Paths`, Start Menu `.lnk` folders, Store
//! `AppsFolder` AUMIDs, and known folders), launches via `ShellExecuteExW`
//! with `SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI` (never `cmd.exe`,
//! never PowerShell, never `runas`), and confirms a new top-level window
//! appears within the timeout (reusing `winlist` / `ApplicationFrameHost`
//! re-attribution).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use freefall_client_core::backend::{OpenOutcome, Opener};
use freefall_client_core::open::{
    KnownFolder, OPEN_POLL_INTERVAL, OpenSources, ResolvedTarget, WindowSnapshot, execute_with, wait_for_new_window,
};
use freefall_client_core::protocol::Mode;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::Threading::GetProcessId;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, IEnumShellItems, IShellItem,
    KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SHCreateItemFromParsingName, SHELLEXECUTEINFOW,
    SHGetKnownFolderPath, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SW_SHOWNOACTIVATE, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, w};

use super::probe;

const MAX_SHORTCUT_DEPTH: usize = 4;
const MAX_ENUM_ITEMS: usize = 2_048;

/// Live Windows discovery implementation for [`OpenSources`].
pub struct WinOpenSources;

fn read_app_path(root: HKEY, exe_name: &str) -> Option<PathBuf> {
    let subkey = HSTRING::from(format!(
        "Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{exe_name}"
    ));
    let mut buf = [0u16; 520];
    let mut bytes = (buf.len() * size_of::<u16>()) as u32;
    // SAFETY: reads a bounded REG_SZ default value from App Paths into a stack buffer.
    let status = unsafe {
        RegGetValueW(
            root,
            &subkey,
            PCWSTR::null(),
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
        .trim_matches('"')
        .to_string();
    if text.is_empty() {
        return None;
    }
    let p = PathBuf::from(text);
    p.is_file().then_some(p)
}

fn walk_shortcuts(dir: &Path, depth: usize, out: &mut Vec<(String, PathBuf)>) {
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
        {
            out.push((stem.to_string(), path));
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
    let _ = CLSCTX_INPROC_SERVER;
    out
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
        let s = unsafe { pwstr.to_string() }.ok();
        unsafe { CoTaskMemFree(Some(pwstr.0.cast())) };
        let path = PathBuf::from(s?);
        path.is_dir().then_some(path)
    }

    fn app_path(&self, exe_name: &str) -> Option<PathBuf> {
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

    fn start_menu_shortcuts(&self) -> Vec<(String, PathBuf)> {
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

fn visible_windows() -> Vec<WindowSnapshot> {
    probe::raw_windows()
        .into_iter()
        .filter(|w| w.visible && !w.iconic)
        .map(|w| {
            // Re-attribute Store app frames to the real app process, not ApplicationFrameHost.
            let (owner_pid, _) = probe::owner_of(probe::hwnd(w.hwnd));
            WindowSnapshot {
                hwnd: w.hwnd,
                pid: if owner_pid != 0 { owner_pid } else { w.pid },
            }
        })
        .collect()
}

/// Launch a validated, trusted [`ResolvedTarget`] via `ShellExecuteExW` and
/// wait up to `timeout` for a new top-level window to appear.
pub fn shell_open_target(target: &ResolvedTarget, mode: Mode, timeout: Duration) -> Result<OpenOutcome, String> {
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
    let hit = wait_for_new_window(
        &before,
        timeout,
        OPEN_POLL_INTERVAL,
        visible_windows,
        |w| {
            if launched_pid != 0 && w.pid == launched_pid {
                return true;
            }
            if let Some(ref stem) = expected_stem {
                if let Some(actual) = exe_stem_of_pid(w.pid) {
                    if actual == *stem {
                        return true;
                    }
                    // Calc on Win11 launches `CalculatorApp.exe` from `calc.exe`.
                    if stem == "calc" && actual == "calculatorapp" {
                        return true;
                    }
                    // Windows Terminal launches `WindowsTerminal.exe` from `wt.exe`.
                    if stem == "wt" && actual == "windowsterminal" {
                        return true;
                    }
                    // Paint on Win11 launches `mspaint.exe`.
                    return false;
                }
                return false;
            }
            // For shortcuts, Store apps, and http/https/mailto links, any newly
            // appeared visible top-level window confirms the launch.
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
            "open_timeout: no new window appeared for '{}' within {} ms",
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
    #[ignore = "opens real desktop windows; run explicitly with --ignored"]
    fn real_windows_open_matrix() {
        let s = WinOpenSources;
        let mut results = Vec::new();
        for name in ["Notepad", "Calculator", "Settings", "Microsoft Edge", "NoSuchAppXYZ123"] {
            let t0 = Instant::now();
            let res = WinOpener.open(name, Mode::Background, OPEN_TIMEOUT);
            let ms = t0.elapsed().as_millis();
            match &res {
                Ok(out) => {
                    results.push(format!("{name}: OK ({ms} ms) focus_moved={:?}", out.focus_moved));
                    if let Some(h) = out.hwnd {
                        close_hwnd(h);
                    }
                }
                Err(e) => results.push(format!("{name}: ERR ({ms} ms) {e}")),
            }
        }
        // Explorer on a throwaway folder.
        let tmp = std::env::temp_dir().join(format!("windowsfall-open-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let t0 = Instant::now();
        let exp = shell_open_target(
            &ResolvedTarget::Folder {
                path: tmp.clone(),
                display: "Throwaway".into(),
            },
            Mode::Background,
            OPEN_TIMEOUT,
        );
        let ms = t0.elapsed().as_millis();
        match exp {
            Ok(out) => {
                results.push(format!("Explorer(tmp): OK ({ms} ms) focus_moved={:?}", out.focus_moved));
                if let Some(h) = out.hwnd {
                    close_hwnd(h);
                }
            }
            Err(e) => results.push(format!("Explorer(tmp): ERR ({ms} ms) {e}")),
        }
        let _ = std::fs::remove_dir_all(&tmp);
        // Verify mailto resolves cleanly (do not send).
        assert!(resolve_target("mailto:qa-test@example.com?subject=Draft", &s).is_ok());
        for line in results {
            eprintln!("{line}");
        }
    }
}
