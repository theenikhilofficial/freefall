//! Versioned, key-free application settings (`settings.json`).
//!
//! Unknown non-secret fields are tolerated and preserved across round-trips
//! so downgrades or newer features do not wipe preferences. Any field whose
//! name or string value looks like an API key, token, secret, or password is
//! rejected on both load and save; keys belong exclusively in [`crate::secrets`].

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::audio::validate_stt_spec;
use crate::protocol::{DEFAULT_BRAIN_URL, Mode};
use crate::ptt::PttBinding;
use crate::safety::PointerTolerance;
use crate::secrets::{KNOWN_KEY_NAMES, looks_like_secret_value, redact};
use crate::transport::loopback_addr;

pub const SCHEMA_VERSION: u32 = 1;
const MAX_SETTINGS_BYTES: u64 = 1024 * 1024;
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

fn default_provider() -> String {
    "Demo".into()
}

fn default_brain_url() -> String {
    DEFAULT_BRAIN_URL.into()
}

fn default_ptt_shortcut() -> String {
    "Ctrl+Space".into()
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default = "default_provider")]
    pub provider: String,
    #[serde(default)]
    pub model: String,
    #[serde(default = "default_brain_url")]
    pub brain_url: String,
    #[serde(default)]
    pub mode: Mode,
    #[serde(default)]
    pub speak_replies: bool,
    #[serde(default)]
    pub local_whisper: bool,
    #[serde(default)]
    pub voice_language: String,
    #[serde(default)]
    pub audio_device: String,
    #[serde(default)]
    pub stt: String,
    #[serde(default = "default_ptt_shortcut")]
    pub ptt_shortcut: String,
    #[serde(default)]
    pub pointer_tolerance: PointerTolerance,
    #[serde(default)]
    pub disclosure_accepted: bool,
    #[serde(default)]
    pub disclosure_providers: Vec<String>,
    /// Preserves unknown fields from newer versions, after rejecting any
    /// key-like names or secret-shaped values during [`Self::validate`].
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            schema_version: SCHEMA_VERSION,
            provider: default_provider(),
            model: String::new(),
            brain_url: default_brain_url(),
            mode: Mode::DryRun,
            speak_replies: false,
            local_whisper: false,
            voice_language: String::new(),
            audio_device: String::new(),
            stt: String::new(),
            ptt_shortcut: default_ptt_shortcut(),
            pointer_tolerance: PointerTolerance::default(),
            disclosure_accepted: false,
            disclosure_providers: Vec::new(),
            extra: BTreeMap::new(),
        }
    }
}

/// Custom `Debug` redacts string fields and prints only the names (not values)
/// of unknown `extra` fields.
impl fmt::Debug for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let extra_keys: Vec<&str> = self.extra.keys().map(String::as_str).collect();
        f.debug_struct("Settings")
            .field("schema_version", &self.schema_version)
            .field("provider", &redact(&self.provider, &[]))
            .field("model", &redact(&self.model, &[]))
            .field("brain_url", &redact(&self.brain_url, &[]))
            .field("mode", &self.mode)
            .field("speak_replies", &self.speak_replies)
            .field("local_whisper", &self.local_whisper)
            .field("voice_language", &redact(&self.voice_language, &[]))
            .field("audio_device", &redact(&self.audio_device, &[]))
            .field("stt", &redact(&self.stt, &[]))
            .field("ptt_shortcut", &redact(&self.ptt_shortcut, &[]))
            .field("pointer_tolerance", &self.pointer_tolerance)
            .field("disclosure_accepted", &self.disclosure_accepted)
            .field("disclosure_providers", &self.disclosure_providers)
            .field("extra_keys", &extra_keys)
            .finish()
    }
}

impl Settings {
    /// Parse JSON text and reject unsupported versions or key-like fields.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let settings: Settings = serde_json::from_str(text)
            .map_err(|e| format!("invalid settings JSON: {}", redact(&e.to_string(), &[])))?;
        settings.validate()?;
        Ok(settings)
    }

    /// Validate and serialize to pretty JSON.
    pub fn to_json_pretty(&self) -> Result<String, String> {
        self.validate()?;
        serde_json::to_string_pretty(self).map_err(|e| format!("cannot serialize settings: {e}"))
    }

    /// Reject unsupported versions, non-loopback brain URLs, key-like field
    /// names, and secret-shaped string values. Error messages never include
    /// rejected values.
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(format!(
                "unsupported settings schema_version {} (expected {SCHEMA_VERSION})",
                self.schema_version
            ));
        }
        loopback_addr(&self.brain_url)?;
        for (field, val) in [
            ("provider", self.provider.as_str()),
            ("model", self.model.as_str()),
            ("brain_url", self.brain_url.as_str()),
            ("voice_language", self.voice_language.as_str()),
            ("audio_device", self.audio_device.as_str()),
            ("stt", self.stt.as_str()),
            ("ptt_shortcut", self.ptt_shortcut.as_str()),
        ] {
            if looks_like_secret_value(val) {
                return Err(format!("settings field '{field}' looks like a secret"));
            }
        }
        for item in &self.disclosure_providers {
            if looks_like_secret_value(item) {
                return Err("settings field 'disclosure_providers' looks like a secret".into());
            }
        }
        validate_stt_spec(&self.stt)?;
        validate_extra_map(&self.extra, "")?;
        PttBinding::parse(&self.ptt_shortcut)?;
        Ok(())
    }

    /// Load settings from disk; returns defaults when the file does not exist.
    pub fn load(path: &Path) -> Result<Self, String> {
        let meta = match fs::metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(format!("cannot stat settings: {e}")),
        };
        if meta.len() > MAX_SETTINGS_BYTES {
            return Err(format!("settings file exceeds {MAX_SETTINGS_BYTES} bytes"));
        }
        let text = fs::read_to_string(path).map_err(|e| format!("cannot read settings: {e}"))?;
        Self::from_json(&text)
    }

    /// Validate and atomically write `settings.json` (temp file + sync + replace).
    pub fn save_atomic(&self, path: &Path) -> Result<(), String> {
        let json = self.to_json_pretty()?;
        write_atomic(path, json.as_bytes())
    }
}

/// Write `bytes` to a unique sibling temp file, fsync it, and atomically
/// replace `path`. Cleans up the temp file on any failure.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| format!("cannot create settings directory: {e}"))?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("settings path must end in a file name")?;
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp: PathBuf = parent.join(format!(".{file_name}.{}.{seq}.tmp", std::process::id()));
    let result = (|| -> Result<(), String> {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| format!("cannot create temp settings file: {e}"))?;
        f.write_all(bytes)
            .map_err(|e| format!("cannot write temp settings file: {e}"))?;
        f.sync_all()
            .map_err(|e| format!("cannot sync temp settings file: {e}"))?;
        drop(f);
        fs::rename(&tmp, path).map_err(|e| format!("cannot replace settings file: {e}"))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// True if a JSON field name looks like it could hold an API key, token,
/// secret, or password, while permitting harmless names such as `hotkey`,
/// `keyboard_layout`, or `ptt_shortcut`.
pub fn looks_like_key_field(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    if KNOWN_KEY_NAMES.contains(&upper.as_str()) {
        return true;
    }
    let tokens = split_field_tokens(name);
    if tokens.is_empty() {
        return false;
    }
    const FORBIDDEN_ANY: &[&str] = &[
        "apikey",
        "secret",
        "password",
        "passwd",
        "pwd",
        "credential",
        "credentials",
        "bearer",
        "authorization",
    ];
    if tokens.iter().any(|t| FORBIDDEN_ANY.contains(&t.as_str())) {
        return true;
    }
    if tokens.len() == 1 && matches!(tokens[0].as_str(), "key" | "keys" | "token" | "tokens") {
        return true;
    }
    if tokens.iter().any(|t| matches!(t.as_str(), "token" | "tokens")) {
        return true;
    }
    const KEY_PREFIXES: &[&str] = &[
        "api",
        "access",
        "private",
        "auth",
        "master",
        "signing",
        "encryption",
        "openai",
        "anthropic",
        "gemini",
        "openrouter",
        "deepseek",
    ];
    for pair in tokens.windows(2) {
        if KEY_PREFIXES.contains(&pair[0].as_str()) && matches!(pair[1].as_str(), "key" | "keys") {
            return true;
        }
    }
    false
}

fn split_field_tokens(name: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut prev_lower_or_digit = false;
    for ch in name.chars() {
        if matches!(ch, '_' | '-' | '.' | ' ' | '/') {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            prev_lower_or_digit = false;
            continue;
        }
        if ch.is_ascii_uppercase() && prev_lower_or_digit && !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
        cur.push(ch.to_ascii_lowercase());
        prev_lower_or_digit = ch.is_ascii_lowercase() || ch.is_ascii_digit();
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn validate_extra_map(map: &BTreeMap<String, Value>, prefix: &str) -> Result<(), String> {
    for (k, v) in map {
        let path = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        if looks_like_key_field(k) {
            return Err(format!(
                "settings field '{path}' looks like a credential; store keys in Windows Credential Manager"
            ));
        }
        validate_extra_value(v, &path)?;
    }
    Ok(())
}

fn validate_extra_value(v: &Value, path: &str) -> Result<(), String> {
    match v {
        Value::String(s) if looks_like_secret_value(s) => Err(format!("settings field '{path}' looks like a secret")),
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                validate_extra_value(item, &format!("{path}[{i}]"))?;
            }
            Ok(())
        }
        Value::Object(obj) => {
            let map: BTreeMap<String, Value> = obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            validate_extra_map(&map, path)
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let id = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!("windowsfall-settings-test-{}-{id}", std::process::id()))
            .join(name)
    }

    #[test]
    fn defaults_are_safe_and_tolerate_unknown_fields() {
        let json = r#"{
            "schema_version": 1,
            "future_ui_flag": true,
            "hotkey": "Ctrl+Shift+Space",
            "keyboard_layout": "en-US"
        }"#;
        let s = Settings::from_json(json).unwrap();
        assert_eq!(s.schema_version, 1);
        assert_eq!(s.provider, "Demo");
        assert_eq!(s.mode, Mode::DryRun);
        assert!(!s.speak_replies);
        assert!(!s.disclosure_accepted);
        assert_eq!(s.extra.get("future_ui_flag"), Some(&Value::Bool(true)));
        let out = s.to_json_pretty().unwrap();
        let round = Settings::from_json(&out).unwrap();
        assert_eq!(round, s);
    }

    #[test]
    fn rejects_unsupported_schema_version_and_remote_url() {
        assert!(Settings::from_json(r#"{"schema_version": 99}"#).is_err());
        assert!(Settings::from_json(r#"{"schema_version": 0}"#).is_err());
        assert!(Settings::from_json(r#"{"brain_url": "ws://evil.example:8765/v1/session"}"#).is_err());
    }

    #[test]
    fn rejects_key_like_fields_and_secret_values_without_echoing_them() {
        let sample = "sk-leakcheck-1234567890abcdef";
        for bad in [
            format!(r#"{{"api_key": "{sample}"}}"#),
            format!(r#"{{"apiKey": "{sample}"}}"#),
            format!(r#"{{"OPENAI_API_KEY": "{sample}"}}"#),
            format!(r#"{{"nested": {{"authToken": "{sample}"}}}}"#),
            r#"{"my_password": "not-a-sk-value"}"#.to_string(),
            format!(r#"{{"notes": "{sample}"}}"#),
            format!(r#"{{"model": "{sample}"}}"#),
        ] {
            let err = Settings::from_json(&bad).unwrap_err();
            assert!(!err.contains(sample), "error leaked sample secret: {err}");
            assert!(!err.contains("not-a-sk-value"), "error leaked value: {err}");
        }
        assert!(looks_like_key_field("client_secret"));
        assert!(looks_like_key_field("openaiKey"));
        assert!(looks_like_key_field("key"));
        assert!(!looks_like_key_field("hotkey"));
        assert!(!looks_like_key_field("keyboard_layout"));
        assert!(!looks_like_key_field("ptt_shortcut"));
    }

    #[test]
    fn sample_secret_never_appears_in_debug_or_saved_file() {
        let sample = "sk-debugleak-9988776655443322";
        let mut s = Settings::default();
        s.extra.insert("note".into(), Value::String(sample.into()));
        let dbg = format!("{s:?}");
        assert!(dbg.contains("extra_keys"));
        assert!(!dbg.contains(sample), "Debug leaked sample secret: {dbg}");
        let path = temp_path("settings.json");
        assert!(s.save_atomic(&path).is_err());
        assert!(!path.exists(), "must never write a file containing a secret");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn atomic_write_creates_replaces_and_leaves_no_temp_file() {
        let path = temp_path("settings.json");
        let mut s = Settings {
            provider: "Local".into(),
            ..Default::default()
        };
        s.save_atomic(&path).unwrap();
        let first = fs::read_to_string(&path).unwrap();
        assert!(first.contains("\"Local\""));

        s.provider = "OpenAI".into();
        s.save_atomic(&path).unwrap();
        let loaded = Settings::load(&path).unwrap();
        assert_eq!(loaded.provider, "OpenAI");

        let leftovers: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(leftovers, vec!["settings.json"]);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
