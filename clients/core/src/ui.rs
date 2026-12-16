//! OS-neutral M9-mini UI state, labels, mode validation, key-test result
//! classification, model catalog parsers, and low-mic warning helpers.

use serde_json::Value;

use crate::brain::provider_by_name;
use crate::protocol::Mode;
use crate::secrets::redact;
use crate::settings::Settings;

/// Plain mode labels shown permanently on the main window.
pub const MODE_PRACTICE_LABEL: &str = "Practice mode: nothing is clicked, it only shows what it would do";
pub const MODE_BACKGROUND_LABEL: &str = "Do it, only inside the app I pick";
pub const DRIVE_DISABLED_NOTE: &str = "Drive mode stays off and refused in v0.1 until full consent is built.";
pub const LOW_MIC_THRESHOLD_DBFS: f32 = -55.0;
pub const LOW_MIC_WARNING: &str = "Your microphone is almost silent. Raise the input volume in Windows Sound settings.";
pub const CREDIT_FOOTER: &str = concat!(
    "WindowsFall v",
    env!("CARGO_PKG_VERSION"),
    " — Unofficial Windows edition of Freefall by walidboulanouar (MIT)"
);

pub const GEMINI_KEY_HELP: &str = "\
How to get a Gemini API key:\n\
1. Sign in to Google AI Studio: https://aistudio.google.com/apikey\n\
2. Click \"Create API key\" and copy it.\n\
3. Paste it into WindowsFall's hidden API key box and click \"Save key\".\n\
\n\
Note: Free-tier rate limits, regional rules, and available models change over time — \
check Google AI Studio's current terms. You can also use Demo (no key) or Ollama on this PC.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyTestOutcome {
    NotRequired(&'static str),
    Accepted(String),
    Rejected(String),
    NoFreeQuota(String),
    NetworkError(String),
}

impl KeyTestOutcome {
    pub fn display_text(&self) -> String {
        match self {
            KeyTestOutcome::NotRequired(msg) => (*msg).to_string(),
            KeyTestOutcome::Accepted(msg)
            | KeyTestOutcome::Rejected(msg)
            | KeyTestOutcome::NoFreeQuota(msg)
            | KeyTestOutcome::NetworkError(msg) => msg.clone(),
        }
    }
}

/// Live Status Card strings kept plain for non-technical users.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatusCardState {
    pub heard: String,
    pub doing: String,
    pub result: String,
    pub warning: Option<String>,
}

impl StatusCardState {
    pub fn render(&self) -> String {
        let mut lines = Vec::with_capacity(4);
        lines.push(format!(
            "Heard: {}",
            if self.heard.is_empty() { "—" } else { &self.heard }
        ));
        lines.push(format!(
            "Doing: {}",
            if self.doing.is_empty() { "Idle" } else { &self.doing }
        ));
        lines.push(format!(
            "Result: {}",
            if self.result.is_empty() { "Ready" } else { &self.result }
        ));
        if let Some(ref w) = self.warning
            && !w.is_empty()
        {
            lines.push(format!("Warning: {w}"));
        }
        lines.join("\r\n")
    }
}

/// Return a plain warning when captured audio stayed nearly silent (used in Item C).
pub fn low_mic_warning(max_dbfs: f32) -> Option<&'static str> {
    (max_dbfs < LOW_MIC_THRESHOLD_DBFS).then_some(LOW_MIC_WARNING)
}

/// Choose the speech-to-text spec the brain should run:
/// 1. explicit `configured_stt` if non-empty,
/// 2. `"whisper-local"` if `local_whisper` is toggled on,
/// 3. `"gemini:<model>"` when the user chose Gemini (reuses `GEMINI_API_KEY` cleanly),
/// 4. `"whisper:small"` if installed locally on disk, else `""`.
pub fn resolve_effective_stt(
    provider: &str,
    model: &str,
    configured_stt: &str,
    local_whisper: bool,
    has_local_whisper_small: bool,
) -> String {
    let explicit = configured_stt.trim();
    if !explicit.is_empty() {
        return explicit.to_string();
    }
    if local_whisper {
        return "whisper-local".to_string();
    }
    if provider_by_name(provider).vendor == "gemini" {
        let m = model.trim();
        let chosen = if m.is_empty() {
            default_model_for_provider("Gemini")
        } else {
            m
        };
        return format!("gemini:{chosen}");
    }
    if has_local_whisper_small {
        return "whisper:small".to_string();
    }
    String::new()
}

/// Default model name shown when a provider is selected (matches README + core).
pub fn default_model_for_provider(provider: &str) -> &'static str {
    provider_by_name(provider).default_model
}

/// True when the chosen provider requires an API key in Credential Manager.
pub fn provider_needs_key(provider: &str) -> bool {
    provider_by_name(provider).key_env.is_some()
}

/// Validate a UI command launch request before connecting to the brain.
pub fn validate_ui_run(
    settings: &Settings,
    mode: Mode,
    target_app: Option<&str>,
    text: &str,
) -> Result<(Mode, Option<String>, String), String> {
    if mode == Mode::Drive {
        return Err(DRIVE_DISABLED_NOTE.into());
    }
    if !settings.disclosure_accepted {
        return Err("Accept the privacy disclosure first so WindowsFall has permission to act.".into());
    }
    let clean_text = text.trim();
    if clean_text.is_empty() {
        return Err("Type a command first (for example: show me a dry run).".into());
    }
    let clean_target = target_app.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    if mode == Mode::Background && clean_target.is_none() {
        return Err("Pick an open app in the \"Target app\" list (or switch back to Practice mode).".into());
    }
    Ok((mode, clean_target, clean_text.to_string()))
}

/// Map `freefall doctor --ping --ping-spec <spec>` output into plain status text.
/// Never echoes any secret-shaped token.
pub fn classify_key_test_output(ok: bool, stdout: &str, stderr: &str) -> KeyTestOutcome {
    let raw = redact(&format!("{stdout}\n{stderr}"), &[]);
    let lower = raw.to_ascii_lowercase();
    if ok && lower.contains("ok  first token") {
        return KeyTestOutcome::Accepted("Key accepted (provider answered cleanly).".into());
    }
    if lower.contains("401")
        || lower.contains("403")
        || lower.contains("invalid api key")
        || lower.contains("api_key_invalid")
        || lower.contains("missing") && lower.contains("key")
        || lower.contains("authentication")
        || lower.contains("unauthorized")
    {
        return KeyTestOutcome::Rejected("Key rejected — check or re-save your API key.".into());
    }
    if lower.contains("429")
        || lower.contains("quota")
        || lower.contains("rate limit")
        || lower.contains("insufficient")
        || lower.contains("resource_exhausted")
    {
        return KeyTestOutcome::NoFreeQuota("No free quota (or rate limit hit) for this model right now.".into());
    }
    if lower.contains("connect")
        || lower.contains("timeout")
        || lower.contains("timed out")
        || lower.contains("dns")
        || lower.contains("ssl")
        || lower.contains("network")
        || lower.contains("refused")
    {
        return KeyTestOutcome::NetworkError("Network error — check internet connection and try again.".into());
    }
    if ok && lower.contains("ok ") {
        return KeyTestOutcome::Accepted("Key accepted.".into());
    }
    let summary = raw
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .map(str::trim)
        .unwrap_or("unknown error");
    KeyTestOutcome::Rejected(format!("Key check failed: {}", redact(summary, &[])))
}

/// Parse `GET http://127.0.0.1:11434/api/tags` JSON body into installed model names.
pub fn parse_ollama_tags_json(body: &str) -> Result<Vec<String>, String> {
    let v: Value = serde_json::from_str(body).map_err(|e| format!("invalid Ollama JSON: {e}"))?;
    let Some(arr) = v.get("models").and_then(|m| m.as_array()) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for item in arr {
        if let Some(name) = item.get("name").and_then(|n| n.as_str())
            && !name.trim().is_empty()
        {
            out.push(name.trim().to_string());
        }
    }
    Ok(out)
}

/// Parse `freefall models --json` stdout into sorted model ids (`id`).
pub fn parse_catalog_models_json(body: &str) -> Result<Vec<String>, String> {
    let v: Value = serde_json::from_str(body).map_err(|e| format!("invalid catalog JSON: {e}"))?;
    let Some(arr) = v.get("models").and_then(|m| m.as_array()) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for item in arr {
        if let Some(id) = item.get("id").and_then(|n| n.as_str())
            && !id.trim().is_empty()
        {
            out.push(id.trim().to_string());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_validation_refuses_drive_unconsented_and_empty_background_target() {
        let mut s = Settings::default();
        assert!(validate_ui_run(&s, Mode::Drive, None, "hi").is_err());
        assert!(validate_ui_run(&s, Mode::DryRun, None, "hi").is_err());

        s.disclosure_accepted = true;
        assert!(validate_ui_run(&s, Mode::Background, None, "hi").is_err());
        assert!(validate_ui_run(&s, Mode::Background, Some("  "), "hi").is_err());
        let ok = validate_ui_run(&s, Mode::Background, Some("Notepad"), "  hello ").unwrap();
        assert_eq!(ok, (Mode::Background, Some("Notepad".into()), "hello".into()));
        assert!(validate_ui_run(&s, Mode::DryRun, None, "").is_err());
        assert_eq!(default_model_for_provider("Gemini"), "gemini-3.1-flash-lite");
    }

    #[test]
    fn low_mic_warning_and_status_card_behave_cleanly() {
        assert!(low_mic_warning(-59.3).is_some());
        assert!(low_mic_warning(-55.0).is_none());
        assert!(low_mic_warning(-22.0).is_none());

        let card = StatusCardState {
            heard: "scroll down".into(),
            doing: MODE_PRACTICE_LABEL.into(),
            result: "done".into(),
            warning: low_mic_warning(-59.3).map(str::to_string),
        };
        let rendered = card.render();
        assert!(rendered.contains("Heard: scroll down"));
        assert!(
            rendered.contains("raise the input volume".to_ascii_lowercase().as_str())
                || rendered.contains("almost silent")
        );
        assert!(CREDIT_FOOTER.contains("walidboulanouar"));
    }

    #[test]
    fn key_test_classification_and_catalog_parsers_work_and_redact() {
        assert!(matches!(
            classify_key_test_output(true, "  gemini:gemini-3.1-flash-lite  ok  first token 120 ms", ""),
            KeyTestOutcome::Accepted(_)
        ));
        let rej = classify_key_test_output(
            true,
            "  openai:gpt-6-luna FAIL HTTPStatusError: 401 Unauthorized sk-secret-1234567890abcdef",
            "",
        );
        assert!(matches!(rej, KeyTestOutcome::Rejected(_)));
        assert!(!rej.display_text().contains("sk-secret-1234567890abcdef"));

        assert!(matches!(
            classify_key_test_output(
                true,
                "  gemini:gemini-3.1-flash-lite FAIL 429 RESOURCE_EXHAUSTED quota",
                ""
            ),
            KeyTestOutcome::NoFreeQuota(_)
        ));
        assert!(matches!(
            classify_key_test_output(true, "  openai:x FAIL ConnectError: timed out", ""),
            KeyTestOutcome::NetworkError(_)
        ));

        let ollama = parse_ollama_tags_json(r#"{"models":[{"name":"qwen2.5vl:7b"},{"name":"qwen3:4b"}]}"#).unwrap();
        assert_eq!(ollama, vec!["qwen2.5vl:7b", "qwen3:4b"]);
        let cat = parse_catalog_models_json(r#"{"models":[{"id":"google/gemini-3.1-flash-lite"}]}"#).unwrap();
        assert_eq!(cat, vec!["google/gemini-3.1-flash-lite"]);
    }

    #[test]
    fn resolve_effective_stt_uses_explicit_gemini_or_local_whisper() {
        assert_eq!(
            resolve_effective_stt("Gemini", "", "parakeet:v3", false, true),
            "parakeet:v3"
        );
        assert_eq!(resolve_effective_stt("Demo", "", "", true, false), "whisper-local");
        assert_eq!(
            resolve_effective_stt("Gemini", "", "", false, false),
            "gemini:gemini-3.1-flash-lite"
        );
        assert_eq!(resolve_effective_stt("Demo", "", "", false, true), "whisper:small");
        assert_eq!(resolve_effective_stt("Demo", "", "", false, false), "");
    }
}
