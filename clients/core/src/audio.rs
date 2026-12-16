//! OS-neutral audio capture primitives matching `app/Sources/FreefallClient/Audio.swift`
//! and `src/freefall/server/session.py`.
//!
//! Wire format:
//! - Binary frame kind `2` (`MediaKind::AudioIn`), header `>BdI` (13 bytes big-endian),
//!   payload = 24 kHz mono signed 16-bit little-endian PCM (`1,920` bytes per 40 ms chunk).
//! - End of utterance: `input.audio.end` with `{"pointer": {"x": ..., "y": ...}}` when a
//!   pointer position is available (or `{}` otherwise).
//!
//! Privacy:
//! - Nothing is logged or written to disk here.
//! - Audio capture refuses to start until the user accepts the disclosure
//!   ([`check_audio_consent`]).

use std::collections::VecDeque;
use std::fmt;
use std::path::Path;

use crate::settings::Settings;

/// Required wire sample rate for `MediaKind::AudioIn` (matches macOS & brain).
pub const SAMPLE_RATE: u32 = 24_000;
pub const CHANNELS: u16 = 1;
pub const CHUNK_MS: usize = 40;
pub const SAMPLES_PER_CHUNK: usize = (SAMPLE_RATE as usize) * CHUNK_MS / 1_000; // 960
pub const CHUNK_BYTES: usize = SAMPLES_PER_CHUNK * 2; // 1,920
/// Hard utterance cap matching `MAX_TALK_S` in `src/freefall/server/session.py`.
pub const MAX_TALK_SECS: usize = 120;
/// Bounded queue depth: 64 chunks * 40 ms = 2.56 s; oldest dropped when full.
pub const MAX_QUEUE_CHUNKS: usize = 64;
/// Silence floor in dBFS matching `src/freefall/audio/vad.py`.
pub const SILENCE_DBFS: f32 = -120.0;
/// Maximum WAV size accepted by [`WavSource`] (`120 s` at 192 kHz stereo PCM16 + header).
const MAX_WAV_BYTES: usize = 192_000 * 2 * 2 * MAX_TALK_SECS + 1024;

pub const LOCAL_STT_MODELS: &[&str] = &["parakeet:v3", "canary:180m-flash", "whisper:small", "whisper:turbo"];

/// Metadata for an audio input device (no audio samples or secrets).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Errors produced by audio enumeration or capture backends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioError {
    NoDevice,
    DeviceLost(String),
    AccessDenied,
    FormatUnsupported(String),
    ConsentRequired(String),
    Backend(String),
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AudioError::NoDevice => write!(f, "no_audio_device: no active microphone was found"),
            AudioError::DeviceLost(msg) => {
                write!(f, "audio_device_lost: microphone disconnected or invalidated ({msg})")
            }
            AudioError::AccessDenied => write!(
                f,
                "audio_access_denied: microphone access is blocked; open ms-settings:privacy-microphone to allow it"
            ),
            AudioError::FormatUnsupported(msg) => write!(f, "audio_format_unsupported: {msg}"),
            AudioError::ConsentRequired(msg) => write!(f, "consent_required: {msg}"),
            AudioError::Backend(msg) => write!(f, "audio_error: {msg}"),
        }
    }
}

impl std::error::Error for AudioError {}

/// Collects mono PCM16 samples and emits fixed-size 40 ms little-endian chunks (`1,920` bytes).
#[derive(Debug, Clone)]
pub struct PcmChunker {
    samples_per_chunk: usize,
    pending: Vec<i16>,
}

impl Default for PcmChunker {
    fn default() -> Self {
        Self::new(CHUNK_MS, SAMPLE_RATE)
    }
}

impl PcmChunker {
    pub fn new(chunk_ms: usize, sample_rate: u32) -> Self {
        assert!((20..=40).contains(&chunk_ms), "chunks are 20-40 ms");
        let samples_per_chunk = (sample_rate as usize) * chunk_ms / 1_000;
        assert!(samples_per_chunk > 0);
        Self {
            samples_per_chunk,
            pending: Vec::with_capacity(samples_per_chunk * 2),
        }
    }

    pub fn samples_per_chunk(&self) -> usize {
        self.samples_per_chunk
    }

    pub fn push(&mut self, samples: &[i16]) -> Vec<Vec<u8>> {
        self.pending.extend_from_slice(samples);
        let mut out = Vec::new();
        while self.pending.len() >= self.samples_per_chunk {
            let chunk: Vec<i16> = self.pending.drain(..self.samples_per_chunk).collect();
            out.push(samples_to_le_bytes(&chunk));
        }
        out
    }

    pub fn flush(&mut self) -> Option<Vec<u8>> {
        if self.pending.is_empty() {
            return None;
        }
        let tail = std::mem::take(&mut self.pending);
        Some(samples_to_le_bytes(&tail))
    }

    pub fn clear(&mut self) {
        self.pending.clear();
    }
}

pub fn samples_to_le_bytes(samples: &[i16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Pure-Rust linear resampler for mono PCM16, used when WASAPI `AUTOCONVERTPCM`
/// is unavailable or when reading WAV files at arbitrary sample rates.
pub fn resample_mono_i16(samples: &[i16], src_rate: u32, dst_rate: u32) -> Vec<i16> {
    if samples.is_empty() || src_rate == 0 || dst_rate == 0 {
        return Vec::new();
    }
    if src_rate == dst_rate {
        return samples.to_vec();
    }
    let out_len = ((samples.len() as u128) * (dst_rate as u128) / (src_rate as u128)) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = (i as f64) * (src_rate as f64) / (dst_rate as f64);
        let j = pos as usize;
        let frac = pos - (j as f64);
        let a = samples.get(j).copied().unwrap_or(0) as f64;
        let b = samples.get(j + 1).copied().unwrap_or(a as i16) as f64;
        let v = (a + (b - a) * frac).round().clamp(i16::MIN as f64, i16::MAX as f64);
        out.push(v as i16);
    }
    out
}

/// Downmix interleaved `f32` samples (`-1.0..=1.0`) to mono `i16`.
pub fn interleaved_f32_to_mono_i16(bytes: &[u8], channels: usize) -> Vec<i16> {
    if channels == 0 {
        return Vec::new();
    }
    let frame_bytes = channels * 4;
    let frames = bytes.len() / frame_bytes;
    let mut out = Vec::with_capacity(frames);
    for f in 0..frames {
        let mut sum = 0.0f32;
        for c in 0..channels {
            let off = f * frame_bytes + c * 4;
            let s = f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
            sum += if s.is_finite() { s } else { 0.0 };
        }
        let mono = (sum / channels as f32).clamp(-1.0, 1.0);
        out.push((mono * 32_767.0).round() as i16);
    }
    out
}

/// Downmix interleaved `i16` samples to mono `i16`.
pub fn interleaved_i16_to_mono_i16(bytes: &[u8], channels: usize) -> Vec<i16> {
    if channels == 0 {
        return Vec::new();
    }
    let frame_bytes = channels * 2;
    let frames = bytes.len() / frame_bytes;
    let mut out = Vec::with_capacity(frames);
    for f in 0..frames {
        let mut sum = 0i32;
        for c in 0..channels {
            let off = f * frame_bytes + c * 2;
            sum += i16::from_le_bytes(bytes[off..off + 2].try_into().unwrap()) as i32;
        }
        out.push((sum / channels as i32).clamp(i16::MIN as i32, i16::MAX as i32) as i16);
    }
    out
}

/// Downmix interleaved `i32` samples to mono `i16`.
pub fn interleaved_i32_to_mono_i16(bytes: &[u8], channels: usize) -> Vec<i16> {
    if channels == 0 {
        return Vec::new();
    }
    let frame_bytes = channels * 4;
    let frames = bytes.len() / frame_bytes;
    let mut out = Vec::with_capacity(frames);
    for f in 0..frames {
        let mut sum = 0i64;
        for c in 0..channels {
            let off = f * frame_bytes + c * 4;
            sum += i32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()) as i64;
        }
        let mono = (sum / channels as i64) >> 16;
        out.push(mono.clamp(i16::MIN as i64, i16::MAX as i64) as i16);
    }
    out
}

/// Bounded PCM chunk queue; when full, drops the oldest chunk so memory never grows.
#[derive(Debug)]
pub struct AudioQueue {
    cap: usize,
    items: VecDeque<Vec<u8>>,
    dropped: u64,
}

impl Default for AudioQueue {
    fn default() -> Self {
        Self::new(MAX_QUEUE_CHUNKS)
    }
}

impl AudioQueue {
    pub fn new(cap: usize) -> Self {
        assert!(cap > 0, "queue capacity must be positive");
        Self {
            cap,
            items: VecDeque::with_capacity(cap),
            dropped: 0,
        }
    }

    pub fn push(&mut self, chunk: Vec<u8>) {
        if self.items.len() == self.cap {
            self.items.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.items.push_back(chunk);
    }

    pub fn pop(&mut self) -> Option<Vec<u8>> {
        self.items.pop_front()
    }

    pub fn drain_all(&mut self) -> Vec<Vec<u8>> {
        self.items.drain(..).collect()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}

/// RMS level in dBFS (`-120.0` for silence, `0.0` for full-scale).
pub fn rms_dbfs(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return SILENCE_DBFS;
    }
    let acc: f64 = samples
        .iter()
        .map(|&s| {
            let x = (s as f64) / 32_768.0;
            x * x
        })
        .sum::<f64>()
        / (samples.len() as f64);
    if acc <= 0.0 {
        return SILENCE_DBFS;
    }
    (20.0 * acc.sqrt().log10()) as f32
}

/// Normalized `0.0..=1.0` meter matching `AudioLevel.level` in `Audio.swift` (`-50..0 dBFS`).
pub fn normalized_level(samples: &[i16]) -> f64 {
    let db = rms_dbfs(samples) as f64;
    if db <= SILENCE_DBFS as f64 {
        return 0.0;
    }
    ((db + 50.0) / 50.0).clamp(0.0, 1.0)
}

/// Source of 24 kHz mono PCM16 chunks (real WASAPI mic or fake WAV/test source).
pub trait AudioSource {
    fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, AudioError>;
    fn level_dbfs(&self) -> f32;
    fn stop(&mut self);
}

/// Parse a 16-bit PCM WAV file into `(mono_i16_samples, sample_rate)`.
pub fn parse_wav_pcm16(bytes: &[u8]) -> Result<(Vec<i16>, u32), AudioError> {
    if bytes.len() > MAX_WAV_BYTES {
        return Err(AudioError::FormatUnsupported("WAV file exceeds 120 s limit".into()));
    }
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(AudioError::FormatUnsupported("not a RIFF/WAVE file".into()));
    }
    let mut off = 12usize;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits_per_sample = 0u16;
    let mut audio_format = 0u16;
    let mut data_slice: Option<&[u8]> = None;

    while off + 8 <= bytes.len() {
        let id = &bytes[off..off + 4];
        let size = u32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap()) as usize;
        off += 8;
        let end = off
            .checked_add(size)
            .ok_or_else(|| AudioError::FormatUnsupported("truncated WAV chunk".into()))?;
        if end > bytes.len() {
            return Err(AudioError::FormatUnsupported("truncated WAV chunk".into()));
        }
        if id == b"fmt " {
            if size < 16 {
                return Err(AudioError::FormatUnsupported("invalid WAV fmt chunk".into()));
            }
            audio_format = u16::from_le_bytes(bytes[off..off + 2].try_into().unwrap());
            channels = u16::from_le_bytes(bytes[off + 2..off + 4].try_into().unwrap());
            sample_rate = u32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap());
            bits_per_sample = u16::from_le_bytes(bytes[off + 14..off + 16].try_into().unwrap());
        } else if id == b"data" {
            data_slice = Some(&bytes[off..end]);
        }
        // Chunks are word-aligned (padded to even byte count).
        off = end.saturating_add(size & 1);
    }

    if audio_format != 1 || bits_per_sample != 16 || channels == 0 || sample_rate == 0 {
        return Err(AudioError::FormatUnsupported(
            "only 16-bit PCM WAV with >= 1 channel is supported".into(),
        ));
    }
    let data = data_slice.ok_or_else(|| AudioError::FormatUnsupported("WAV has no data chunk".into()))?;
    if !data.len().is_multiple_of(channels as usize * 2) {
        return Err(AudioError::FormatUnsupported("WAV data is not frame-aligned".into()));
    }
    let samples = interleaved_i16_to_mono_i16(data, channels as usize);
    Ok((samples, sample_rate))
}

/// "Fake microphone" that streams a 16-bit PCM WAV through the exact same
/// resampler + [`PcmChunker`] + level meter path as live WASAPI capture.
#[derive(Debug)]
pub struct WavSource {
    chunks: VecDeque<Vec<u8>>,
    last_dbfs: f32,
    stopped: bool,
}

impl WavSource {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, AudioError> {
        let (mono, src_rate) = parse_wav_pcm16(bytes)?;
        let resampled = resample_mono_i16(&mono, src_rate, SAMPLE_RATE);
        let mut chunker = PcmChunker::default();
        let mut chunks: VecDeque<Vec<u8>> = chunker.push(&resampled).into_iter().collect();
        if let Some(tail) = chunker.flush() {
            chunks.push_back(tail);
        }
        Ok(Self {
            chunks,
            last_dbfs: SILENCE_DBFS,
            stopped: false,
        })
    }

    pub fn from_path(path: &Path) -> Result<Self, AudioError> {
        let meta = std::fs::metadata(path).map_err(|e| AudioError::Backend(format!("stat WAV: {e}")))?;
        if meta.len() as usize > MAX_WAV_BYTES {
            return Err(AudioError::FormatUnsupported("WAV file exceeds 120 s limit".into()));
        }
        let bytes = std::fs::read(path).map_err(|e| AudioError::Backend(format!("read WAV: {e}")))?;
        Self::from_bytes(&bytes)
    }

    pub fn remaining_chunks(&self) -> usize {
        self.chunks.len()
    }
}

impl AudioSource for WavSource {
    fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, AudioError> {
        if self.stopped {
            return Ok(None);
        }
        let Some(chunk) = self.chunks.pop_front() else {
            return Ok(None);
        };
        let samples = interleaved_i16_to_mono_i16(&chunk, 1);
        self.last_dbfs = rms_dbfs(&samples);
        Ok(Some(chunk))
    }

    fn level_dbfs(&self) -> f32 {
        self.last_dbfs
    }

    fn stop(&mut self) {
        self.stopped = true;
        self.chunks.clear();
    }
}

/// True when `stt` runs strictly on this PC (`127.0.0.1` loopback server or local ONNX model).
pub fn stt_stays_local(stt: &str) -> bool {
    let s = stt.trim();
    if s.is_empty() {
        return false;
    }
    if LOCAL_STT_MODELS.contains(&s) || s.starts_with("fake:") {
        return true;
    }
    s == "whisper-local" || s.starts_with("whisper-local:")
}

/// Validate an `--stt` spec accepted by `src/freefall/audio/stt.py`. Empty string
/// means "use the brain's configured default".
pub fn validate_stt_spec(spec: &str) -> Result<(), String> {
    let s = spec.trim();
    if s.is_empty() || s == "whisper-local" || LOCAL_STT_MODELS.contains(&s) {
        return Ok(());
    }
    let Some((vendor, model)) = s.split_once(':') else {
        return Err(format!(
            "invalid stt spec '{s}': expected e.g. whisper:small, parakeet:v3, whisper-local, openai:gpt-4o-mini-transcribe, or fake:text"
        ));
    };
    if model.trim().is_empty() {
        return Err(format!("invalid stt spec '{s}': model name must not be empty"));
    }
    match vendor {
        "openai" | "groq" | "gemini" | "whisper-local" | "openai-compatible" | "fake" => Ok(()),
        "deepseek" if model == "asr" => Ok(()),
        _ => Err(format!("unknown stt vendor '{vendor}' in '{s}'")),
    }
}

/// Plain-language disclosure listing who receives audio, screen, and app text.
pub fn disclosure_summary(provider: &str, stt: &str) -> String {
    let screen_dest = if provider.trim().is_empty() || provider.eq_ignore_ascii_case("demo") {
        "Demo (local fake, nothing leaves this PC)".to_string()
    } else if provider.eq_ignore_ascii_case("local") || provider.eq_ignore_ascii_case("ollama") {
        format!("{provider} (local on this PC)")
    } else {
        provider.to_string()
    };
    let audio_dest = if stt.trim().is_empty() {
        "brain default speech-to-text (may match your model provider; configure with --stt)".to_string()
    } else if stt_stays_local(stt) {
        format!("{stt} (local on this PC / 127.0.0.1 only)")
    } else {
        format!("{stt} (audio sent to this provider when you hold push-to-talk)")
    };
    format!(
        "What leaves your computer when you use WindowsFall:\n\
         - Screen frames & accessibility text: {screen_dest}\n\
         - Microphone audio (push-to-talk only): {audio_dest}\n\
         - Audio is never written to disk or logged.\n\
         - Password fields are never read or sent.\n\
         - Run `windowsfall consent accept` to allow, or `windowsfall consent revoke` to stop."
    )
}

/// Compute the provider/STT recipient list saved when consent is accepted.
pub fn consent_recipients(provider: &str, stt: &str) -> Vec<String> {
    let mut list = Vec::new();
    let p = provider.trim();
    if !p.is_empty() {
        list.push(format!("provider:{p}"));
    }
    let s = stt.trim();
    if !s.is_empty() {
        list.push(format!("stt:{s}"));
    }
    list
}

/// Gate that must pass before opening the microphone or streaming audio.
pub fn check_audio_consent(settings: &Settings) -> Result<(), AudioError> {
    if !settings.disclosure_accepted {
        return Err(AudioError::ConsentRequired(format!(
            "disclosure not accepted for provider '{}' / stt '{}'; run `windowsfall consent show` then `windowsfall consent accept`",
            settings.provider,
            if settings.stt.is_empty() {
                "default"
            } else {
                &settings.stt
            }
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeAudioDevice {
        chunks: VecDeque<Result<Vec<u8>, AudioError>>,
        last_dbfs: f32,
        stopped: bool,
    }

    impl AudioSource for FakeAudioDevice {
        fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, AudioError> {
            if self.stopped {
                return Ok(None);
            }
            match self.chunks.pop_front() {
                Some(Ok(c)) => {
                    let s = interleaved_i16_to_mono_i16(&c, 1);
                    self.last_dbfs = rms_dbfs(&s);
                    Ok(Some(c))
                }
                Some(Err(e)) => Err(e),
                None => Ok(None),
            }
        }
        fn level_dbfs(&self) -> f32 {
            self.last_dbfs
        }
        fn stop(&mut self) {
            self.stopped = true;
            self.chunks.clear();
        }
    }

    fn build_wav(samples: &[i16], sample_rate: u32, channels: u16) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let mut out = Vec::with_capacity(44 + data_len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        let byte_rate = sample_rate * (channels as u32) * 2;
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&(channels * 2).to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for &s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    #[test]
    fn chunker_emits_40ms_1920_byte_le_chunks_and_flushes_tail() {
        let mut c = PcmChunker::default();
        assert_eq!(c.samples_per_chunk(), 960);
        let first = vec![100i16; 500];
        assert!(c.push(&first).is_empty());
        let second = vec![-200i16; 600];
        let out = c.push(&second);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].len(), CHUNK_BYTES);
        assert_eq!(i16::from_le_bytes([out[0][0], out[0][1]]), 100);
        assert_eq!(i16::from_le_bytes([out[0][1918], out[0][1919]]), -200);
        let tail = c.flush().unwrap();
        assert_eq!(tail.len(), 140 * 2);
        assert!(c.flush().is_none());
    }

    #[test]
    fn resampler_and_format_converters_produce_mono_24k() {
        let src_48k: Vec<i16> = (0..4_800)
            .map(|i| ((i as f64 * 0.05).sin() * 12_000.0) as i16)
            .collect();
        let out = resample_mono_i16(&src_48k, 48_000, SAMPLE_RATE);
        assert_eq!(out.len(), 2_400);

        let src_16k = vec![1_000i16; 1_600];
        assert_eq!(resample_mono_i16(&src_16k, 16_000, SAMPLE_RATE).len(), 2_400);
        assert_eq!(resample_mono_i16(&src_16k, SAMPLE_RATE, SAMPLE_RATE), src_16k);

        // Stereo f32 -> mono i16.
        let mut f32_bytes = Vec::new();
        for _ in 0..4 {
            f32_bytes.extend_from_slice(&0.5f32.to_le_bytes());
            f32_bytes.extend_from_slice(&(-0.5f32).to_le_bytes());
        }
        assert_eq!(interleaved_f32_to_mono_i16(&f32_bytes, 2), vec![0; 4]);

        // Stereo i32 -> mono i16.
        let mut i32_bytes = Vec::new();
        for _ in 0..2 {
            i32_bytes.extend_from_slice(&(1000i32 << 16).to_le_bytes());
            i32_bytes.extend_from_slice(&(3000i32 << 16).to_le_bytes());
        }
        assert_eq!(interleaved_i32_to_mono_i16(&i32_bytes, 2), vec![2000; 2]);
    }

    #[test]
    fn queue_is_bounded_and_drops_oldest() {
        let mut q = AudioQueue::new(3);
        q.push(vec![1]);
        q.push(vec![2]);
        q.push(vec![3]);
        q.push(vec![4]);
        assert_eq!(q.len(), 3);
        assert_eq!(q.dropped(), 1);
        assert_eq!(q.pop(), Some(vec![2]));
        assert_eq!(q.pop(), Some(vec![3]));
        assert_eq!(q.pop(), Some(vec![4]));
        assert_eq!(q.pop(), None);
    }

    #[test]
    fn level_meter_matches_dbfs_and_swift_scale() {
        assert_eq!(rms_dbfs(&[]), SILENCE_DBFS);
        assert_eq!(rms_dbfs(&[0; 100]), SILENCE_DBFS);
        assert_eq!(normalized_level(&[0; 100]), 0.0);

        let full = vec![i16::MAX; 960];
        let db = rms_dbfs(&full);
        assert!((-0.1..=0.01).contains(&db), "db={db}");
        assert!((normalized_level(&full) - 1.0).abs() < 0.01);
    }

    #[test]
    fn wav_source_streams_and_resamples_stereo_16k_wav() {
        // 0.1 s stereo at 16 kHz = 1,600 frames -> 2,400 samples at 24 kHz -> 2 full chunks + 480-sample tail.
        let mut interleaved = Vec::with_capacity(3_200);
        for _ in 0..1_600 {
            interleaved.push(4_000i16);
            interleaved.push(4_000i16);
        }
        let wav = build_wav(&interleaved, 16_000, 2);
        let mut src = WavSource::from_bytes(&wav).unwrap();
        let c1 = src.next_chunk().unwrap().unwrap();
        let c2 = src.next_chunk().unwrap().unwrap();
        let c3 = src.next_chunk().unwrap().unwrap();
        assert_eq!(c1.len(), CHUNK_BYTES);
        assert_eq!(c2.len(), CHUNK_BYTES);
        assert_eq!(c3.len(), 480 * 2);
        assert!(src.level_dbfs() > -30.0);
        assert!(src.next_chunk().unwrap().is_none());
        assert!(WavSource::from_bytes(b"not a wav").is_err());
    }

    #[test]
    fn consent_gate_and_device_loss_errors() {
        let mut s = Settings::default();
        let err = check_audio_consent(&s).unwrap_err();
        assert!(matches!(err, AudioError::ConsentRequired(_)));
        assert!(err.to_string().contains("windowsfall consent accept"));

        s.disclosure_accepted = true;
        s.stt = "whisper:small".into();
        assert!(check_audio_consent(&s).is_ok());
        assert!(stt_stays_local("whisper:small"));
        assert!(stt_stays_local("whisper-local"));
        assert!(!stt_stays_local("openai:gpt-4o-mini-transcribe"));
        assert!(disclosure_summary("OpenAI", "openai:gpt-4o-mini-transcribe").contains("OpenAI"));

        assert!(validate_stt_spec("whisper:small").is_ok());
        assert!(validate_stt_spec("whisper-local").is_ok());
        assert!(validate_stt_spec("deepseek:asr").is_ok());
        assert!(validate_stt_spec("bogus:model").is_err());

        let denied = AudioError::AccessDenied.to_string();
        assert!(denied.contains("ms-settings:privacy-microphone"));

        let mut dev = FakeAudioDevice {
            chunks: VecDeque::from([
                Ok(vec![0u8; CHUNK_BYTES]),
                Err(AudioError::DeviceLost("unplugged".into())),
            ]),
            last_dbfs: SILENCE_DBFS,
            stopped: false,
        };
        assert_eq!(dev.next_chunk().unwrap().unwrap().len(), CHUNK_BYTES);
        assert!(matches!(dev.next_chunk().unwrap_err(), AudioError::DeviceLost(_)));
        dev.stop();
        assert!(dev.next_chunk().unwrap().is_none());
    }
}
