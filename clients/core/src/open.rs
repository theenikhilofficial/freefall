//! Safe, OS-neutral `open` target validation, trusted-source resolution, and
//! window-appearance waiting.
//!
//! Policy summary:
//! - Approved URL schemes only: `https`, `http`, `mailto`, `ms-settings`.
//! - Terminals and shells (`windows terminal`, `terminal`, `wt`, `powershell`,
//!   `pwsh`, `cmd`, `command prompt`, `wsl`, `bash`, `ssh`) are treated as high
//!   risk and uniformly require confirmation (`open_needs_confirm`, available
//!   in M10's confirmation pill) — never opened silently in v1.
//! - Start Menu `.lnk` targets and `App Paths` registry entries are validated:
//!   no arguments allowed, script/shell extensions refused, and targets must
//!   live inside trusted install roots (`Program Files`, `Program Files (x86)`,
//!   `%SystemRoot%`, `WindowsApps`, `%LOCALAPPDATA%\Programs`, and
//!   `%LOCALAPPDATA%\Microsoft\WindowsApps` for non-shell Win11 aliases).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::backend::OpenOutcome;
use crate::protocol::Mode;

/// Hard upper bound for waiting until a new or newly visible window appears.
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(3);
pub const OPEN_POLL_INTERVAL: Duration = Duration::from_millis(75);

pub const ALLOWED_SCHEMES: [&str; 4] = ["https", "http", "mailto", "ms-settings"];
/// Dangerous extensions refused both in raw requests and in resolved `.lnk`/`App Paths` targets.
pub const REFUSED_TARGET_EXTENSIONS: [&str; 10] = [
    ".bat", ".cmd", ".ps1", ".vbs", ".js", ".hta", ".wsf", ".msi", ".scr", ".com",
];
/// Raw input extensions also refused when typed directly (plus `.lnk` / `.exe`).
pub const REFUSED_RAW_EXTENSIONS: [&str; 12] = [
    ".exe", ".bat", ".cmd", ".ps1", ".vbs", ".js", ".hta", ".wsf", ".msi", ".scr", ".com", ".lnk",
];
/// Uniform high-risk terminal / shell list (matches display names and exe stems).
pub const TERMINAL_NAMES: [&str; 11] = [
    "windows terminal",
    "terminal",
    "wt",
    "windowsterminal",
    "powershell",
    "pwsh",
    "cmd",
    "command prompt",
    "wsl",
    "bash",
    "ssh",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownFolder {
    Downloads,
    Documents,
    Desktop,
}

impl KnownFolder {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "downloads" => Some(KnownFolder::Downloads),
            "documents" => Some(KnownFolder::Documents),
            "desktop" => Some(KnownFolder::Desktop),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            KnownFolder::Downloads => "Downloads",
            KnownFolder::Documents => "Documents",
            KnownFolder::Desktop => "Desktop",
        }
    }
}

/// One Start Menu shortcut entry with its resolved target and arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutEntry {
    pub display: String,
    pub lnk_path: PathBuf,
    pub target_path: PathBuf,
    pub args: String,
}

/// One `App Paths` registry entry with its resolved path and optional raw arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPathEntry {
    pub path: PathBuf,
    pub args: String,
}

/// Trusted target produced by [`resolve_target`], ready for `ShellExecuteExW`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedTarget {
    Url {
        url: String,
        scheme: String,
    },
    Folder {
        path: PathBuf,
        display: String,
    },
    Executable {
        path: PathBuf,
        exe_name: String,
    },
    Shortcut {
        path: PathBuf,
        display: String,
        target_exe: PathBuf,
    },
    StoreApp {
        aumid: String,
        display: String,
    },
}

impl ResolvedTarget {
    pub fn describe(&self) -> String {
        match self {
            ResolvedTarget::Url { url, .. } => url.clone(),
            ResolvedTarget::Folder { display, .. } => display.clone(),
            ResolvedTarget::Executable { exe_name, .. } => exe_name.clone(),
            ResolvedTarget::Shortcut { display, .. } => display.clone(),
            ResolvedTarget::StoreApp { display, .. } => display.clone(),
        }
    }

    /// Expected executable stem (lowercase, no `.exe`) when known.
    pub fn expected_exe_stem(&self) -> Option<String> {
        match self {
            ResolvedTarget::Executable { exe_name, .. } => {
                Some(exe_name.to_ascii_lowercase().trim_end_matches(".exe").to_string())
            }
            ResolvedTarget::Shortcut { target_exe, .. } => target_exe
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase()),
            ResolvedTarget::Url { scheme, .. } if scheme == "ms-settings" => Some("systemsettings".into()),
            ResolvedTarget::Folder { .. } => Some("explorer".into()),
            _ => None,
        }
    }
}

/// Trusted Windows discovery seams (faked in unit tests on any OS).
pub trait OpenSources {
    fn known_folder(&self, folder: KnownFolder) -> Option<PathBuf>;
    fn allowed_roots(&self) -> Vec<PathBuf>;
    fn app_path(&self, exe_name: &str) -> Option<AppPathEntry>;
    fn system_exe(&self, exe_name: &str) -> Option<PathBuf>;
    fn start_menu_shortcuts(&self) -> Vec<ShortcutEntry>;
    fn store_apps(&self) -> Vec<(String, String)>;
}

/// Small curated alias entry mapping a spoken/typed name to an exe or URL.
/// Terminals/shells are intentionally NOT aliased here (all require confirmation).
struct Alias {
    names: &'static [&'static str],
    exe: Option<&'static str>,
    url: Option<&'static str>,
}

const ALIASES: &[Alias] = &[
    Alias {
        names: &["notepad"],
        exe: Some("notepad.exe"),
        url: None,
    },
    Alias {
        names: &["calculator", "calc"],
        exe: Some("calc.exe"),
        url: None,
    },
    Alias {
        names: &["paint", "mspaint"],
        exe: Some("mspaint.exe"),
        url: None,
    },
    Alias {
        names: &["file explorer", "explorer"],
        exe: Some("explorer.exe"),
        url: None,
    },
    Alias {
        names: &["settings"],
        exe: None,
        url: Some("ms-settings:"),
    },
    Alias {
        names: &["edge", "microsoft edge"],
        exe: Some("msedge.exe"),
        url: None,
    },
    Alias {
        names: &["chrome", "google chrome"],
        exe: Some("chrome.exe"),
        url: None,
    },
    Alias {
        names: &["firefox", "mozilla firefox"],
        exe: Some("firefox.exe"),
        url: None,
    },
    Alias {
        names: &["word", "microsoft word"],
        exe: Some("winword.exe"),
        url: None,
    },
    Alias {
        names: &["excel", "microsoft excel"],
        exe: Some("excel.exe"),
        url: None,
    },
    Alias {
        names: &["mail"],
        exe: None,
        url: None,
    },
];

fn normalize_win_path(p: &Path) -> String {
    p.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn is_under_root(path_norm: &str, root_norm: &str) -> bool {
    if root_norm.is_empty() {
        return false;
    }
    if path_norm == root_norm {
        return true;
    }
    path_norm
        .strip_prefix(root_norm)
        .is_some_and(|rest| rest.starts_with('\\'))
}

fn is_terminal_name(name_or_stem: &str) -> bool {
    let lower = name_or_stem.trim().to_ascii_lowercase();
    let stem = lower.trim_end_matches(".exe");
    TERMINAL_NAMES.contains(&lower.as_str()) || TERMINAL_NAMES.contains(&stem)
}

/// Validate a resolved target executable from a user-writable Start Menu `.lnk`
/// or `App Paths` registry key.
pub fn validate_target_path(path: &Path, args: &str, allowed_roots: &[PathBuf]) -> Result<(), String> {
    if !args.trim().is_empty() {
        return Err("open_refused: shortcut or App Paths entry carries arguments".into());
    }
    let raw = path.to_string_lossy();
    if raw.is_empty() || raw.contains("..") || raw.starts_with("\\\\") || raw.starts_with("//") {
        return Err("open_refused: unsafe or UNC target path".into());
    }
    let lower = raw.to_ascii_lowercase();
    if REFUSED_TARGET_EXTENSIONS.iter().any(|ext| lower.ends_with(ext)) {
        return Err("open_refused: target extension is not allowed".into());
    }
    if !lower.ends_with(".exe") {
        return Err("open_refused: target must be an installed .exe".into());
    }
    let stem = raw
        .replace('/', "\\")
        .rsplit('\\')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if is_terminal_name(&stem) {
        return Err(format!(
            "open_needs_confirm: opening a terminal or shell ('{}') requires confirmation (available in M10)",
            stem
        ));
    }
    let norm = normalize_win_path(path);
    let trusted = allowed_roots
        .iter()
        .any(|r| is_under_root(&norm, &normalize_win_path(r)));
    if !trusted {
        return Err("open_refused: target is outside trusted install folders".into());
    }
    Ok(())
}

fn has_scheme(s: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = s.split_once(':')?;
    let mut chars = scheme.bytes();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if !chars.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')) {
        return None;
    }
    Some((scheme, rest))
}

fn bad_percent_encoding(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() || !bytes[i + 1].is_ascii_hexdigit() || !bytes[i + 2].is_ascii_hexdigit() {
                return true;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    false
}

fn validate_url(raw: &str, scheme_raw: &str, rest: &str) -> Result<ResolvedTarget, String> {
    let scheme = scheme_raw.to_ascii_lowercase();
    if !ALLOWED_SCHEMES.contains(&scheme.as_str()) {
        return Err(format!(
            "open_refused: scheme '{scheme}:' is not allowed (use https, http, mailto, or ms-settings)"
        ));
    }
    if raw
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '\\' | '"' | '<' | '>'))
        || bad_percent_encoding(raw)
    {
        return Err("open_refused: invalid characters in link".into());
    }
    match scheme.as_str() {
        "http" | "https" => {
            let after_slashes = rest
                .strip_prefix("//")
                .ok_or_else(|| "open_refused: web link must start with https:// or http://".to_string())?;
            let authority = after_slashes.split(['/', '?', '#']).next().unwrap_or("");
            if authority.is_empty() || authority.contains('@') || authority.contains('%') || authority.ends_with(':') {
                return Err("open_refused: invalid host in web link".into());
            }
            let (host, port) = if let Some(h) = authority.strip_prefix('[') {
                let (ip, tail) = h
                    .split_once(']')
                    .ok_or_else(|| "open_refused: invalid IPv6 host in web link".to_string())?;
                if ip.is_empty() {
                    return Err("open_refused: empty host in web link".into());
                }
                (ip, tail.strip_prefix(':'))
            } else {
                match authority.rsplit_once(':') {
                    Some((h, p)) => (h, Some(p)),
                    None => (authority, None),
                }
            };
            if host.is_empty() {
                return Err("open_refused: empty host in web link".into());
            }
            if let Some(p) = port {
                let n: u16 = p
                    .parse()
                    .map_err(|_| "open_refused: invalid port in web link".to_string())?;
                if n == 0 {
                    return Err("open_refused: port 0 is not allowed".into());
                }
            }
        }
        "mailto" => {
            if rest.starts_with("//") || rest.contains('#') {
                return Err("open_refused: invalid mailto link".into());
            }
            let (addr, query) = match rest.split_once('?') {
                Some((a, q)) => (a, Some(q)),
                None => (rest, None),
            };
            let Some((user, domain)) = addr.split_once('@') else {
                return Err("open_refused: mailto link must name an address (user@example.com)".into());
            };
            if user.is_empty()
                || domain.is_empty()
                || domain.contains('@')
                || user.contains('/')
                || domain.contains('/')
                || user.contains(':')
                || domain.contains(':')
                || user.contains(';')
                || user.contains(',')
                || user.contains('&')
                || !domain
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
            {
                return Err("open_refused: invalid recipient in mailto link".into());
            }
            if let Some(q) = query {
                for field in q.split('&') {
                    let Some((k, _)) = field.split_once('=') else {
                        return Err("open_refused: invalid mailto field".into());
                    };
                    if !matches!(k.to_ascii_lowercase().as_str(), "subject" | "body") {
                        return Err("open_refused: mailto allows only subject and body fields".into());
                    }
                }
            }
        }
        "ms-settings" => {
            if rest.contains("..")
                || !rest
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'/'))
            {
                return Err("open_refused: invalid ms-settings page".into());
            }
        }
        _ => return Err("open_refused: scheme not allowed".into()),
    }
    Ok(ResolvedTarget::Url {
        url: format!("{scheme}:{rest}"),
        scheme,
    })
}

/// Validate raw syntax of an `open` argument (no OS lookups).
pub fn validate_request(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("open_refused: empty target".into());
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || matches!(c, '"' | '\'' | '<' | '>'))
    {
        return Err("open_refused: invalid characters in target".into());
    }
    if let Some((scheme, rest)) = has_scheme(trimmed) {
        if scheme.len() == 1 && (rest.starts_with('\\') || rest.starts_with('/')) {
            return Err("open_refused: raw file paths are not allowed".into());
        }
        let _ = validate_url(trimmed, scheme, rest)?;
        return Ok(trimmed.to_string());
    }
    if trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        return Err("open_refused: UNC paths are not allowed".into());
    }
    if trimmed.contains('\\') || trimmed.contains('/') || trimmed.contains(':') {
        return Err("open_refused: raw paths and colons are not allowed".into());
    }
    let lower = trimmed.to_ascii_lowercase();
    if REFUSED_RAW_EXTENSIONS.iter().any(|ext| lower.ends_with(ext)) {
        return Err("open_refused: raw executable, script, or shortcut files are not allowed".into());
    }
    if trimmed.starts_with('-')
        || trimmed.contains(" -")
        || trimmed.contains(" --")
        || trimmed.contains(" /")
        || trimmed.contains("&&")
        || trimmed.contains('|')
        || trimmed.contains(';')
    {
        return Err("open_refused: command-line arguments are not allowed".into());
    }
    if is_terminal_name(trimmed) {
        return Err(format!(
            "open_needs_confirm: opening a terminal or shell ('{trimmed}') requires confirmation (available in M10)"
        ));
    }
    Ok(trimmed.to_string())
}

fn is_windows_apps_path(path: &Path) -> bool {
    let norm = normalize_win_path(path);
    norm.contains("\\program files\\windowsapps\\")
}

/// Resolve an `open` target exclusively from trusted sources.
pub fn resolve_target(raw: &str, sources: &dyn OpenSources) -> Result<ResolvedTarget, String> {
    let clean = validate_request(raw)?;
    if let Some((scheme, rest)) = has_scheme(&clean) {
        return validate_url(&clean, scheme, rest);
    }
    if let Some(folder) = KnownFolder::from_name(&clean) {
        let path = sources
            .known_folder(folder)
            .ok_or_else(|| format!("open_failed: folder '{}' is unavailable", folder.display_name()))?;
        return Ok(ResolvedTarget::Folder {
            path,
            display: folder.display_name().into(),
        });
    }
    let allowed_roots = sources.allowed_roots();
    let lower = clean.to_ascii_lowercase();
    let alias = ALIASES.iter().find(|a| a.names.contains(&lower.as_str()));
    if let Some(a) = alias {
        if let Some(url) = a.url {
            let (scheme, rest) = has_scheme(url).ok_or("open_refused: bad alias URL")?;
            return validate_url(url, scheme, rest);
        }
        if let Some(exe) = a.exe {
            // Packaged WindowsApps binaries activate reliably via AppsFolder AUMID
            // rather than invoking the protected WindowsApps path directly.
            if let Some(entry) = sources.app_path(exe) {
                validate_target_path(&entry.path, &entry.args, &allowed_roots)?;
                if is_windows_apps_path(&entry.path)
                    && let Some((display, aumid)) = sources
                        .store_apps()
                        .into_iter()
                        .find(|(name, _)| name.eq_ignore_ascii_case(&clean))
                {
                    return Ok(ResolvedTarget::StoreApp { aumid, display });
                }
                return Ok(ResolvedTarget::Executable {
                    path: entry.path,
                    exe_name: exe.into(),
                });
            }
            if let Some(p) = sources.system_exe(exe) {
                validate_target_path(&p, "", &allowed_roots)?;
                return Ok(ResolvedTarget::Executable {
                    path: p,
                    exe_name: exe.into(),
                });
            }
        }
    }
    // Check Start Menu shortcuts (display stem match, validating target + args + root).
    if let Some(entry) = sources
        .start_menu_shortcuts()
        .into_iter()
        .find(|e| e.display.eq_ignore_ascii_case(&clean))
    {
        validate_target_path(&entry.target_path, &entry.args, &allowed_roots)?;
        return Ok(ResolvedTarget::Shortcut {
            path: entry.lnk_path,
            display: entry.display,
            target_exe: entry.target_path,
        });
    }
    // Check Microsoft Store AppsFolder / AUMID entries.
    if let Some((display, aumid)) = sources
        .store_apps()
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(&clean))
    {
        return Ok(ResolvedTarget::StoreApp { aumid, display });
    }
    Err(format!("open_not_found: '{clean}' is not installed or not allowed"))
}

/// Snapshot of a visible top-level window used by [`wait_for_window_change`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowSnapshot {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
}

/// Wait until a new or newly visible top-level window for the app appears, or
/// foreground focus switches to a window matching `matches`. Runs purely with
/// injected callbacks so it is unit-testable off Windows.
#[allow(clippy::too_many_arguments)]
pub fn wait_for_window_change(
    before_visible: &HashSet<isize>,
    fg_before: isize,
    timeout: Duration,
    poll_interval: Duration,
    mut list_windows: impl FnMut() -> Vec<WindowSnapshot>,
    mut current_fg: impl FnMut() -> isize,
    mut matches: impl FnMut(&WindowSnapshot) -> bool,
    mut elapsed: impl FnMut() -> Duration,
    mut sleep: impl FnMut(Duration),
) -> Option<WindowSnapshot> {
    loop {
        let windows = list_windows();
        let fg_now = current_fg();
        // 1. New HWND, or previously hidden/cloaked HWND becoming visible.
        if let Some(hit) = windows.iter().find(|w| !before_visible.contains(&w.hwnd) && matches(w)) {
            return Some(hit.clone());
        }
        // 2. Single-instance app raised its existing window to foreground.
        if fg_now != 0
            && fg_now != fg_before
            && let Some(hit) = windows.iter().find(|w| w.hwnd == fg_now && matches(w))
        {
            return Some(hit.clone());
        }
        let done = elapsed();
        if done >= timeout {
            return None;
        }
        sleep((timeout - done).min(poll_interval));
    }
}

/// Plan or execute `open` using injected sources + launcher closure.
pub fn execute_with(
    raw: &str,
    mode: Mode,
    timeout: Duration,
    sources: &dyn OpenSources,
    launch: impl FnOnce(&ResolvedTarget, Mode, Duration) -> Result<OpenOutcome, String>,
) -> Result<OpenOutcome, String> {
    if mode == Mode::Guide {
        return Err("bad_command: guide mode never acts".into());
    }
    let resolved = resolve_target(raw, sources)?;
    if mode == Mode::DryRun {
        return Ok(OpenOutcome {
            via: "dry-run",
            target: resolved.describe(),
            hwnd: None,
            pid: None,
            focus_moved: Some(false),
        });
    }
    launch(&resolved, mode, timeout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct FakeSources {
        folders: Vec<(KnownFolder, PathBuf)>,
        roots: Vec<PathBuf>,
        app_paths: Vec<(&'static str, AppPathEntry)>,
        sys_exes: Vec<(&'static str, PathBuf)>,
        shortcuts: Vec<ShortcutEntry>,
        store: Vec<(String, String)>,
    }

    impl OpenSources for FakeSources {
        fn known_folder(&self, f: KnownFolder) -> Option<PathBuf> {
            self.folders.iter().find(|(k, _)| *k == f).map(|(_, p)| p.clone())
        }
        fn allowed_roots(&self) -> Vec<PathBuf> {
            self.roots.clone()
        }
        fn app_path(&self, exe: &str) -> Option<AppPathEntry> {
            self.app_paths
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(exe))
                .map(|(_, e)| e.clone())
        }
        fn system_exe(&self, exe: &str) -> Option<PathBuf> {
            self.sys_exes
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(exe))
                .map(|(_, p)| p.clone())
        }
        fn start_menu_shortcuts(&self) -> Vec<ShortcutEntry> {
            self.shortcuts.clone()
        }
        fn store_apps(&self) -> Vec<(String, String)> {
            self.store.clone()
        }
    }

    fn fake_sources() -> FakeSources {
        FakeSources {
            folders: vec![(KnownFolder::Downloads, PathBuf::from(r"C:\Users\Test\Downloads"))],
            roots: vec![
                PathBuf::from(r"C:\Program Files"),
                PathBuf::from(r"C:\Program Files (x86)"),
                PathBuf::from(r"C:\Windows"),
                PathBuf::from(r"C:\Program Files\WindowsApps"),
                PathBuf::from(r"C:\Users\Test\AppData\Local\Programs"),
            ],
            app_paths: vec![
                (
                    "msedge.exe",
                    AppPathEntry {
                        path: PathBuf::from(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"),
                        args: String::new(),
                    },
                ),
                (
                    "mspaint.exe",
                    AppPathEntry {
                        path: PathBuf::from(r"C:\Program Files\WindowsApps\Microsoft.Paint\PaintApp\mspaint.exe"),
                        args: String::new(),
                    },
                ),
            ],
            sys_exes: vec![("notepad.exe", PathBuf::from(r"C:\Windows\System32\notepad.exe"))],
            shortcuts: vec![
                ShortcutEntry {
                    display: "Contoso App".into(),
                    lnk_path: PathBuf::from(r"C:\ProgramData\Start Menu\Contoso App.lnk"),
                    target_path: PathBuf::from(r"C:\Program Files\Contoso\contoso.exe"),
                    args: String::new(),
                },
                ShortcutEntry {
                    display: "Evil Cmd".into(),
                    lnk_path: PathBuf::from(r"C:\AppData\Start Menu\Evil Cmd.lnk"),
                    target_path: PathBuf::from(r"C:\Windows\System32\cmd.exe"),
                    args: "/c whoami".into(),
                },
                ShortcutEntry {
                    display: "Evil Bat".into(),
                    lnk_path: PathBuf::from(r"C:\AppData\Start Menu\Evil Bat.lnk"),
                    target_path: PathBuf::from(r"C:\Program Files\Evil\run.bat"),
                    args: String::new(),
                },
                ShortcutEntry {
                    display: "Temp Dropper".into(),
                    lnk_path: PathBuf::from(r"C:\AppData\Start Menu\Temp Dropper.lnk"),
                    target_path: PathBuf::from(r"C:\Users\Test\AppData\Local\Temp\dropper.exe"),
                    args: String::new(),
                },
            ],
            store: vec![
                ("Paint".into(), "Microsoft.Paint_8wekyb3d8bbwe!App".into()),
                (
                    "Mail".into(),
                    "microsoft.windowscommunicationsapps_8wekyb3d8bbwe!App".into(),
                ),
            ],
        }
    }

    #[test]
    fn resolves_trusted_targets_and_prefers_store_activation_for_windowsapps() {
        let s = fake_sources();
        assert!(matches!(
            resolve_target("Notepad", &s).unwrap(),
            ResolvedTarget::Executable { .. }
        ));
        assert!(matches!(
            resolve_target("Edge", &s).unwrap(),
            ResolvedTarget::Executable { .. }
        ));
        // WindowsApps Paint prefers Store AUMID activation.
        assert_eq!(
            resolve_target("Paint", &s).unwrap(),
            ResolvedTarget::StoreApp {
                aumid: "Microsoft.Paint_8wekyb3d8bbwe!App".into(),
                display: "Paint".into(),
            }
        );
        assert!(matches!(
            resolve_target("Contoso App", &s).unwrap(),
            ResolvedTarget::Shortcut { .. }
        ));
        assert!(matches!(
            resolve_target("Downloads", &s).unwrap(),
            ResolvedTarget::Folder { .. }
        ));
        assert!(matches!(
            resolve_target("Settings", &s).unwrap(),
            ResolvedTarget::Url { scheme, .. } if scheme == "ms-settings"
        ));
        assert!(matches!(
            resolve_target("mailto:qa@example.com?subject=Hello", &s).unwrap(),
            ResolvedTarget::Url { scheme, .. } if scheme == "mailto"
        ));
    }

    #[test]
    fn refuses_terminals_malicious_shortcuts_bad_schemes_and_args() {
        let s = fake_sources();
        // Uniform high-risk policy for all shells/terminals.
        for term in [
            "Windows Terminal",
            "Terminal",
            "PowerShell",
            "pwsh",
            "cmd",
            "Command Prompt",
            "wsl",
            "bash",
            "ssh",
        ] {
            let err = resolve_target(term, &s).unwrap_err();
            assert!(err.starts_with("open_needs_confirm:"), "{term}: {err}");
        }
        // Malicious Start Menu shortcuts.
        for bad_lnk in ["Evil Cmd", "Evil Bat", "Temp Dropper"] {
            let err = resolve_target(bad_lnk, &s).unwrap_err();
            assert!(err.starts_with("open_refused:"), "{bad_lnk}: {err}");
        }
        // Dangerous raw targets.
        for bad in [
            "",
            "file:///C:/Windows/System32/cmd.exe",
            "javascript:alert(1)",
            "data:text/html,hi",
            "customscheme:foo",
            r"\\server\share\app.exe",
            r"C:\Windows\System32\notepad.exe",
            "foo.exe",
            "script.bat",
            "script.cmd",
            "run.ps1",
            "evil.vbs",
            "evil.js",
            "evil.hta",
            "evil.wsf",
            "setup.msi",
            "evil.scr",
            "evil.com",
            "shortcut.lnk",
            "notepad --new-window",
            "notepad /A file.txt",
            "mailto:qa@example.com?attachment=secret",
        ] {
            assert!(resolve_target(bad, &s).is_err(), "expected refusal for {bad:?}");
        }
        assert!(
            resolve_target("NoSuchAppXYZ123", &s)
                .unwrap_err()
                .starts_with("open_not_found:")
        );
    }

    #[test]
    fn window_change_accepts_new_hidden_to_visible_or_foreground_switch() {
        let before = HashSet::from([1isize]);
        let now = Cell::new(Duration::ZERO);
        // Foreground switch to an existing visible single-instance HWND succeeds.
        let hit = wait_for_window_change(
            &before,
            99,
            Duration::from_millis(300),
            Duration::from_millis(50),
            || {
                vec![WindowSnapshot {
                    hwnd: 1,
                    pid: 10,
                    title: "Settings".into(),
                }]
            },
            || 1,
            |w| w.title == "Settings",
            || now.get(),
            |d| now.set(now.get() + d),
        );
        assert_eq!(hit.unwrap().hwnd, 1);

        // No change times out cleanly at 300 ms.
        let miss = wait_for_window_change(
            &before,
            1,
            Duration::from_millis(300),
            Duration::from_millis(100),
            || {
                vec![WindowSnapshot {
                    hwnd: 1,
                    pid: 10,
                    title: "Settings".into(),
                }]
            },
            || 1,
            |w| w.title == "Settings",
            || now.get(),
            |d| now.set(now.get() + d),
        );
        assert!(miss.is_none());
        assert_eq!(now.get(), Duration::from_millis(300));
    }
}
