//! CLI subcommand: `windowsfall consent show|accept|revoke`.
//!
//! Stores `disclosure_accepted` and `disclosure_providers` in `settings.json`
//! (never any API keys or audio). Lets users accept or revoke audio/screen
//! sharing before the GUI onboarding window exists (M9).

use std::path::Path;

use freefall_client_core::audio::{consent_recipients, disclosure_summary};
use freefall_client_core::settings::Settings;

pub fn run(
    args: &[String],
    default_settings_path: &Path,
    out: &mut dyn FnMut(String),
    err: &mut dyn FnMut(String),
) -> i32 {
    let mut path = default_settings_path.to_path_buf();
    let mut cmd: Option<&str> = None;
    let mut provider_override: Option<String> = None;
    let mut stt_override: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--settings" => {
                let Some(v) = args.get(i + 1) else {
                    err("missing value for --settings".into());
                    return 2;
                };
                path = Path::new(v).to_path_buf();
                i += 2;
            }
            "--provider" => {
                let Some(v) = args.get(i + 1) else {
                    err("missing value for --provider".into());
                    return 2;
                };
                provider_override = Some(v.clone());
                i += 2;
            }
            "--stt" => {
                let Some(v) = args.get(i + 1) else {
                    err("missing value for --stt".into());
                    return 2;
                };
                stt_override = Some(v.clone());
                i += 2;
            }
            other if cmd.is_none() => {
                cmd = Some(other);
                i += 1;
            }
            other => {
                err(format!("unexpected consent argument: {other}"));
                return 2;
            }
        }
    }

    let mut settings = match Settings::load(&path) {
        Ok(s) => s,
        Err(e) => {
            err(e);
            return 1;
        }
    };
    if let Some(p) = provider_override {
        settings.provider = p;
    }
    if let Some(s) = stt_override {
        settings.stt = s;
    }
    if let Err(e) = settings.validate() {
        err(e);
        return 2;
    }

    match cmd {
        Some("show") | None => {
            out(format!(
                "consent: {}",
                if settings.disclosure_accepted {
                    "accepted"
                } else {
                    "not accepted"
                }
            ));
            out(disclosure_summary(&settings.provider, &settings.stt));
            0
        }
        Some("accept") => {
            settings.disclosure_accepted = true;
            settings.disclosure_providers = consent_recipients(&settings.provider, &settings.stt);
            if let Err(e) = settings.save_atomic(&path) {
                err(e);
                return 1;
            }
            out(format!(
                "consent accepted for: {}",
                if settings.disclosure_providers.is_empty() {
                    "Demo".into()
                } else {
                    settings.disclosure_providers.join(", ")
                }
            ));
            0
        }
        Some("revoke") => {
            settings.disclosure_accepted = false;
            settings.disclosure_providers.clear();
            if let Err(e) = settings.save_atomic(&path) {
                err(e);
                return 1;
            }
            out("consent revoked; microphone and screen sharing are blocked until accepted again".into());
            0
        }
        Some(other) => {
            err(format!(
                "unknown consent action '{other}' (expected show, accept, or revoke)"
            ));
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consent_show_accept_revoke_round_trips_temp_settings() {
        let dir = std::env::temp_dir().join(format!("windowsfall-consent-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");

        let mut lines = Vec::new();
        let mut errs = Vec::new();
        let rc = run(&["show".into()], &path, &mut |l| lines.push(l), &mut |e| errs.push(e));
        assert_eq!(rc, 0, "{errs:?}");
        assert!(lines.iter().any(|l| l.contains("not accepted")));

        lines.clear();
        let rc = run(
            &[
                "accept".into(),
                "--provider".into(),
                "Demo".into(),
                "--stt".into(),
                "whisper:small".into(),
            ],
            &path,
            &mut |l| lines.push(l),
            &mut |e| errs.push(e),
        );
        assert_eq!(rc, 0, "{errs:?}");
        let saved = Settings::load(&path).unwrap();
        assert!(saved.disclosure_accepted);
        assert_eq!(saved.disclosure_providers, vec!["provider:Demo", "stt:whisper:small"]);

        let rc = run(&["revoke".into()], &path, &mut |l| lines.push(l), &mut |e| errs.push(e));
        assert_eq!(rc, 0, "{errs:?}");
        let saved = Settings::load(&path).unwrap();
        assert!(!saved.disclosure_accepted);
        assert!(saved.disclosure_providers.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
