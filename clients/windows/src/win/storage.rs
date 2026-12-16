//! Per-user storage directory (`%LOCALAPPDATA%\WindowsFall`) hardened with
//! a protected NTFS DACL granting access only to the current user SID.

use std::fs;
use std::path::{Path, PathBuf};
use std::ptr;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT,
    SetNamedSecurityInfoW,
};
use windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{BOOL, PCWSTR, PWSTR};

/// Return `%LOCALAPPDATA%\WindowsFall`.
pub fn data_dir() -> Result<PathBuf, String> {
    let base = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?;
    if base.is_empty() {
        return Err("LOCALAPPDATA is empty".into());
    }
    Ok(PathBuf::from(base).join("WindowsFall"))
}

/// Return `%LOCALAPPDATA%\WindowsFall\settings.json`.
pub fn settings_path() -> Result<PathBuf, String> {
    Ok(data_dir()?.join("settings.json"))
}

fn current_user_sid_string() -> Result<String, String> {
    let mut token = HANDLE::default();
    // SAFETY: opens the current process token for query only; closed below.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
        .map_err(|e| format!("OpenProcessToken: {e}"))?;
    let res = (|| {
        let mut needed: u32 = 0;
        // SAFETY: size query with null buffer returns required length.
        let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
        if needed == 0 {
            return Err("GetTokenInformation returned size 0".into());
        }
        let mut buf = vec![0u8; needed as usize];
        // SAFETY: buf is sized to `needed` bytes and outlives the call.
        unsafe { GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr().cast()), needed, &mut needed) }
            .map_err(|e| format!("GetTokenInformation: {e}"))?;
        // SAFETY: TokenUser guarantees TOKEN_USER layout at start of buf.
        let user = unsafe { &*(buf.as_ptr().cast::<TOKEN_USER>()) };
        let mut sid_str = PWSTR::null();
        // SAFETY: user.User.Sid points into buf; sid_str freed via LocalFree below.
        unsafe { ConvertSidToStringSidW(user.User.Sid, &mut sid_str) }
            .map_err(|e| format!("ConvertSidToStringSidW: {e}"))?;
        // SAFETY: sid_str is a NUL-terminated UTF-16 string allocated by Windows.
        let s = unsafe { sid_str.to_string() }.map_err(|e| format!("SID UTF-16: {e}"));
        // SAFETY: sid_str was allocated by ConvertSidToStringSidW.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(sid_str.0.cast())));
        }
        s
    })();
    // SAFETY: valid token handle opened above.
    unsafe {
        let _ = CloseHandle(token);
    }
    res
}

/// Create `dir` (if missing) and apply a protected DACL granting Full Control
/// exclusively to the current user SID (`D:P(A;OICI;FA;;;<SID>)`).
pub fn ensure_private_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let sid = current_user_sid_string()?;
    let sddl: Vec<u16> = format!("D:P(A;OICI;FA;;;{sid})")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: sddl is NUL-terminated UTF-16; sd is freed via LocalFree below.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(sddl.as_ptr()), SDDL_REVISION_1, &mut sd, None)
    }
    .map_err(|e| format!("ConvertStringSecurityDescriptorToSecurityDescriptorW: {e}"))?;

    let apply = (|| {
        let mut present = BOOL(0);
        let mut dacl: *mut ACL = ptr::null_mut();
        let mut defaulted = BOOL(0);
        // SAFETY: sd is a valid self-relative security descriptor from the call above.
        unsafe { GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted) }
            .map_err(|e| format!("GetSecurityDescriptorDacl: {e}"))?;
        if !present.as_bool() || dacl.is_null() {
            return Err("generated security descriptor has no DACL".into());
        }
        let path_w: Vec<u16> = dir
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(Some(0))
            .collect();
        // SAFETY: path_w and sd/dacl remain alive throughout SetNamedSecurityInfoW.
        let status = unsafe {
            SetNamedSecurityInfoW(
                PCWSTR(path_w.as_ptr()),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(dacl.cast_const()),
                None,
            )
        };
        if status.is_err() {
            return Err(format!("SetNamedSecurityInfoW: {status:?}"));
        }
        Ok(())
    })();

    // SAFETY: sd was allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
    unsafe {
        let _ = LocalFree(Some(HLOCAL(sd.0)));
    }
    apply
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, GetNamedSecurityInfoW,
    };

    #[test]
    fn ensure_private_dir_sets_protected_current_user_only_dacl() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("windowsfall-dacl-test-{}-{nanos}", std::process::id()));
        let res = (|| -> Result<(), String> {
            ensure_private_dir(&dir)?;
            let sid = current_user_sid_string()?;
            let path_w: Vec<u16> = dir
                .as_os_str()
                .to_string_lossy()
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let mut sd = PSECURITY_DESCRIPTOR::default();
            // SAFETY: reads DACL only; sd freed with LocalFree below.
            let status = unsafe {
                GetNamedSecurityInfoW(
                    PCWSTR(path_w.as_ptr()),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION,
                    None,
                    None,
                    None,
                    None,
                    &mut sd,
                )
            };
            if status.is_err() {
                return Err(format!("GetNamedSecurityInfoW: {status:?}"));
            }
            let mut sddl_ptr = PWSTR::null();
            // SAFETY: `sd` was populated by `GetNamedSecurityInfoW` and freed below; `sddl_ptr` is OS-allocated.
            let conv = unsafe {
                ConvertSecurityDescriptorToStringSecurityDescriptorW(
                    sd,
                    SDDL_REVISION_1,
                    DACL_SECURITY_INFORMATION,
                    &mut sddl_ptr,
                    None,
                )
            };
            let sddl = match conv {
                Ok(()) => {
                    // SAFETY: `sddl_ptr` is a valid NUL-terminated UTF-16 string until `LocalFree`.
                    let s = unsafe { sddl_ptr.to_string() }.map_err(|e| e.to_string());
                    // SAFETY: `sddl_ptr` was allocated by `ConvertSecurityDescriptorToStringSecurityDescriptorW`.
                    unsafe {
                        let _ = LocalFree(Some(HLOCAL(sddl_ptr.0.cast())));
                    }
                    s
                }
                Err(e) => Err(format!("SDDL convert: {e}")),
            };
            // SAFETY: `sd` was allocated by `GetNamedSecurityInfoW`.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(sd.0)));
            }
            let sddl = sddl?;
            assert!(sddl.starts_with("D:P"), "expected protected DACL, got {sddl}");
            assert!(sddl.contains(&sid), "expected current user SID {sid} in {sddl}");
            assert!(!sddl.contains(";;;WD"), "must not allow Everyone: {sddl}");
            assert!(!sddl.contains(";;;BU"), "must not allow Users: {sddl}");
            Ok(())
        })();
        let _ = fs::remove_dir_all(&dir);
        res.unwrap();
    }
}
