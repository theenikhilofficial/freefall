//! Windows Credential Manager key store (`WindowsFall/<ENV_NAME>`) and
//! no-echo stdin reader for `windowsfall keys set`.

use std::io::{self, BufRead, Write};
use std::ptr;

use freefall_client_core::secrets::{KEY_PREFIX, KeyStore, SecretValue, credential_target, validate_key_name};
use windows::Win32::Foundation::{ERROR_NOT_FOUND, HANDLE};
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredEnumerateW, CredFree, CredReadW,
    CredWriteW,
};
use windows::Win32::System::Console::{
    CONSOLE_MODE, ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
};
use windows::core::{PCWSTR, PWSTR};

/// Windows Credential Manager limit for generic credential blobs.
const MAX_CRED_BLOB_BYTES: usize = 2560;

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Credential Manager store scoped to the `WindowsFall/` target prefix.
#[derive(Debug, Default)]
pub struct CredentialStore;

impl KeyStore for CredentialStore {
    fn set(&self, name: &str, value: &SecretValue) -> Result<(), String> {
        let target = to_wide(&credential_target(name)?);
        let user = to_wide(name);
        let mut blob = value.expose().as_bytes().to_vec();
        if blob.len() > MAX_CRED_BLOB_BYTES {
            wipe_bytes(&mut blob);
            return Err(format!(
                "credential exceeds Windows limit of {MAX_CRED_BLOB_BYTES} bytes"
            ));
        }
        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_ptr() as *mut u16),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            UserName: PWSTR(user.as_ptr() as *mut u16),
            ..Default::default()
        };
        // SAFETY: all pointers outlive the synchronous CredWriteW call.
        let res = unsafe { CredWriteW(&cred, 0) };
        wipe_bytes(&mut blob);
        res.map_err(|e| format!("CredWriteW failed: {e}"))
    }

    fn get(&self, name: &str) -> Result<Option<SecretValue>, String> {
        let target = to_wide(&credential_target(name)?);
        let mut ptr_cred: *mut CREDENTIALW = ptr::null_mut();
        // SAFETY: CredReadW allocates ptr_cred on success; freed with CredFree below.
        let res = unsafe { CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, Some(0), &mut ptr_cred) };
        match res {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(None),
            Err(e) => return Err(format!("CredReadW failed: {e}")),
        }
        let out = (|| {
            if ptr_cred.is_null() {
                return Ok(None);
            }
            // SAFETY: non-null pointer returned by CredReadW, valid until CredFree.
            let cred = unsafe { &*ptr_cred };
            let len = cred.CredentialBlobSize as usize;
            if len == 0 || cred.CredentialBlob.is_null() {
                return Ok(None);
            }
            // SAFETY: CredentialBlob has len bytes valid until CredFree.
            let slice = unsafe { std::slice::from_raw_parts(cred.CredentialBlob, len) };
            let copy = slice.to_vec();
            let text = match String::from_utf8(copy) {
                Ok(s) => s,
                Err(e) => {
                    let mut bytes = e.into_bytes();
                    wipe_bytes(&mut bytes);
                    return Err("stored credential is not valid UTF-8".into());
                }
            };
            let secret = SecretValue::new(text)?;
            Ok(Some(secret))
        })();
        // SAFETY: ptr_cred came from CredReadW.
        unsafe {
            CredFree(ptr_cred.cast());
        }
        out
    }

    fn has(&self, name: &str) -> Result<bool, String> {
        let target = to_wide(&credential_target(name)?);
        let mut ptr_cred: *mut CREDENTIALW = ptr::null_mut();
        // SAFETY: checks existence without converting or exposing the blob.
        let res = unsafe { CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, Some(0), &mut ptr_cred) };
        match res {
            Ok(()) => {
                // SAFETY: ptr_cred came from CredReadW.
                unsafe {
                    CredFree(ptr_cred.cast());
                }
                Ok(true)
            }
            Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(false),
            Err(e) => Err(format!("CredReadW failed: {e}")),
        }
    }

    fn delete(&self, name: &str) -> Result<bool, String> {
        let target = to_wide(&credential_target(name)?);
        // SAFETY: target is NUL-terminated UTF-16 valid for the call.
        match unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, Some(0)) } {
            Ok(()) => Ok(true),
            Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(false),
            Err(e) => Err(format!("CredDeleteW failed: {e}")),
        }
    }

    fn list(&self) -> Result<Vec<String>, String> {
        let filter = to_wide(&format!("{KEY_PREFIX}*"));
        let mut count: u32 = 0;
        let mut creds: *mut *mut CREDENTIALW = ptr::null_mut();
        // SAFETY: CredEnumerateW allocates creds array on success; freed with CredFree.
        let res = unsafe { CredEnumerateW(PCWSTR(filter.as_ptr()), None, &mut count, &mut creds) };
        match res {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(Vec::new()),
            Err(e) => return Err(format!("CredEnumerateW failed: {e}")),
        }
        let mut names = Vec::new();
        if !creds.is_null() {
            // SAFETY: creds points to count valid *mut CREDENTIALW entries until CredFree.
            let entries = unsafe { std::slice::from_raw_parts(creds, count as usize) };
            for &entry in entries {
                if entry.is_null() {
                    continue;
                }
                // SAFETY: valid CREDENTIALW owned by CredEnumerateW buffer.
                let target_ptr = unsafe { (*entry).TargetName };
                if target_ptr.is_null() {
                    continue;
                }
                // SAFETY: TargetName is NUL-terminated UTF-16.
                let target = unsafe { target_ptr.to_string() }.unwrap_or_default();
                if let Some(name) = target.strip_prefix(KEY_PREFIX)
                    && validate_key_name(name).is_ok()
                {
                    names.push(name.to_string());
                }
            }
            // SAFETY: creds came from CredEnumerateW.
            unsafe {
                CredFree(creds.cast());
            }
        }
        names.sort();
        Ok(names)
    }
}

fn wipe_bytes(bytes: &mut [u8]) {
    for b in bytes.iter_mut() {
        // SAFETY: writing zero to our own live mutable byte slice.
        unsafe {
            std::ptr::write_volatile(b, 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

struct EchoGuard {
    handle: HANDLE,
    saved: CONSOLE_MODE,
}

impl Drop for EchoGuard {
    fn drop(&mut self) {
        // SAFETY: restores the original console mode captured in read_secret_stdin.
        unsafe {
            let _ = SetConsoleMode(self.handle, self.saved);
        }
    }
}

/// Read one line from stdin. If stdin is an interactive console, temporarily
/// disable echo so the pasted key never appears on screen.
pub fn read_secret_stdin() -> Result<String, String> {
    let mut guard: Option<EchoGuard> = None;
    // SAFETY: queries stdin handle mode; fails harmlessly when stdin is piped.
    if let Ok(handle) = unsafe { GetStdHandle(STD_INPUT_HANDLE) } {
        let mut mode = CONSOLE_MODE(0);
        // SAFETY: `handle` came from `GetStdHandle(STD_INPUT_HANDLE)`; `mode` is initialized.
        if unsafe { GetConsoleMode(handle, &mut mode) }.is_ok() {
            let no_echo = CONSOLE_MODE(mode.0 & !ENABLE_ECHO_INPUT.0);
            // SAFETY: clears `ENABLE_ECHO_INPUT` on the verified console handle; `EchoGuard` restores `mode`.
            if unsafe { SetConsoleMode(handle, no_echo) }.is_ok() {
                guard = Some(EchoGuard { handle, saved: mode });
                let _ = io::stderr().write_all(b"Enter key (input hidden): ");
                let _ = io::stderr().flush();
            }
        }
    }
    let mut line = String::new();
    let res = io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| format!("stdin read failed: {e}"));
    let was_console = guard.is_some();
    drop(guard);
    if was_console {
        let _ = io::stderr().write_all(b"\n");
    }
    res?;
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn real_credential_manager_round_trips_throwaway_target_and_deletes_it() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let name = format!("TEST_{}_{}", std::process::id(), nanos % 1_000_000_000);
        let store = CredentialStore;
        let sample = "sk-windowsfall-credman-throwaway-test-0001";

        // Ensure clean slate even if a prior run aborted.
        let _ = store.delete(&name);

        let res = (|| -> Result<(), String> {
            assert!(!store.has(&name)?);
            assert!(store.get(&name)?.is_none());
            store.set(&name, &SecretValue::new(sample)?)?;
            assert!(store.has(&name)?);
            let names = store.list()?;
            assert!(names.contains(&name), "expected {name} in {names:?}");
            let got = store.get(&name)?.ok_or("missing stored credential")?;
            assert_eq!(got.expose(), sample);
            assert!(store.delete(&name)?);
            assert!(!store.has(&name)?);
            assert!(!store.delete(&name)?);
            Ok(())
        })();

        // Always clean up the throwaway credential.
        let _ = store.delete(&name);
        res.unwrap();
    }
}
