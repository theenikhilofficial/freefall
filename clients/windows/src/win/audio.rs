//! Windows WASAPI shared-mode microphone capture.
//!
//! Design:
//! - Loaded strictly on demand: `mmdevapi.dll` / `AudioSes.dll` are never loaded
//!   until [`list_input_devices`] or [`WasapiCapture::start`] is explicitly called.
//! - Zero background audio thread when idle: the capture thread is spawned only
//!   on [`WasapiCapture::start`] (PTT key down) and joined + COM interfaces
//!   released on [`WasapiCapture::stop`] / `Drop` (PTT key up).
//! - Prefers 24 kHz mono PCM16 LE via `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM |
//!   AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY`, with an automatic fallback to the
//!   endpoint mix format plus our pure-Rust channel downmix and resampler.
//! - Event-driven wait (`AUDCLNT_STREAMFLAGS_EVENTCALLBACK` +
//!   `WaitForMultipleObjects`): no busy loops, no timers.
//! - Bounded chunk queue (`MAX_QUEUE_CHUNKS`, drop oldest). Zero audio is ever
//!   written to disk or logged.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use freefall_client_core::audio::{
    AudioDeviceInfo, AudioError, AudioQueue, AudioSource, CHANNELS, MAX_QUEUE_CHUNKS, PcmChunker, SAMPLE_RATE,
    SILENCE_DBFS, interleaved_f32_to_mono_i16, interleaved_i16_to_mono_i16, interleaved_i32_to_mono_i16,
    resample_mono_i16, rms_dbfs,
};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, E_ACCESSDENIED, ERROR_NOT_FOUND, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_SERVICE_NOT_RUNNING, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    DEVICE_STATE_ACTIVE, IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    WAVEFORMATEX, WAVEFORMATEXTENSIBLE, eCapture, eConsole,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, STGM_READ,
};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::core::{GUID, HSTRING};

const WAVE_FORMAT_PCM_TAG: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT_TAG: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE_TAG: u16 = 0xFFFE;
const KSDATAFORMAT_SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

const HR_E_ACCESSDENIED: i32 = E_ACCESSDENIED.0;
const HR_ERROR_NOT_FOUND: i32 = windows::core::HRESULT::from_win32(ERROR_NOT_FOUND.0).0;
const HR_AUDCLNT_DEVICE_INVALIDATED: i32 = AUDCLNT_E_DEVICE_INVALIDATED.0;
const HR_AUDCLNT_SERVICE_NOT_RUNNING: i32 = AUDCLNT_E_SERVICE_NOT_RUNNING.0;
const MAX_DEVICES: u32 = 128;
const WAIT_TIMEOUT_MS: u32 = 250;
const BUFFER_DURATION_HNS: i64 = 1_000_000; // 100 ms in 100-ns units

/// Map common WASAPI/COM HRESULTs to clear, user-actionable [`AudioError`] values.
pub fn map_hresult(hr: i32, context: &str) -> AudioError {
    match hr {
        HR_E_ACCESSDENIED => AudioError::AccessDenied,
        HR_ERROR_NOT_FOUND => AudioError::NoDevice,
        HR_AUDCLNT_DEVICE_INVALIDATED | HR_AUDCLNT_SERVICE_NOT_RUNNING => {
            AudioError::DeviceLost(format!("{context}: 0x{:08X}", hr as u32))
        }
        other => AudioError::Backend(format!("{context}: 0x{:08X}", other as u32)),
    }
}

fn device_id(dev: &IMMDevice) -> Option<String> {
    // SAFETY: GetId returns a CoTaskMem-allocated UTF-16 string freed below.
    let pwstr = unsafe { dev.GetId() }.ok()?;
    // SAFETY: valid NUL-terminated UTF-16 string until CoTaskMemFree.
    let s = unsafe { pwstr.to_string() }.ok();
    // SAFETY: allocated by IMMDevice::GetId.
    unsafe { CoTaskMemFree(Some(pwstr.0.cast())) };
    s
}

fn device_friendly_name(dev: &IMMDevice) -> String {
    // SAFETY: reads PKEY_Device_FriendlyName from the device property store and clears PROPVARIANT.
    unsafe {
        let Ok(store): Result<IPropertyStore, _> = dev.OpenPropertyStore(STGM_READ) else {
            return "Microphone".into();
        };
        let Ok(mut val) = store.GetValue(&PKEY_Device_FriendlyName) else {
            return "Microphone".into();
        };
        let name = if val.Anonymous.Anonymous.vt.0 == 31 {
            // VT_LPWSTR = 31
            let ptr = val.Anonymous.Anonymous.Anonymous.pwszVal;
            if ptr.is_null() {
                "Microphone".into()
            } else {
                ptr.to_string().unwrap_or_else(|_| "Microphone".into())
            }
        } else {
            "Microphone".into()
        };
        let _ = PropVariantClear(&mut val);
        name
    }
}

/// Enumerate active Windows capture devices and mark the default console endpoint.
/// Do NOT call this while idle if you want `mmdevapi.dll` left unloaded.
pub fn list_input_devices() -> Result<Vec<AudioDeviceInfo>, AudioError> {
    // SAFETY: initializes COM on this thread if needed, enumerates capture endpoints,
    // and releases all COM objects before returning.
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let uninit = hr.is_ok();
        let res = (|| -> Result<Vec<AudioDeviceInfo>, AudioError> {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| map_hresult(e.code().0, "enumerator"))?;
            let default_id = enumerator
                .GetDefaultAudioEndpoint(eCapture, eConsole)
                .ok()
                .and_then(|d| device_id(&d));
            let col = enumerator
                .EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
                .map_err(|e| map_hresult(e.code().0, "EnumAudioEndpoints"))?;
            let count = col
                .GetCount()
                .map_err(|e| map_hresult(e.code().0, "GetCount"))?
                .min(MAX_DEVICES);
            let mut out = Vec::new();
            for i in 0..count {
                if let Ok(dev) = col.Item(i)
                    && let Some(id) = device_id(&dev)
                {
                    let is_default = default_id.as_deref() == Some(id.as_str());
                    out.push(AudioDeviceInfo {
                        name: device_friendly_name(&dev),
                        is_default,
                        id,
                    });
                }
            }
            Ok(out)
        })();
        if uninit {
            CoUninitialize();
        }
        res
    }
}

#[derive(Clone, Copy)]
enum SampleKind {
    I16,
    I32,
    F32,
}

#[derive(Clone, Copy)]
struct FormatDesc {
    sample_rate: u32,
    channels: usize,
    kind: SampleKind,
    frame_bytes: usize,
}

fn describe_mix_format(pwfx: *const WAVEFORMATEX) -> Result<FormatDesc, AudioError> {
    // SAFETY: caller guarantees `pwfx` points to a valid WAVEFORMATEX returned by GetMixFormat.
    let wfx = unsafe { &*pwfx };
    let channels = wfx.nChannels as usize;
    let sample_rate = wfx.nSamplesPerSec;
    let bits = wfx.wBitsPerSample;
    let kind = match wfx.wFormatTag {
        WAVE_FORMAT_PCM_TAG if bits == 16 => SampleKind::I16,
        WAVE_FORMAT_PCM_TAG if bits == 32 => SampleKind::I32,
        WAVE_FORMAT_IEEE_FLOAT_TAG if bits == 32 => SampleKind::F32,
        WAVE_FORMAT_EXTENSIBLE_TAG => {
            // SAFETY: WAVE_FORMAT_EXTENSIBLE begins with WAVEFORMATEX and cbSize >= 22.
            let ext = unsafe { &*(pwfx.cast::<WAVEFORMATEXTENSIBLE>()) };
            let sub = unsafe { std::ptr::read_unaligned(std::ptr::addr_of!(ext.SubFormat)) };
            if sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT && bits == 32 {
                SampleKind::F32
            } else if sub == KSDATAFORMAT_SUBTYPE_PCM && bits == 16 {
                SampleKind::I16
            } else if sub == KSDATAFORMAT_SUBTYPE_PCM && bits == 32 {
                SampleKind::I32
            } else {
                return Err(AudioError::FormatUnsupported(format!(
                    "unsupported extensible mix format ({bits}-bit)"
                )));
            }
        }
        tag => {
            return Err(AudioError::FormatUnsupported(format!(
                "unsupported mix format tag={tag} bits={bits}"
            )));
        }
    };
    let frame_bytes = (wfx.nBlockAlign as usize).max(channels * (bits as usize / 8));
    if channels == 0 || sample_rate == 0 || frame_bytes == 0 {
        return Err(AudioError::FormatUnsupported("invalid mix format dimensions".into()));
    }
    Ok(FormatDesc {
        sample_rate,
        channels,
        kind,
        frame_bytes,
    })
}

fn target_wfex() -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM_TAG,
        nChannels: CHANNELS,
        nSamplesPerSec: SAMPLE_RATE,
        nAvgBytesPerSec: SAMPLE_RATE * (CHANNELS as u32) * 2,
        nBlockAlign: CHANNELS * 2,
        wBitsPerSample: 16,
        cbSize: 0,
    }
}

struct EventHandle(HANDLE);

// SAFETY: Win32 event HANDLE is safe to signal and close from another thread.
unsafe impl Send for EventHandle {}
unsafe impl Sync for EventHandle {}

impl EventHandle {
    fn new_auto_reset() -> Result<Self, AudioError> {
        // SAFETY: anonymous auto-reset unsignaled event, closed on Drop.
        let h =
            unsafe { CreateEventW(None, false, false, None) }.map_err(|e| map_hresult(e.code().0, "CreateEventW"))?;
        Ok(Self(h))
    }

    fn signal(&self) {
        // SAFETY: valid event HANDLE owned by EventHandle.
        unsafe {
            let _ = SetEvent(self.0);
        }
    }
}

impl Drop for EventHandle {
    fn drop(&mut self) {
        // SAFETY: valid handle owned exclusively by EventHandle.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct SharedState {
    queue: Mutex<AudioQueue>,
    error: Mutex<Option<AudioError>>,
    level_bits: AtomicU32,
    stop: AtomicBool,
    dropped_total: AtomicU32,
}

/// Active WASAPI shared-mode capture session. Spawns its thread strictly in
/// [`Self::start`] and tears down thread + COM interfaces in [`Self::stop`] / `Drop`.
pub struct WasapiCapture {
    state: Arc<SharedState>,
    stop_event: Arc<EventHandle>,
    thread: Option<JoinHandle<()>>,
}

impl WasapiCapture {
    pub fn start(preferred_device_id: Option<&str>) -> Result<Self, AudioError> {
        let stop_event = Arc::new(EventHandle::new_auto_reset()?);
        let state = Arc::new(SharedState {
            queue: Mutex::new(AudioQueue::new(MAX_QUEUE_CHUNKS)),
            error: Mutex::new(None),
            level_bits: AtomicU32::new(SILENCE_DBFS.to_bits()),
            stop: AtomicBool::new(false),
            dropped_total: AtomicU32::new(0),
        });
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<(), AudioError>>(1);
        let dev_id = preferred_device_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let st = Arc::clone(&state);
        let stop_ev = Arc::clone(&stop_event);

        let handle = thread::Builder::new()
            .name("windowsfall-wasapi".into())
            .spawn(move || capture_thread(dev_id, st, stop_ev, ready_tx))
            .map_err(|e| AudioError::Backend(format!("spawn audio thread: {e}")))?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                state,
                stop_event,
                thread: Some(handle),
            }),
            Ok(Err(e)) => {
                let _ = handle.join();
                Err(e)
            }
            Err(_) => {
                let _ = handle.join();
                Err(AudioError::Backend("audio thread exited during startup".into()))
            }
        }
    }

    pub fn dropped_chunks(&self) -> u64 {
        self.state.dropped_total.load(Ordering::Relaxed) as u64
    }

    pub fn drain_chunks(&self) -> Vec<Vec<u8>> {
        self.state.queue.lock().map(|mut q| q.drain_all()).unwrap_or_default()
    }
}

impl AudioSource for WasapiCapture {
    fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, AudioError> {
        if let Ok(mut q) = self.state.queue.lock()
            && let Some(chunk) = q.pop()
        {
            return Ok(Some(chunk));
        }
        if let Ok(g) = self.state.error.lock()
            && let Some(err) = g.clone()
        {
            return Err(err);
        }
        Ok(None)
    }

    fn level_dbfs(&self) -> f32 {
        f32::from_bits(self.state.level_bits.load(Ordering::Relaxed))
    }

    fn stop(&mut self) {
        self.state.stop.store(true, Ordering::SeqCst);
        self.stop_event.signal();
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

impl Drop for WasapiCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

fn push_chunk(state: &SharedState, chunk: Vec<u8>) {
    if let Ok(mut q) = state.queue.lock() {
        let before = q.dropped();
        q.push(chunk);
        if q.dropped() > before {
            state.dropped_total.store(q.dropped() as u32, Ordering::Relaxed);
        }
    }
}

fn capture_thread(
    dev_id: Option<String>,
    state: Arc<SharedState>,
    stop_event: Arc<EventHandle>,
    ready_tx: std::sync::mpsc::SyncSender<Result<(), AudioError>>,
) {
    // SAFETY: initializes COM on the dedicated audio thread; all COM objects are
    // created and dropped strictly within this function before CoUninitialize.
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let uninit = hr.is_ok();
        let res = run_wasapi_loop(dev_id.as_deref(), &state, &stop_event, &ready_tx);
        if let Err(err) = res {
            if let Ok(mut g) = state.error.lock() {
                *g = Some(err.clone());
            }
            let _ = ready_tx.send(Err(err));
        }
        if uninit {
            CoUninitialize();
        }
    }
}

unsafe fn run_wasapi_loop(
    dev_id: Option<&str>,
    state: &SharedState,
    stop_event: &EventHandle,
    ready_tx: &std::sync::mpsc::SyncSender<Result<(), AudioError>>,
) -> Result<(), AudioError> {
    let enumerator: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
        .map_err(|e| map_hresult(e.code().0, "enumerator"))?;
    let device: IMMDevice = match dev_id {
        Some(id) => {
            let wide = HSTRING::from(id);
            unsafe { enumerator.GetDevice(&wide) }.map_err(|e| map_hresult(e.code().0, "GetDevice"))?
        }
        None => unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) }
            .map_err(|e| map_hresult(e.code().0, "GetDefaultAudioEndpoint"))?,
    };
    let audio_client: IAudioClient =
        unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(|e| map_hresult(e.code().0, "Activate(IAudioClient)"))?;

    let audio_event = EventHandle::new_auto_reset()?;

    // 1. Prefer 24 kHz mono PCM16 LE via AUTOCONVERTPCM + SRC_DEFAULT_QUALITY.
    let target = target_wfex();
    let convert_flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
        | AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
    let init_direct = unsafe {
        audio_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            convert_flags,
            BUFFER_DURATION_HNS,
            0,
            &target,
            None,
        )
    };
    let fmt = if init_direct.is_ok() {
        FormatDesc {
            sample_rate: SAMPLE_RATE,
            channels: 1,
            kind: SampleKind::I16,
            frame_bytes: 2,
        }
    } else if init_direct
        .as_ref()
        .err()
        .is_some_and(|e| e.code().0 == HR_E_ACCESSDENIED)
    {
        return Err(AudioError::AccessDenied);
    } else {
        // 2. Fallback: endpoint mix format + pure-Rust downmix & linear resampler.
        let pwfx = unsafe { audio_client.GetMixFormat() }.map_err(|e| map_hresult(e.code().0, "GetMixFormat"))?;
        let desc_res = describe_mix_format(pwfx);
        let fallback_init = unsafe {
            audio_client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                BUFFER_DURATION_HNS,
                0,
                pwfx,
                None,
            )
        };
        unsafe { CoTaskMemFree(Some(pwfx.cast())) };
        fallback_init.map_err(|e| map_hresult(e.code().0, "Initialize(fallback)"))?;
        desc_res?
    };

    unsafe { audio_client.SetEventHandle(audio_event.0) }.map_err(|e| map_hresult(e.code().0, "SetEventHandle"))?;
    let capture: IAudioCaptureClient =
        unsafe { audio_client.GetService() }.map_err(|e| map_hresult(e.code().0, "GetService(IAudioCaptureClient)"))?;
    unsafe { audio_client.Start() }.map_err(|e| map_hresult(e.code().0, "Start"))?;

    let _ = ready_tx.send(Ok(()));

    let mut chunker = PcmChunker::default();
    let handles = [stop_event.0, audio_event.0];

    while !state.stop.load(Ordering::SeqCst) {
        let waited = unsafe { WaitForMultipleObjects(&handles, false, WAIT_TIMEOUT_MS) };
        if waited == WAIT_OBJECT_0 || state.stop.load(Ordering::SeqCst) {
            break;
        }
        loop {
            let next_frames = match unsafe { capture.GetNextPacketSize() } {
                Ok(n) => n,
                Err(e) => {
                    let _ = unsafe { audio_client.Stop() };
                    return Err(map_hresult(e.code().0, "GetNextPacketSize"));
                }
            };
            if next_frames == 0 {
                break;
            }
            let mut data_ptr: *mut u8 = std::ptr::null_mut();
            let mut frames_read = 0u32;
            let mut flags = 0u32;
            if let Err(e) = unsafe { capture.GetBuffer(&mut data_ptr, &mut frames_read, &mut flags, None, None) } {
                let _ = unsafe { audio_client.Stop() };
                return Err(map_hresult(e.code().0, "GetBuffer"));
            }
            let byte_count = (frames_read as usize) * fmt.frame_bytes;
            let mono_i16 = if (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0 || data_ptr.is_null() {
                vec![0i16; frames_read as usize]
            } else {
                // SAFETY: GetBuffer guarantees `byte_count` readable bytes until ReleaseBuffer.
                let slice = unsafe { std::slice::from_raw_parts(data_ptr, byte_count) };
                match fmt.kind {
                    SampleKind::I16 => interleaved_i16_to_mono_i16(slice, fmt.channels),
                    SampleKind::I32 => interleaved_i32_to_mono_i16(slice, fmt.channels),
                    SampleKind::F32 => interleaved_f32_to_mono_i16(slice, fmt.channels),
                }
            };
            let _ = unsafe { capture.ReleaseBuffer(frames_read) };

            let pcm_24k = resample_mono_i16(&mono_i16, fmt.sample_rate, SAMPLE_RATE);
            if !pcm_24k.is_empty() {
                state.level_bits.store(rms_dbfs(&pcm_24k).to_bits(), Ordering::Relaxed);
                for chunk in chunker.push(&pcm_24k) {
                    push_chunk(state, chunk);
                }
            }
        }
    }

    let _ = unsafe { audio_client.Stop() };
    if let Some(tail) = chunker.flush() {
        push_chunk(state, tail);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hresult_mapping_gives_privacy_hint_on_access_denied() {
        assert_eq!(map_hresult(HR_E_ACCESSDENIED, "init"), AudioError::AccessDenied);
        assert!(
            AudioError::AccessDenied
                .to_string()
                .contains("ms-settings:privacy-microphone")
        );
        assert_eq!(map_hresult(HR_ERROR_NOT_FOUND, "default"), AudioError::NoDevice);
        assert!(matches!(
            map_hresult(HR_AUDCLNT_DEVICE_INVALIDATED, "packet"),
            AudioError::DeviceLost(_)
        ));
    }

    #[test]
    #[ignore = "opens real default microphone for 3 s; run ONLY after user approves"]
    fn real_mic_three_seconds_streams_frames_and_moves_meter() {
        let devices = list_input_devices().expect("list_input_devices");
        eprintln!("devices={}", devices.len());
        let mut cap = WasapiCapture::start(None).expect("start mic");
        let t0 = std::time::Instant::now();
        let mut chunks = 0usize;
        let mut bytes = 0usize;
        let mut min_db = 0.0f32;
        let mut max_db = SILENCE_DBFS;
        while t0.elapsed() < std::time::Duration::from_secs(3) {
            for c in cap.drain_chunks() {
                chunks += 1;
                bytes += c.len();
                let db = cap.level_dbfs();
                min_db = min_db.min(db);
                max_db = max_db.max(db);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        cap.stop();
        eprintln!(
            "chunks={chunks} bytes={bytes} min_db={min_db:.1} max_db={max_db:.1} dropped={}",
            cap.dropped_chunks()
        );
        assert!(chunks > 0, "expected audio frames within 3 s");
    }

    fn current_process_handles_and_mem() -> (u32, u64, usize) {
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
        let mut handles = 0u32;
        // SAFETY: queries the current process pseudo-handle.
        let _ = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut handles) };
        let pid = std::process::id();
        let out = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!("$p=Get-Process -Id {pid}; \"$($p.PrivateMemorySize64) $($p.Threads.Count)\""),
            ])
            .output()
            .ok();
        let (mut priv_b, mut threads) = (0u64, 0usize);
        if let Some(o) = out {
            let s = String::from_utf8_lossy(&o.stdout);
            let mut it = s.split_whitespace();
            priv_b = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            threads = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        }
        (handles, priv_b, threads)
    }

    #[test]
    #[ignore = "opens real default microphone 60 times (10 warm-up + 20 + 30); run ONLY after user approves"]
    fn real_mic_fifty_cycles_no_leak() {
        let mut samples = Vec::new();
        for cycle in 1..=60 {
            let mut cap = WasapiCapture::start(None).unwrap_or_else(|e| panic!("cycle {cycle}: {e}"));
            std::thread::sleep(std::time::Duration::from_millis(40));
            let _ = cap.drain_chunks();
            cap.stop();
            if matches!(cycle, 10 | 30 | 60) {
                let (h, m, t) = current_process_handles_and_mem();
                eprintln!("cycle={cycle} handles={h} priv_bytes={m} threads={t}");
                samples.push((cycle, h, m, t));
            }
        }
        let (_, h10, m10, t10) = samples[0];
        let (_, h30, m30, t30) = samples[1];
        let (_, h60, m60, t60) = samples[2];
        eprintln!(
            "summary 10->30->60: handles {h10}->{h30}->{h60} (10->60 delta {}), priv_bytes {m10}->{m30}->{m60} (10->60 delta {}), threads {t10}->{t30}->{t60} (10->60 delta {})",
            h60 as i64 - h10 as i64,
            m60 as i64 - m10 as i64,
            t60 as i64 - t10 as i64
        );
        assert!(h60 <= h10 + 4, "handle count grew after warm-up: {h10} -> {h60}");
        assert!(t60 <= t10, "thread count grew after warm-up: {t10} -> {t60}");
    }

    #[test]
    #[ignore = "3-2-1 beep countdown, records 7 s in RAM, runs local whisper:small (te + auto); run ONLY when user is ready"]
    fn real_mic_telugu_seven_seconds_in_memory() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        // 3-2-1 countdown with audible beeps (zero files written).
        for step in ["3", "2", "1"] {
            eprintln!("{step}...");
            let _ = Command::new("powershell")
                .args(["-NoProfile", "-Command", "[console]::Beep(660,150)"])
                .status();
            std::thread::sleep(std::time::Duration::from_millis(850));
        }
        eprintln!("Speak now (recording 7 seconds in RAM only)...");
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-Command", "[console]::Beep(1040,220)"])
            .status();

        let mut cap = WasapiCapture::start(None).expect("start mic");
        let start = std::time::Instant::now();
        let mut pcm = Vec::<u8>::with_capacity(SAMPLE_RATE as usize * 2 * 8);
        let mut chunks = 0usize;
        let mut max_db = SILENCE_DBFS;
        while start.elapsed() < std::time::Duration::from_secs(7) {
            for c in cap.drain_chunks() {
                chunks += 1;
                max_db = max_db.max(cap.level_dbfs());
                pcm.extend_from_slice(&c);
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        cap.stop();
        for c in cap.drain_chunks() {
            chunks += 1;
            pcm.extend_from_slice(&c);
        }
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-Command", "[console]::Beep(520,180)"])
            .status();
        eprintln!(
            "captured: chunks={chunks} bytes={} max_db={max_db:.1} (in RAM only, zero disk writes)",
            pcm.len()
        );
        assert!(!pcm.is_empty(), "no PCM captured");
        if max_db < -60.0 {
            eprintln!(
                "SILENCE DETECTED (max_db={max_db:.1} < -60.0 dBFS): skipping whisper:small so it does not hallucinate on silence. Check Windows Sound > Input volume / mute key and retry."
            );
            return;
        }

        let py = std::env::var("FREEFALL_PYTHON").unwrap_or_else(|_| r"D:\wf\.venv\Scripts\python.exe".into());
        let models = std::env::var("LOCALAPPDATA")
            .map(|l| format!(r"{l}\WindowsFall\models"))
            .expect("LOCALAPPDATA");
        let script = r#"
import os, sys, time
import numpy as np
import onnx_asr
import onnxruntime as ort
from pathlib import Path

pcm = sys.stdin.buffer.read()
wave = np.frombuffer(pcm[: len(pcm) // 2 * 2], np.int16).astype(np.float32) / 32768.0
at = np.arange(int(len(wave) * 16000 / 24000)) * 24000 / 16000
wave16 = np.interp(at, np.arange(len(wave)), wave).astype(np.float32)

opts = ort.SessionOptions()
opts.intra_op_num_threads = min(4, os.cpu_count() or 1)
opts.log_severity_level = 3
model_path = Path(os.environ["FREEFALL_MODELS_DIR"]) / "whisper-small-quantized"
asr = onnx_asr.load_model("whisper", str(model_path), quantization="quantized", sess_options=opts, providers=["CPUExecutionProvider"])

# Inspect auto-detected language token from Whisper decoder
inner = asr.asr
enc = inner._encode(wave16[None, :], np.array([len(wave16)], dtype=np.int64))
tok_id = int(inner._decoding(enc, np.repeat(inner._detect_lang_input, 1, axis=0), 3)[0, 1])
inv = {v: k for k, v in inner._tokens.items()}
detected = inv.get(tok_id, str(tok_id))

t0 = time.perf_counter()
txt_te = str(asr.recognize(wave16, sample_rate=16000, language="te")).strip()
ms_te = (time.perf_counter() - t0) * 1000
print(f"lang='te' | text={txt_te!r} | ms={ms_te:.1f}")

t1 = time.perf_counter()
txt_auto = str(asr.recognize(wave16, sample_rate=16000)).strip()
ms_auto = (time.perf_counter() - t1) * 1000
print(f"lang='auto' | detected={detected} | text={txt_auto!r} | ms={ms_auto:.1f}")
"#;
        let mut child = Command::new(py)
            .args(["-c", script])
            .env("FREEFALL_MODELS_DIR", &models)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn python whisper:small");
        child.stdin.take().unwrap().write_all(&pcm).expect("pipe pcm");
        let out = child.wait_with_output().expect("wait python");
        eprintln!("{}", String::from_utf8_lossy(&out.stdout).trim());
        if !out.status.success() {
            eprintln!("stderr: {}", String::from_utf8_lossy(&out.stderr).trim());
            panic!("whisper:small failed");
        }
    }
}
