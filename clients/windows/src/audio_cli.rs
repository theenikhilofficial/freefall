//! OS-neutral helper for streaming an [`AudioSource`] (fake WAV microphone or
//! real WASAPI capture) through a [`Client`] session.
//!
//! No audio samples are ever logged or written to disk.

use std::time::{Duration, Instant};

use freefall_client_core::Client;
use freefall_client_core::audio::{AudioError, AudioSource, check_audio_consent};
use freefall_client_core::protocol::Mode;
use freefall_client_core::settings::Settings;
use freefall_client_core::transport::Transport;

#[derive(Debug, Clone, PartialEq)]
pub struct AudioStreamReport {
    pub chunks_sent: usize,
    pub bytes_sent: usize,
    pub peak_dbfs: f32,
    pub send_ms: f64,
    pub end_to_end_ms: f64,
}

/// Stream chunks from `source` to `client`, send `input.audio.end` with
/// optional `pointer`, and pump until `timeout` or until the brain emits
/// `command` results / `say` / `error` / stops.
pub fn stream_audio_turn<T: Transport>(
    settings: &Settings,
    source: &mut dyn AudioSource,
    client: &mut Client<T>,
    pointer: Option<[f64; 2]>,
    timeout: Duration,
) -> Result<AudioStreamReport, AudioError> {
    check_audio_consent(settings)?;
    if client.cfg.mode == Mode::Guide {
        // Guide mode accepts voice queries for explanation/drawing; audio itself is allowed.
    }
    let t0 = Instant::now();
    let mut chunks_sent = 0usize;
    let mut bytes_sent = 0usize;
    let mut peak_dbfs = -120.0f32;

    while let Some(chunk) = source.next_chunk()? {
        let lvl = source.level_dbfs();
        if lvl > peak_dbfs {
            peak_dbfs = lvl;
        }
        client
            .send_audio(&chunk)
            .map_err(|e| AudioError::Backend(format!("send_audio: {e}")))?;
        chunks_sent += 1;
        bytes_sent += chunk.len();
    }
    let send_ms = t0.elapsed().as_secs_f64() * 1_000.0;

    client
        .end_audio(pointer)
        .map_err(|e| AudioError::Backend(format!("end_audio: {e}")))?;

    let deadline = Instant::now() + timeout;
    let start_results = client.results.len();
    let start_said = client.said.len();
    let start_logs = client.log.len();
    while Instant::now() < deadline && !client.stopped() {
        let wait = (deadline - Instant::now()).min(Duration::from_millis(100));
        match client.pump(wait) {
            Ok(Some(_)) => {
                if client.results.len() > start_results || client.said.len() > start_said {
                    // Drain any trailing events briefly (e.g. say after commands).
                    let tail = Instant::now() + Duration::from_millis(150);
                    while Instant::now() < tail {
                        if client.pump(Duration::from_millis(30)).ok().flatten().is_none() {
                            break;
                        }
                    }
                    break;
                }
                if client.log.len() > start_logs
                    && client.log.iter().skip(start_logs).any(|l| {
                        l.starts_with("brain error ") || l.starts_with("error ") || l.contains("No speech heard")
                    })
                {
                    break;
                }
            }
            Ok(None) => {}
            Err(e) => return Err(AudioError::Backend(e)),
        }
    }

    Ok(AudioStreamReport {
        chunks_sent,
        bytes_sent,
        peak_dbfs,
        send_ms,
        end_to_end_ms: t0.elapsed().as_secs_f64() * 1_000.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::ClientConfig;
    use freefall_client_core::audio::WavSource;
    use freefall_client_core::fakes;
    use freefall_client_core::transport::{Incoming, Transport, mem_pair};

    fn test_wav_bytes() -> Vec<u8> {
        let samples = vec![2_000i16; 2_400]; // 100 ms @ 24 kHz mono
        let data_len = (samples.len() * 2) as u32;
        let mut out = Vec::with_capacity(44 + data_len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24_000u32.to_le_bytes());
        out.extend_from_slice(&48_000u32.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    #[test]
    fn stream_audio_turn_requires_consent_and_handles_fifty_cycles() {
        let wav = test_wav_bytes();
        let mut settings = Settings::default();
        let (ce, _be) = mem_pair();
        let mut client = Client::new(ClientConfig::new("windowsfall/0.1"), ce, fakes::backends(None).0);
        let mut src = WavSource::from_bytes(&wav).unwrap();
        assert!(matches!(
            stream_audio_turn(&settings, &mut src, &mut client, None, Duration::from_millis(50)),
            Err(AudioError::ConsentRequired(_))
        ));

        settings.disclosure_accepted = true;
        for _ in 0..50 {
            let (ce, mut be) = mem_pair();
            be.send_text(
                r#"{"type":"session.created","id":"e1","session":"s1","ts":0.1,"data":{"session":"s1","brain":"freefall/0.2"}}"#
                    .to_string(),
            )
            .unwrap();
            be.send_text(r#"{"type":"say","id":"e2","session":"s1","ts":0.2,"data":{"text":"ok"}}"#.to_string())
                .unwrap();
            let mut client = Client::new(ClientConfig::new("windowsfall/0.1"), ce, fakes::backends(None).0);
            client.start(Duration::from_millis(200)).unwrap();
            let mut src = WavSource::from_bytes(&wav).unwrap();
            let rep = stream_audio_turn(
                &settings,
                &mut src,
                &mut client,
                Some([10.0, 20.0]),
                Duration::from_millis(200),
            )
            .unwrap();
            assert_eq!(rep.chunks_sent, 3);
            let mut saw_end = false;
            while let Ok(Some(msg)) = be.recv(Duration::from_millis(10)) {
                if let Incoming::Text(t) = msg
                    && t.contains("input.audio.end")
                {
                    assert!(
                        t.contains("\"pointer\":{\"x\":10.0,\"y\":20.0}") || t.contains("\"x\":10.0"),
                        "{t}"
                    );
                    saw_end = true;
                }
            }
            assert!(saw_end, "expected input.audio.end");
        }
    }
}
