//! Secret storage contract, child-process environment wiring, and log
//! redaction. OS-neutral: Windows uses Credential Manager (`WindowsFall/<NAME>`)
//! while tests use [`FakeKeyStore`].
//!
//! API keys never go into settings files, logs, command-line arguments, or
//! `Debug` output. Every log line goes through [`redact`].

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Mutex;
use std::sync::atomic::{Ordering, compiler_fence};

/// Credential Manager target prefix for WindowsFall.
pub const KEY_PREFIX: &str = "WindowsFall/";

/// Environment variable names used by the Python brain (matches macOS
/// `BrainLaunch.swift`). Only saved keys for these names are passed to the
/// brain process WindowsFall starts.
pub const KNOWN_KEY_NAMES: &[&str] = &[
    "OPENROUTER_API_KEY",
    "OPENAI_API_KEY",
    "ANTHROPIC_API_KEY",
    "GEMINI_API_KEY",
    "DEEPSEEK_API_KEY",
];

const MAX_KEY_NAME_LEN: usize = 64;
const MIN_SECRET_REDACT_LEN: usize = 8;
const MAX_SECRET_VALUE_BYTES: usize = 4096;

/// Validate a credential name (env var style: ASCII `[A-Z][A-Z0-9_]{0,63}`).
/// Rejects separators, spaces, lowercase ambiguity, and control characters.
pub fn validate_key_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > MAX_KEY_NAME_LEN {
        return Err("key name must be 1..=64 ASCII characters".into());
    }
    let bytes = name.as_bytes();
    if !bytes[0].is_ascii_uppercase() {
        return Err("key name must start with an uppercase ASCII letter".into());
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'_')
    {
        return Err("key name may contain only A-Z, 0-9, and _".into());
    }
    Ok(())
}

/// Build the Credential Manager target name: `WindowsFall/<NAME>`.
pub fn credential_target(name: &str) -> Result<String, String> {
    validate_key_name(name)?;
    Ok(format!("{KEY_PREFIX}{name}"))
}

/// Zero a UTF-8 `String`'s buffer in place using volatile writes.
pub fn zero_string(s: &mut String) {
    // SAFETY: writing 0 bytes leaves valid UTF-8 (all NULs) before clearing.
    unsafe {
        let bytes = s.as_mut_vec();
        for b in bytes.iter_mut() {
            std::ptr::write_volatile(b, 0);
        }
        compiler_fence(Ordering::SeqCst);
        bytes.clear();
    }
}

/// An API key held briefly in memory. Never implements `Display`, `Serialize`,
/// or `Clone`; `Debug` prints only `[redacted]`; `Drop` wipes the buffer.
pub struct SecretValue(String);

impl SecretValue {
    pub fn new(value: impl Into<String>) -> Result<Self, String> {
        let v = value.into();
        Self::check(&v)?;
        Ok(SecretValue(v))
    }

    /// Trim surrounding whitespace/newlines (e.g. from stdin) and reject empty,
    /// oversized, or control-character-bearing values.
    pub fn trimmed(value: &str) -> Result<Self, String> {
        let t = value.trim();
        Self::check(t)?;
        Ok(SecretValue(t.to_string()))
    }

    fn check(v: &str) -> Result<(), String> {
        if v.is_empty() {
            return Err("secret value must not be empty".into());
        }
        if v.len() > MAX_SECRET_VALUE_BYTES {
            return Err(format!("secret value exceeds {MAX_SECRET_VALUE_BYTES} bytes"));
        }
        if v.bytes().any(|b| b < 0x20 || b == 0x7F) {
            return Err("secret value must not contain control characters".into());
        }
        Ok(())
    }

    /// Access the raw secret strictly to write it to the OS vault or pass it
    /// to the owned brain child process environment.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretValue([redacted])")
    }
}

impl Drop for SecretValue {
    fn drop(&mut self) {
        zero_string(&mut self.0);
    }
}

/// Backend contract for storing API keys outside config files.
pub trait KeyStore: Send + Sync {
    fn set(&self, name: &str, value: &SecretValue) -> Result<(), String>;
    fn get(&self, name: &str) -> Result<Option<SecretValue>, String>;
    fn has(&self, name: &str) -> Result<bool, String>;
    /// Returns `true` if a key existed and was deleted, `false` if absent.
    fn delete(&self, name: &str) -> Result<bool, String>;
    /// Lists stored key names only (never values).
    fn list(&self) -> Result<Vec<String>, String>;
}

/// In-memory key store for unit tests on any OS. Never prints values in `Debug`.
#[derive(Default)]
pub struct FakeKeyStore {
    entries: Mutex<BTreeMap<String, String>>,
}

impl FakeKeyStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl fmt::Debug for FakeKeyStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<String> = self
            .entries
            .lock()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        f.debug_struct("FakeKeyStore").field("keys", &names).finish()
    }
}

impl KeyStore for FakeKeyStore {
    fn set(&self, name: &str, value: &SecretValue) -> Result<(), String> {
        validate_key_name(name)?;
        let mut map = self.entries.lock().map_err(|_| "fake keystore poisoned")?;
        if let Some(mut old) = map.insert(name.to_string(), value.expose().to_string()) {
            zero_string(&mut old);
        }
        Ok(())
    }

    fn get(&self, name: &str) -> Result<Option<SecretValue>, String> {
        validate_key_name(name)?;
        let map = self.entries.lock().map_err(|_| "fake keystore poisoned")?;
        match map.get(name) {
            Some(v) => Ok(Some(SecretValue::new(v.clone())?)),
            None => Ok(None),
        }
    }

    fn has(&self, name: &str) -> Result<bool, String> {
        validate_key_name(name)?;
        let map = self.entries.lock().map_err(|_| "fake keystore poisoned")?;
        Ok(map.contains_key(name))
    }

    fn delete(&self, name: &str) -> Result<bool, String> {
        validate_key_name(name)?;
        let mut map = self.entries.lock().map_err(|_| "fake keystore poisoned")?;
        match map.remove(name) {
            Some(mut old) => {
                zero_string(&mut old);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    fn list(&self) -> Result<Vec<String>, String> {
        let map = self.entries.lock().map_err(|_| "fake keystore poisoned")?;
        Ok(map.keys().cloned().collect())
    }
}

impl Drop for FakeKeyStore {
    fn drop(&mut self) {
        if let Ok(mut map) = self.entries.lock() {
            for v in map.values_mut() {
                zero_string(v);
            }
        }
    }
}

/// Build the environment for the brain child process WindowsFall starts.
/// Matches macOS `BrainLaunch.childEnvironment`: keys go strictly into the
/// child env, `FREEFALL_APP_KEYS` lists sorted names only (never values), and
/// `FREEFALL_EXIT_WITH_APP=1` / `PYTHONUNBUFFERED=1` are set.
pub fn child_environment(base: &[(String, String)], keys: &[(String, SecretValue)]) -> Vec<(String, String)> {
    let mut env: BTreeMap<String, String> = base.iter().cloned().collect();
    let mut names: Vec<String> = Vec::new();
    for (k, v) in keys {
        if !v.expose().is_empty() && validate_key_name(k).is_ok() {
            env.insert(k.clone(), v.expose().to_string());
            if !names.contains(k) {
                names.push(k.clone());
            }
        }
    }
    names.sort();
    env.insert("FREEFALL_APP_KEYS".into(), names.join(","));
    env.insert("FREEFALL_EXIT_WITH_APP".into(), "1".into());
    env.insert("PYTHONUNBUFFERED".into(), "1".into());
    env.into_iter().collect()
}

/// Scrub explicit secrets (length >= 8) and common token/key shapes from text
/// before logging or showing errors in the UI. Zero regex dependencies.
pub fn redact(text: &str, secrets: &[&str]) -> String {
    let mut out = text.to_string();
    for s in secrets {
        if s.len() >= MIN_SECRET_REDACT_LEN {
            out = out.replace(s, "[redacted]");
        }
    }
    let out = redact_auth_headers(&out);
    let out = redact_prefixed_tokens(&out, "sk-", 8, is_token_char_dash);
    let out = redact_prefixed_tokens(&out, "AIza", 30, is_token_char_dash);
    redact_query_secrets(&out)
}

/// True when `text` contains a token/secret shape recognized by [`redact`].
pub fn looks_like_secret_value(text: &str) -> bool {
    redact(text, &[]) != text
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_token_char_dash(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn is_auth_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'+' | b'/' | b'=' | b'-')
}

fn eq_ignore_ascii(hay: &[u8], pos: usize, needle: &[u8]) -> bool {
    hay.get(pos..pos + needle.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(needle))
}

fn redact_auth_headers(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        let word_boundary = i == 0 || !is_word_byte(bytes[i - 1]);
        let scheme_len = if word_boundary && eq_ignore_ascii(bytes, i, b"Bearer") {
            Some(6)
        } else if word_boundary && eq_ignore_ascii(bytes, i, b"Basic") {
            Some(5)
        } else {
            None
        };
        if let Some(len) = scheme_len {
            let mut j = i + len;
            let ws_start = j;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            let tok_start = j;
            while j < bytes.len() && is_auth_token_char(bytes[j]) {
                j += 1;
            }
            if j > ws_start && j - tok_start >= 6 {
                out.push_str(&input[i..i + len]);
                out.push_str(" [redacted]");
                i = j;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_prefixed_tokens(input: &str, prefix: &str, min_tail: usize, pred: fn(u8) -> bool) -> String {
    let bytes = input.as_bytes();
    let pbytes = prefix.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        let word_boundary = i == 0 || !is_word_byte(bytes[i - 1]);
        if word_boundary && bytes.get(i..i + pbytes.len()) == Some(pbytes) {
            let mut j = i + pbytes.len();
            while j < bytes.len() && pred(bytes[j]) {
                j += 1;
            }
            if j - (i + pbytes.len()) >= min_tail {
                out.push_str("[redacted]");
                i = j;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_query_secrets(input: &str) -> String {
    const PARAMS: &[&[u8]] = &[b"key=", b"api_key=", b"api-key=", b"access_token=", b"token="];
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if matches!(bytes[i], b'?' | b'&')
            && let Some(param) = PARAMS.iter().find(|p| eq_ignore_ascii(bytes, i + 1, p))
        {
            let val_start = i + 1 + param.len();
            let mut j = val_start;
            while j < bytes.len() && !matches!(bytes[j], b'&' | b'"' | b'\'') && !bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j > val_start {
                out.push_str(&input[i..val_start]);
                out.push_str("[redacted]");
                i = j;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_key_names_and_builds_target() {
        assert_eq!(
            credential_target("OPENAI_API_KEY").unwrap(),
            "WindowsFall/OPENAI_API_KEY"
        );
        assert_eq!(credential_target("TEST_AB12_CD").unwrap(), "WindowsFall/TEST_AB12_CD");
        for bad in [
            "",
            "openai_api_key",
            "1_KEY",
            "WindowsFall/OPENAI_API_KEY",
            "../SECRET",
            "KEY WITH SPACE",
            "KEY\nINJECT",
            "A".repeat(65).as_str(),
        ] {
            assert!(validate_key_name(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn secret_value_debug_never_leaks_and_rejects_control_chars() {
        let s = SecretValue::trimmed("  sk-test-sample-1234567890\r\n").unwrap();
        assert_eq!(s.expose(), "sk-test-sample-1234567890");
        assert!(!format!("{s:?}").contains("sk-test-sample"));
        assert!(format!("{s:?}").contains("redacted"));
        assert!(SecretValue::trimmed("   \n").is_err());
        assert!(SecretValue::new("bad\0val").is_err());
        assert!(SecretValue::new("bad\nval").is_err());
        assert!(SecretValue::new("a".repeat(MAX_SECRET_VALUE_BYTES + 1)).is_err());
    }

    #[test]
    fn fake_keystore_round_trips_and_debug_hides_values() {
        let store = FakeKeyStore::new();
        let secret = "sk-fake-unit-test-9876543210";
        assert!(!store.has("OPENAI_API_KEY").unwrap());
        assert!(store.get("OPENAI_API_KEY").unwrap().is_none());
        store.set("OPENAI_API_KEY", &SecretValue::new(secret).unwrap()).unwrap();
        assert!(store.has("OPENAI_API_KEY").unwrap());
        assert_eq!(store.list().unwrap(), vec!["OPENAI_API_KEY"]);
        assert_eq!(store.get("OPENAI_API_KEY").unwrap().unwrap().expose(), secret);
        let dbg = format!("{store:?}");
        assert!(dbg.contains("OPENAI_API_KEY"));
        assert!(!dbg.contains(secret));
        assert!(store.delete("OPENAI_API_KEY").unwrap());
        assert!(!store.delete("OPENAI_API_KEY").unwrap());
        assert!(!store.has("OPENAI_API_KEY").unwrap());
    }

    #[test]
    fn child_env_sets_only_names_in_app_keys() {
        let base = vec![("PATH".into(), r"C:\Windows".into())];
        let keys = vec![
            (
                "OPENAI_API_KEY".into(),
                SecretValue::new("sk-openai-example-123456").unwrap(),
            ),
            (
                "ANTHROPIC_API_KEY".into(),
                SecretValue::new("sk-ant-example-654321").unwrap(),
            ),
        ];
        let env: BTreeMap<_, _> = child_environment(&base, &keys).into_iter().collect();
        assert_eq!(env["FREEFALL_APP_KEYS"], "ANTHROPIC_API_KEY,OPENAI_API_KEY");
        assert_eq!(env["FREEFALL_EXIT_WITH_APP"], "1");
        assert_eq!(env["PYTHONUNBUFFERED"], "1");
        assert_eq!(env["OPENAI_API_KEY"], "sk-openai-example-123456");
        assert!(!env["FREEFALL_APP_KEYS"].contains("sk-"));
    }

    #[test]
    fn redact_scrubs_explicit_secrets_and_token_shapes() {
        let raw = "auth Bearer abc123DEF456! token=mysecret99 sk-proj-1234567890abcd \
                   AIzaSyD1234567890123456789012345678901 custom=customSecretValue123 \
                   https://x.test?api_key=xyz123&ok=1";
        let scrubbed = redact(raw, &["customSecretValue123"]);
        for leaked in [
            "abc123DEF456",
            "sk-proj-1234567890abcd",
            "AIzaSyD1234567890123456789012345678901",
            "customSecretValue123",
            "xyz123",
        ] {
            assert!(!scrubbed.contains(leaked), "leaked {leaked} in {scrubbed}");
        }
        assert!(scrubbed.contains("Bearer [redacted]"));
        assert!(scrubbed.contains("?api_key=[redacted]&ok=1"));
        assert!(looks_like_secret_value("sk-1234567890"));
        assert!(!looks_like_secret_value("hello from windowsfall"));
        // UTF-8 safety around tokens.
        assert_eq!(redact("héllo sk-1234567890 🌍", &[]), "héllo [redacted] 🌍");
    }
}
