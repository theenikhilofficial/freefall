//! Safe, OS-neutral `open` target validation, trusted-source resolution, and
//! window-appearance waiting.
//!
//! Only approved URL schemes (`https`, `http`, `mailto`, `ms-settings`),
//! known folders (`Downloads`, `Documents`, `Desktop`), and apps resolved from
//! trusted sources (alias table, `App Paths` registry, Start Menu `.lnk`
//! folders, and Store `AppsFolder` AUMIDs) are accepted. Raw paths, UNC paths,
//! script/executable extensions, custom schemes, and command-line arguments are
//! always refused before reaching the OS shell.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use crate::backend::OpenOutcome;
use crate::protocol::Mode;

/// Hard upper bound for waiting until a newly opened top-level window appears.
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(3);
pub const OPEN_POLL_INTERVAL: Duration = Duration::from_millis(75);

pub const ALLOWED_SCHEMES: [&str; 4] = ["https", "http", "mailto", "ms-settings"];
pub const REFUSED_EXTENSIONS: [&str; 8] = [".exe", ".bat", ".cmd", ".ps1", ".vbs", ".js", ".msi", ".lnk"];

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

/// Trusted target produced by [`resolve_target`], ready for `ShellExecuteExW`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedTarget {
    Url { url: String, scheme: String },
    Folder { path: PathBuf, display: String },
    Executable { path: PathBuf, exe_name: String },
    Shortcut { path: PathBuf, display: String },
    StoreApp { aumid: String, display: String },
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
            ResolvedTarget::Url { scheme, .. } if scheme == "ms-settings" => Some("systemsettings".into()),
            ResolvedTarget::Folder { .. } => Some("explorer".into()),
            _ => None,
        }
    }
}

/// Trusted Windows discovery seams (faked in unit tests on any OS).
pub trait OpenSources {
    fn known_folder(&self, folder: KnownFolder) -> Option<PathBuf>;
    fn app_path(&self, exe_name: &str) -> Option<PathBuf>;
    fn system_exe(&self, exe_name: &str) -> Option<PathBuf>;
    fn start_menu_shortcuts(&self) -> Vec<(String, PathBuf)>;
    fn store_apps(&self) -> Vec<(String, String)>;
}

/// Small curated alias entry mapping a spoken/typed name to an exe or URL.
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
        names: &["terminal", "windows terminal"],
        exe: Some("wt.exe"),
        url: None,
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
        url: None, // resolved via Start Menu / AppsFolder
    },
];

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

/// Validate raw syntax of an `open` argument (no OS lookups). Used both before
/// resolution and in dry-run mode so dangerous targets are refused consistently.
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
        // Drive letters like `C:\foo` match single-letter scheme syntax; reject explicitly.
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
    if REFUSED_EXTENSIONS.iter().any(|ext| lower.ends_with(ext)) {
        return Err("open_refused: raw executable, script, or shortcut files are not allowed".into());
    }
    // Reject obvious CLI switches/arguments while allowing spaces inside app names.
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
    Ok(trimmed.to_string())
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
    let lower = clean.to_ascii_lowercase();
    let alias = ALIASES.iter().find(|a| a.names.contains(&lower.as_str()));
    if let Some(a) = alias {
        if let Some(url) = a.url {
            let (scheme, rest) = has_scheme(url).ok_or("open_refused: bad alias URL")?;
            return validate_url(url, scheme, rest);
        }
        if let Some(exe) = a.exe {
            if let Some(p) = sources.app_path(exe) {
                return Ok(ResolvedTarget::Executable {
                    path: p,
                    exe_name: exe.into(),
                });
            }
            if let Some(p) = sources.system_exe(exe) {
                return Ok(ResolvedTarget::Executable {
                    path: p,
                    exe_name: exe.into(),
                });
            }
        }
    }
    // Check Start Menu shortcuts (display stem match, case-insensitive).
    if let Some((display, path)) = sources
        .start_menu_shortcuts()
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(&clean))
    {
        return Ok(ResolvedTarget::Shortcut { path, display });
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

/// Snapshot of a top-level window used by [`wait_for_new_window`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowSnapshot {
    pub hwnd: isize,
    pub pid: u32,
}

/// Wait until a new top-level window matching `matches` appears or `timeout`
/// elapses. Runs purely with injected time/sleep/window callbacks so it is
/// unit-testable off Windows.
pub fn wait_for_new_window(
    before: &HashSet<isize>,
    timeout: Duration,
    poll_interval: Duration,
    mut list_windows: impl FnMut() -> Vec<WindowSnapshot>,
    mut matches: impl FnMut(&WindowSnapshot) -> bool,
    mut elapsed: impl FnMut() -> Duration,
    mut sleep: impl FnMut(Duration),
) -> Option<WindowSnapshot> {
    loop {
        if let Some(hit) = list_windows()
            .into_iter()
            .find(|w| !before.contains(&w.hwnd) && matches(w))
        {
            return Some(hit);
        }
        let done = elapsed();
        if done >= timeout {
            return None;
        }
        sleep((timeout - done).min(poll_interval));
    }
}

/// Plan or execute `open` using an injected `OpenSources` + launcher closure
/// (used by unit tests and `WinOpener`).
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
        app_paths: Vec<(&'static str, PathBuf)>,
        sys_exes: Vec<(&'static str, PathBuf)>,
        shortcuts: Vec<(String, PathBuf)>,
        store: Vec<(String, String)>,
    }

    impl OpenSources for FakeSources {
        fn known_folder(&self, f: KnownFolder) -> Option<PathBuf> {
            self.folders.iter().find(|(k, _)| *k == f).map(|(_, p)| p.clone())
        }
        fn app_path(&self, exe: &str) -> Option<PathBuf> {
            self.app_paths
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(exe))
                .map(|(_, p)| p.clone())
        }
        fn system_exe(&self, exe: &str) -> Option<PathBuf> {
            self.sys_exes
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(exe))
                .map(|(_, p)| p.clone())
        }
        fn start_menu_shortcuts(&self) -> Vec<(String, PathBuf)> {
            self.shortcuts.clone()
        }
        fn store_apps(&self) -> Vec<(String, String)> {
            self.store.clone()
        }
    }

    fn fake_sources() -> FakeSources {
        FakeSources {
            folders: vec![(KnownFolder::Downloads, PathBuf::from(r"C:\Users\Test\Downloads"))],
            app_paths: vec![(
                "msedge.exe",
                PathBuf::from(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"),
            )],
            sys_exes: vec![("notepad.exe", PathBuf::from(r"C:\Windows\System32\notepad.exe"))],
            shortcuts: vec![(
                "Contoso App".into(),
                PathBuf::from(r"C:\ProgramData\...\Contoso App.lnk"),
            )],
            store: vec![(
                "Mail".into(),
                "microsoft.windowscommunicationsapps_8wekyb3d8bbwe!ppleae38af2e007f4358a809ac99a64a67c1".into(),
            )],
        }
    }

    #[test]
    fn resolves_alias_app_paths_shortcut_store_folder_and_allowed_urls() {
        let s = fake_sources();
        assert_eq!(
            resolve_target("Notepad", &s).unwrap(),
            ResolvedTarget::Executable {
                path: PathBuf::from(r"C:\Windows\System32\notepad.exe"),
                exe_name: "notepad.exe".into(),
            }
        );
        assert_eq!(
            resolve_target("Edge", &s).unwrap(),
            ResolvedTarget::Executable {
                path: PathBuf::from(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"),
                exe_name: "msedge.exe".into(),
            }
        );
        assert_eq!(
            resolve_target("Contoso App", &s).unwrap(),
            ResolvedTarget::Shortcut {
                path: PathBuf::from(r"C:\ProgramData\...\Contoso App.lnk"),
                display: "Contoso App".into(),
            }
        );
        assert!(matches!(
            resolve_target("Mail", &s).unwrap(),
            ResolvedTarget::StoreApp { .. }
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
            resolve_target("https://example.com/path?a=1", &s).unwrap(),
            ResolvedTarget::Url { scheme, .. } if scheme == "https"
        ));
        assert!(matches!(
            resolve_target("mailto:qa@example.com?subject=Hello", &s).unwrap(),
            ResolvedTarget::Url { scheme, .. } if scheme == "mailto"
        ));
    }

    #[test]
    fn refuses_dangerous_schemes_paths_extensions_and_args() {
        let s = fake_sources();
        for bad in [
            "",
            "file:///C:/Windows/System32/cmd.exe",
            "javascript:alert(1)",
            "data:text/html,hi",
            "customscheme:foo",
            "ms-msdt:/id PCWDiagnostic",
            r"\\server\share\app.exe",
            "//server/share",
            r"C:\Windows\System32\notepad.exe",
            "foo.exe",
            "script.bat",
            "script.cmd",
            "run.ps1",
            "evil.vbs",
            "evil.js",
            "setup.msi",
            "shortcut.lnk",
            "notepad --new-window",
            "notepad /A file.txt",
            "https://user@example.com/",
            "https://example.com:0/",
            "https://example.com/a b",
            "mailto:qa@example.com?attachment=secret",
            "mailto://qa@example.com",
            "ms-settings:../secret",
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
    fn guide_refuses_dry_run_never_launches_and_timeout_works() {
        let s = fake_sources();
        let called = Cell::new(false);
        assert!(
            execute_with("Notepad", Mode::Guide, OPEN_TIMEOUT, &s, |_, _, _| {
                called.set(true);
                panic!("guide must never launch");
            })
            .unwrap_err()
            .contains("guide mode never acts")
        );
        let dry = execute_with("Notepad", Mode::DryRun, OPEN_TIMEOUT, &s, |_, _, _| {
            called.set(true);
            panic!("dry-run must never launch");
        })
        .unwrap();
        assert_eq!(dry.via, "dry-run");
        assert!(!called.get());

        // Fake clock timeout test.
        let before = HashSet::from([1isize]);
        let now = Cell::new(Duration::ZERO);
        let miss = wait_for_new_window(
            &before,
            Duration::from_millis(300),
            Duration::from_millis(100),
            || vec![WindowSnapshot { hwnd: 1, pid: 10 }],
            |_| true,
            || now.get(),
            |d| now.set(now.get() + d),
        );
        assert!(miss.is_none());
        assert_eq!(now.get(), Duration::from_millis(300));

        // Fake clock hit test.
        let ticks = Cell::new(0u32);
        let hit = wait_for_new_window(
            &before,
            Duration::from_millis(300),
            Duration::from_millis(100),
            || {
                let n = ticks.get();
                ticks.set(n + 1);
                if n >= 2 {
                    vec![WindowSnapshot { hwnd: 2, pid: 20 }]
                } else {
                    vec![WindowSnapshot { hwnd: 1, pid: 10 }]
                }
            },
            |w| w.pid == 20,
            || Duration::from_millis(ticks.get() as u64 * 50),
            |_| {},
        );
        assert_eq!(hit, Some(WindowSnapshot { hwnd: 2, pid: 20 }));
    }
}
