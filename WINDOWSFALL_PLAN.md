# WindowsFall Audit & Implementation Plan

> **Disclaimer:** WindowsFall is an independent, unofficial Windows edition based on upstream [walidboulanouar/freefall](https://github.com/walidboulanouar/freefall) (MIT licensed). It is not official or endorsed by upstream. Original `LICENSE` (`Copyright (c) 2026 Freefall contributors`) is preserved verbatim; upstream is credited in the WindowsFall README, About box, and installer. WindowsFall never uses "Skydive" or OpenAI branding in its product name, logo, or listing.
>
> **Status:** Step 1 audit complete. **No feature code has been written yet.** Awaiting approval and answers to the open questions at the end.

---

## 0. Audit Scope & Verified Repo Notes

Files read for this audit (repo root: `d:\Windows Fall\freefall-main\freefall-main`):

- Docs & build: `README.md`, `clients/MONOREPO.md`, `clients/README.md`, `clients/windows/README.md`, `Makefile`, `LICENSE`, `pyproject.toml`, `clients/Cargo.toml`, `clients/deny.toml`, `clients/rustfmt.toml`, `.github/workflows/ci.yml`, `.github/workflows/release.yml`.
- Protocol: `protocol/README.md`, `protocol/freefall-protocol.v1.json`.
- Brain: `src/freefall/platforms.py`, `_win32.py`, `config.py`, `update.py`, `capture/displays_win.py`, `server/session.py`, `audio/{sources,stt,local_speech,voice,utterance,vad}.py`.
- Rust core & Windows client: `clients/core/src/{protocol,lines,media,runner,safety,session}.rs`, `clients/core/tests/spec.rs`, `clients/windows/Cargo.toml`, `clients/windows/src/{lib,main}.rs`, `clients/windows/src/bin/fixture.rs`, `clients/windows/src/win/{mod,ax,capture,input,jpeg,monitor,probe}.rs`, `clients/windows/tests/{brain_platform,e2e_windows}.rs`, `clients/windows/packaging/{build-msi.ps1,Freefall.wxs,freefall-brain.cmd}`, `clients/linux/Cargo.toml`.
- macOS Swift app: all 17 files in `app/Sources/FreefallApp/`, all files in `app/Sources/FreefallClient/` (including `UI/`), and supporting files in `app/Sources/FreefallCore/`.

### Notable upstream details discovered during audit

1. **Double-nested checkout, no `.git`:** `d:\Windows Fall\freefall-main\freefall-main` is an extracted zip snapshot, not a git clone. `git`, `rustup`/`cargo`, `cargo-deny`, `uv`, `wix`, and `make` are not currently installed/on `PATH`. Installed: Windows 11 Home (10.0.26300, x64), VS Community 2022 (`VC.Tools.x86.x64`), Windows SDK `10.0.26100.0`, `.NET SDK 9.0.321`, Python `3.12.10`, Node/npm, `winget`.
2. **`LICENSE` copyright line:** reads `Copyright (c) 2026 Freefall contributors` (not `walidboulanouar`). `walidboulanouar` appears in `README.md`, `.github/CODEOWNERS`, `docs/llms.txt`, `docs/robots.txt`, and `src/freefall/update.py:45`.
3. **App notes gap on macOS too:** `session.create.app_notes` exists in `protocol/freefall-protocol.v1.json:134,150` and `src/freefall/config.py`, but is **not** wired in `FreefallApp` / `FreefallClient` / `FreefallCore` either.
4. **Shared `EVENT_TAG`:** both `src/freefall/_win32.py:14` and `clients/core/src/safety.rs:9` use `0x05C7_D1FE`.
5. **`clients/windows/src/win/` has never run on real Windows** per `clients/windows/README.md:92-101`. Any item marked `partial` below that relies on `src/win/` is *built and type-checked only*, not runtime-verified.
6. **Workspace coupling:** `clients/Cargo.toml:8` includes `["core", "windows", "linux"]`. Core changes must keep `freefall-linux` building and preserve `clients/deny.toml` (`zbus` ignores, `IJG` license).
7. **macOS-only assumptions inside `src/freefall/`:**
   - `server/session.py:65,349,919` uses `"Mac"` wording in prompts/errors (cosmetic, leave unless needed).
   - `server/session.py:681` appends `BACKGROUND_HINT` only when `resolve_platform(self.platform) == "macos"`.
   - `audio/local_speech.py:173-175` resolves `models_root()` to `~/.freefall/models` on non-macOS (overrideable via `FREEFALL_MODELS_DIR` so WindowsFall can pass `%LOCALAPPDATA%\WindowsFall\models` without modifying `src/freefall/`).
   - `update.py:45` already supports `windows-x64` (`ASSET_KEYS["windows-x64"]` with `name`, `sha256`, `size`, `publisher`), but `FEED_REPO = "walidboulanouar/freefall"` — WindowsFall must not auto-pull upstream releases.
8. **Protocol features in macOS `ClientSession.swift` missing from `clients/core`:**
   - Capabilities: `live`, `voice.out`, `draw`, `draw.visible`.
   - `SessionCreate`: `capture` (`"screen"|"app"`), `confirmations`, `drive_consent` sent unconditionally on macOS vs only in Drive mode in Rust.
   - `SessionCreated`: `voice_local`.
   - `ClientState`: `ax_focus`, automatic 0.5 s throttled publishing (50 pt pointer dedup, skipped while busy).
   - `InputTextAppend`: `replay`.
   - `AxElement`: `help`, `ancestor`, `dialog`; `AxResult`: `windows`.
   - `Commands`: batch-level `frame_seq` inheritance; `FrameHistory` `stale_target` check (1500 ms / 48 px); `safety.started`, `safety.finished`, `clock.report` decoding.
   - `TaskUpdated`: `notes`, `origin`.
   - Events: `input.audio.end` (with `pointer`), `live.start`, `live.stop`, `live.state`, `live.transcript`, `live.activity`, `memory.set`, `answer.insert`, `task.activate`, `task.dismiss`, `task.finish`, `draw.event`, `ink.draw`.
   - Commands: `copy X Y W H` (clipboard PNG), `open "App"` execution (currently stubbed outside dry-run), all 15 draw shapes + `clear`.
   - `InputArbiter`: `PointerTolerance` (`sensitive` / `standard` / `assistive` with 48 pt `minTravel`), `flagsChanged`, `mouseDrag`.
   - `ax.query` without target (frontmost non-own app on macOS vs empty on Rust).
   - `blankFrames` gray heartbeat mode for self-test.
   - Confirmations: countdown timer (capped at `min(countdown_s, confirmCountdown)`, default 3 s, max 10 s), hover-pause, timeout = deny.
   - Conversely, `clients/core` sends `platform` (`"windows"`), which macOS omits (brain assumes macOS).

---

## 1. Feature-Parity Table (macOS vs WindowsFall)

Status legend:
- **done** — implemented and tested (note: *none* of the `src/win/` code has run on real Windows yet, so real-Win32 features are at best **partial** until M1 passes).
- **partial** — core logic or Win32 backend exists, with listed gaps or unverified on real Windows.
- **missing** — not yet built on Windows.

| Feature | macOS reference | Windows status | Exact Windows API / Approach |
|---|---|---|---|
| **Menu-bar popover / tray shell** | `FreefallApp/main.swift`, `PopoverView.swift` (`NSStatusItem`, `NSPopover`, 360 pt wide, ask box, live toggle, mode switch, answer card, running task timeline, recent 3, Stop/Settings/Quit, right-click menu, notch fallback floating panel `⇧⌘Space`, live title `"Screen → OpenAI"`) | **missing** | `Shell_NotifyIconW` tray icon + context menu (`TrackPopupMenuEx`), dynamic tooltip (Windows tray icons have no menu-bar text label; tooltip + small optional status badge/icon dot replaces title text). Frameless Direct2D/DirectWrite popup window anchored near taskbar tray (`SHAppBarMessage(ABM_GETTASKBARPOS)` / `SystemParametersInfoW(SPI_GETWORKAREA)`). Floating centered command box on open hotkey (`RegisterHotKey` for `Ctrl+Shift+Space` or `Win+Shift+Space` avoiding clashes). |
| **Onboarding with permissions** | `OnboardingView.swift`, `OnboardingArt.swift`, `OnboardingStyle.swift`, `FreefallCore/Onboarding.swift` (7 steps: Welcome, Model, What is sent [GATE 1], Permissions [GATE 2], Voice, Modes, First try with animated `PracticeStage` + live dry-run + login/memory toggles, 720×700) | **missing** | Native Win32/D2D window (720×700 DIP scaled per-monitor DPI v2) implementing the same 7-step state machine in OS-neutral Rust (`clients/core` or `clients/windows`). **Windows permissions adaptation:** Windows has no macOS-style Screen Recording or Accessibility prompts for non-elevated desktop apps. Show live status rows for: (1) **Microphone** (`Windows.Devices.Enumeration` / `ms-settings:privacy-microphone`, test capture capability), (2) **Windows Security / Elevated windows notice** (no toggle; explains UIPI & Esc-twice limit + optional "Check integrity level" via `OpenProcessToken` / `TokenIntegrityLevel`), (3) **Screen capture capability check** (`GraphicsCaptureSession::IsSupported()`). Keep Gate 1 ("What is sent" consent) mandatory before any frame/audio leaves. |
| **Model picker & key entry** | `SettingsView.swift`, `ChatGPTPlanOption.swift`, `FreefallCore/{ModelChoice,ChatGPTPlan,BrainLaunch}.swift` (8 providers incl. `OpenRouter`, `OpenAI`, `Anthropic`, `Gemini`, `DeepSeek`, `Local`/Ollama, `ChatGPT plan` via Codex CLI, `Demo`; `ModelOffer` banner; `KeychainDraft`) | **missing** | OS-neutral `ModelChoice` & provider catalog in `clients/core` (reusing exact provider prefixes & env var names). Native Win32 `EDIT` control with `ES_PASSWORD` for key entry (gets IME, paste, UIA `IsPassword`, no plaintext echo). Persist keys in Credential Manager (`WindowsFall/<ENV_NAME>`). Codex CLI discovery on Windows (`codex.cmd`/`codex.exe` via `PATH` + `%APPDATA%\npm`, `%LOCALAPPDATA%` checks; ACL check replaces POSIX mode bits). |
| **Modes: dry-run, background, guide** | `ClientSession.swift`, `Components.swift`, `BrainLaunch.swift` (`dry-run`, `background` default in app, `guide` never acts) | **partial** | Decision logic & mode gate in `clients/core/src/safety.rs`, `session.rs`; UIA patterns + `PostMessageW` in `clients/windows/src/win/{ax,input}.rs`. **Unverified on real Windows.** Gaps: GUI mode switcher, default app mode (`background` vs CLI default `dry-run`), `open "App"` execution (`ShellExecuteExW` / `FindWindowW`), `copy X Y W H` clipboard PNG (`OpenClipboard`/`SetClipboardData` DIB/PNG), `ax_focus` in `client.state`, `BACKGROUND_HINT` for Windows, `FrameHistory` `stale_target`. |
| **Mode: drive** | `ClientSession.swift`, `Executor.swift` (uses real mouse/keyboard, requires Settings consent, takeover interrupts & releases held keys) | **partial** | `SendInput` with `EVENT_TAG`, modifier guard, `require_on_target`, `Plan::Held`, `release_all` already exist in `clients/windows/src/keys.rs` & `win/input.rs` (**unverified on real Windows**). **Refused** in `clients/core/src/runner.rs:63-65` until consent UI exists and `e2e_windows.rs::drive_holds_are_tracked_released_and_kept_on_the_target` passes on real Windows. |
| **Confirmations (risky actions)** | `ConfirmPill` (`BuddyViews.swift:196-246`, countdown ring, hover pauses, Cancel/Now, Esc/Return, timeout = deny) | **missing** | `clients/core/src/session.rs:306-316` only supports instant `ConfirmPolicy::Deny`/`Approve` (no timer or UI). Add OS-neutral countdown state machine in `clients/core`; render capsule pill in overlay window (`WS_EX_NOACTIVATE` toggled to allow click/Return/Esc while hovered/active). |
| **Companion cursor & flight animation** | `UI/{BuddyModel,BuddyViews,Flight,Overlay,Theme}.swift` (Drop shape, 8 states, 60 Hz spring follow, Bezier arc flight + 12-dot trail + click ripple, idle breath, listening rings, thinking shimmer, done burst, error shake, speech bubble, label pill, legacy `ink.draw`, Reduce Motion) | **missing** | One layered click-through topmost HWND per `HMONITOR` (`WS_EX_LAYERED \| WS_EX_TRANSPARENT \| WS_EX_TOPMOST \| WS_EX_TOOLWINDOW \| WS_EX_NOACTIVATE`), rendered at 60 Hz via **Direct2D + DirectWrite + DirectComposition** (premultiplied alpha). Honor `SPI_GETCLIENTAREAANIMATION` (Reduce Motion) and high-contrast (`SPI_GETHIGHCONTRAST`). `SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)` hides overlay from own capture. Dynamic hit-test (`WM_NCHITTEST` / `WS_EX_TRANSPARENT` toggle at 60 Hz only when pointer enters `pillRect`). |
| **Draw overlay (`draw`, `draw.visible`, `draw.event`)** | `UI/{DrawLayer,DrawOverlay}.swift`, `FreefallCore/{Draw,DrawGeometry}.swift` (15 shapes + `clear`, `@id`, `keep`, `color`, `icon`, `width`, `speed`, `straight`, limits 24/8, hit-test click-through interior + close button + right-click menu, single-Esc clear, secure-field exclusion, 8 Hz window/element tracking, `AnswerCard` markdown + Copy + strip links, `draw.event`, `draw`/`draw.visible` caps) | **missing** | Marked `TODO(draw)` in `clients/core/src/{protocol,lines}.rs` and `protocol/freefall-protocol.v1.json`. Port `Draw` parser, geometry, hit-test, limits, and `draw.event` state machine as OS-neutral Rust in `clients/core`. Render on a second per-monitor DirectComposition + Direct2D + DirectWrite HWND (`HWND_TOPMOST`, ordered below companion). `WDA_EXCLUDEFROMCAPTURE` toggled live when user changes `drawingsVisible` (replaces `SCStream.updateContentFilter`). Secure-field rect check via existing `WinAx` (`UIA_IsPasswordPropertyId`, rects only, never values). Window tracking via `DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)` at 8 Hz. Replace SF Symbols `icon=` with small geometric/Segoe Fluent Icons glyph subset or omit gracefully. |
| **Push-to-talk hotkey** | `Shortcuts.swift`, `main.swift` (Carbon `RegisterEventHotKey`, press+release, default `⌃Space` with `⌃⇧Space` multi-layout fallback, `ShortcutRecorder`, conflict checks) | **missing** | **Win32 catch:** `RegisterHotKey` (`WM_HOTKEY`) emits **key-down only — no key-up!** For hold-to-talk, detect both down and up inside the existing `WH_KEYBOARD_LL` thread (`clients/windows/src/win/monitor.rs`) — matching configured VK + modifiers — while forwarding events unchanged (`CallNextHookEx`). Default: `Ctrl+Space` (check `GetKeyboardLayoutList` + Windows input-language hotkey registry `HKCU\Keyboard Layout\Toggle` for conflicts; fallback `Ctrl+Shift+Space`). Stop shortcut optional. Open command box (`Ctrl+Shift+Space` or `Win+Shift+Space` via `RegisterHotKey`). |
| **Esc-twice stop (+ single-Esc clear & takeover)** | `InputTap.swift`, `FreefallCore/Safety.swift` (`CGEventTap`, 1.0 s window, `EVENT_TAG` ignore, single-Esc clears drawings/stops TTS, `PointerTolerance`: sensitive/standard/assistive) | **partial** | `WH_KEYBOARD_LL` + `WH_MOUSE_LL`, `EVENT_TAG` filtering, `KillSwitch` (1.0 s), fail-safe `hooks_lost`, and basic `InputArbiter` exist in `clients/windows/src/hooks.rs`, `win/monitor.rs`, `clients/core/src/safety.rs` (**unverified on real Windows**). Gaps: single-Esc callback (clear draw + stop TTS), `PointerTolerance` (`assistive` 48 px `minTravel`), `flagsChanged`/mouse-drag parity, GUI polling loop (currently only runs in `runner.rs`). Known OS gap: hooks cannot see input sent to elevated (admin) windows (UIPI). |
| **Audio capture (mic -> brain) & Live mode** | `Audio.swift`, `LiveSupport.swift`, `ClientSession.swift` (`AVAudioEngine`, 24 kHz mono PCM16 LE, 40 ms chunks, binary `kind=2`, `input.audio.end` w/ pointer, `live.start`/`live.stop`, Live transcripts/activity, device picker, level meter) | **missing** | **WASAPI** (`IMMDeviceEnumerator`, `IAudioClient`, `IAudioCaptureClient`) in shared mode with `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM \| AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY` (requests 24 kHz mono PCM16 directly from Windows audio engine, with a pure-Rust linear resampler fallback if a driver rejects 24 kHz). Pure-Rust 40 ms `PCMChunker` (1,920 bytes) + RMS dBFS meter in `clients/core`. Enumerate capture endpoints via `IMMDeviceEnumerator::EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)`. Gate on `ms-settings:privacy-microphone` if access denied (`E_ACCESSDENIED`). |
| **Spoken replies & `voice_out` playback** | `Speech.swift`, `LiveSupport.swift` (opt-in off by default; `AVSpeechSynthesizer` local TTS; optional OpenAI `gpt-4o-mini-tts` streamed 24 kHz PCM; `VoicePlayer` for `kind=3` frames; stop on PTT/Esc/double-Esc/barge-in) | **missing** | Local TTS via WinRT `Windows::Media::SpeechSynthesis::SpeechSynthesizer` (built into Win10/11, zero extra deps; fallback SAPI `ISpVoice` if needed for classic voices). Playback of `voice_out` (kind `3`) and optional OpenAI PCM TTS via **WASAPI render** (`IAudioRenderClient`, 24 kHz mono PCM16 LE) with instant `flush()` (`IAudioClient::Stop` + `Reset` + `Start`) on barge-in, `live.stop`, PTT down, and Esc. |
| **Local Whisper / on-device speech** | `SettingsView.swift`, `SpeechModel.swift`, `src/freefall/audio/{stt,local_speech}.py` (`whisper-local` loopback server; ONNX catalog `parakeet:v3`, `canary:180m-flash`, `whisper:small`, `whisper:turbo`; `freefall speech-model install`) | **partial** | Brain code already runs cross-platform on Python 3.12/3.13! Gaps: (1) Windows client UI (Settings > Voice) to pick `whisper-local` or install/manage/remove ONNX models via bundled brain subprocess (`python -I -B -m freefall.cli speech-model ...`); (2) set `FREEFALL_MODELS_DIR=%LOCALAPPDATA%\WindowsFall\models` (since `local_speech.py:175` defaults to `~/.freefall/models`); (3) add `local-stt` extra wheels to MSI only if user opts into larger installer (otherwise document optional download/separate runtime); (4) `onnxruntime==1.23.2` availability on Windows ARM64 needs checking before promising ARM64 local STT. |
| **History** | `HistoryView.swift`, `HistoryStore` (780×520 split view, search, Today/Yesterday/Earlier, 6-clock stacked bar chart + wait hatch, Replay in Dry-run, Copy log, JSON capped at 200) | **missing** | Store JSON at `%LOCALAPPDATA%\WindowsFall\history.json` (atomic write-temp + `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`). Native D2D/DWrite window (780×520 DIP) implementing sidebar list, search box, 6-clock stacked bar chart, Copy log (`OpenClipboard`/`SetClipboardData`), and Replay in Dry-run (`input.text.append` with `replay: true`). |
| **Task book & Memory** | `TaskBook` inside `AppState.swift:52-93` (`run = session/task` keying); `FreefallCore/Memory.swift` (`memory.json`, 12 tasks / 12 prefs / secret filter / `memory.set`) | **missing** | Port both `TaskBook` and `Memory` as pure OS-neutral Rust modules in `clients/core` (unit-testable on any OS). Store `memory.json` at `%LOCALAPPDATA%\WindowsFall\memory.json` with restrictive per-user NTFS DACL (SID = current user only) replacing POSIX `0600`/`0700`. |
| **Share view & disclosure consent** | `ShareView.swift`, `FreefallCore/Disclosure.swift` (Gate 1 before any frame/audio leaves, company recipient diffing, `480×250` standalone window, Whole screen vs Private mode picker, `disclosureRecipients` migration) | **partial** | CLI text disclosure exists in `clients/windows/src/lib.rs:39-51` (`disclosure()`). Missing: `Disclosure.Consent` recipient-tracking logic in `clients/core`, standalone `480×250` D2D window, blocking frames/audio until consent accepted, and Private-mode running-app picker (`winlist` enumeration). |
| **Settings** | `SettingsView.swift`, `ShortcutRecorder.swift`, `SpeechModel.swift` (7 tabs: General, Voice, Models, Safety, Shortcuts, Privacy, About; 700×520 grouped UI, `CanopySwitch`, dark/light) | **missing** | Config persisted at `%LOCALAPPDATA%\WindowsFall\settings.json` (atomic write; **never** stores API keys). Native D2D/DWrite window (700×520 DIP) with the same 7 tabs + `About` crediting upstream `walidboulanouar/freefall` (MIT, unofficial fork). |
| **Update controller** | `UpdateController.swift`, `FreefallCore/{UpdateCheck,UpdateInstall}.swift`, `src/freefall/update.py` (opt-in only, daily notify-only, Ed25519 signed manifest, SHA-256, `msi` verify + Authenticode check, rollback after 2 bad brain starts) | **missing** | `src/freefall/update.py` already defines `windows-x64`! **Wait:** `FEED_REPO` currently points to `walidboulanouar/freefall` and `update_keys.json` has upstream keys — disable by default / point to WindowsFall fork repo + own Ed25519 public key before enabling. Verify MSI Authenticode signature via `WinVerifyTrust` (checking publisher matches manifest), stage in `%LOCALAPPDATA%\WindowsFall\updates\`, invoke `msiexec /i <msi>` cleanly with user confirmation (and no silent admin install). Track launch health in `%LOCALAPPDATA%\WindowsFall\update-state.json`. |
| **Keychain / Secure key storage** | `KeychainWrite.swift`, `KeychainDraft.swift` (service `"ai.freefall.app"`, accounts = env var names, `kSecAttrAccessibleWhenUnlocked`, env-only pass to owned brain, `FREEFALL_APP_KEYS`, redaction) | **missing** | **Windows Credential Manager** (`CredWriteW`, `CredReadW`, `CredDeleteW`, `CredEnumerateW` with `CRED_TYPE_GENERIC` and `CRED_PERSIST_LOCAL_MACHINE`), target prefix **`WindowsFall/<ENV_NAME>`** (e.g. `WindowsFall/OPENAI_API_KEY`). Check existence without exposing values in logs/UI/files/env dumps. Pass only to owned loopback brain child process environment + `FREEFALL_APP_KEYS` (sorted names only) + `FREEFALL_EXIT_WITH_APP=1` + `PYTHONUNBUFFERED=1`. |
| **Launch at login** | `Companion.swift` (`SMAppService.mainApp`, off by default, state read from OS, not duplicated in settings) | **missing** | Per-user registry run key `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value `"WindowsFall"` -> `"\"<exe>\" --background"`, read live from registry (`RegGetValueW` / `RegSetValueExW` / `RegDeleteValueW`) as single source of truth (no admin needed, works for MSI/Win32 apps without MSIX). |
| **Brain process lifecycle** | `BrainProcess.swift`, `BrainLaunch.swift` (bundled Python `-I -B -u` / venv / `uv`, loopback probe, stdin-pipe exit-with-app, 25 s startup poll, redacted `brain.log` mode `0600`, 3 s SIGTERM -> SIGKILL) | **partial** | `clients/windows/packaging/freefall-brain.cmd` exists for manual launch, **never automated by client**. Add `BrainProcess` in Rust: bundled `<install>\brain\python\python.exe -I -B -u -m freefall.cli serve ...` (plus dev `.venv\Scripts\python.exe`), `CREATE_NO_WINDOW`, **Windows Job Object** (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) + stdin pipe so brain dies immediately if GUI crashes, log to `%LOCALAPPDATA%\WindowsFall\logs\brain.log` with user-only NTFS DACL and `redact()`, TCP loopback probe (`127.0.0.1:8765`), never send keys to external/remote brains. |
| **Capture (full-screen & Private mode)** | `Capture.swift`, `FrameGate.swift`, `OwnWindows.swift` (4 fps, 1280 max edge, JPEG 0.7, 256×160 luma `FrameGate`, 1 s heartbeat, own-window exclusion, pixel mask + double-check) | **partial** | `Windows.Graphics.Capture` (monitor + per-window composite on black), D3D11 staging readback, WIC JPEG `0.7`, max width `1920`, `winlist` paint order + Store-app `ApplicationFrameHost` re-attribution exist in `clients/windows/src/win/capture.rs`, `jpeg.rs`, `probe.rs`, `frame.rs`, `winlist.rs` (**unverified on real Windows**). Gaps: no `FrameGate` change-rect/heartbeat yet, no own-window exclusion registry (`OwnWindows`), `max_width` is `1920` vs macOS `1280` (check latency/cost trade-off), no `D3D_DRIVER_TYPE_WARP` fallback on headless/VM GPUs without hardware D3D11, no `IsCursorCaptureEnabled` check, `win/capture.rs` `monitors` list cached at startup (needs refresh on `WM_DISPLAYCHANGE`). |
| **Accessibility (`ax.query` / `ax.elements`)** | `AX.swift`, `Elements.swift`, `FrameGate.swift` (password exclusion, `help`/`ancestor`/`dialog`, `ax_focus`, `windows` rects) | **partial** | `WinAx` (`IUIAutomation`, single subtree cache request, `IsPassword` never read or acted on, patterns: Invoke/Toggle/Select/Expand/LegacyIAccessible/Value/SetFocus) exists in `clients/windows/src/win/ax.rs` & `uia.rs` (**unverified on real Windows**). Gaps: `help`/`ancestor`/`dialog` metadata, `ax_focus` in `client.state`, `windows` rects in `ax.result`, non-target frontmost `ax.query` fallback (when not Private mode). |
| **Installer (MSI)** | `scripts/build_dmg.sh` + `check_dmg.sh` (DMG + bundled brain + smoke check) | **partial** | `clients/windows/packaging/{build-msi.ps1,Freefall.wxs,freefall-brain.cmd}` exist (**never built/installed on real Windows**). Gaps: still named `Freefall`, needs new `UpgradeCode` GUID, app icon (`.ico`), Start Menu shortcut, Desktop optional checkbox, GUI subsystem (`windows_subsystem = "windows"` or separate CLI/GUI handling), `brain/` optional `local-stt`, `README`/upstream credit/license notice, ARM64 support, smoke-test install script. |
| **Self-test & screenshot harness** | `SelfTest.swift` (`--self-test DIR`), `Shots.swift` (`--shot ...`) | **missing** | Add `--self-test DIR` and `--shot <view>` CLI flags to `windowsfall.exe` with isolated temp config dir and no Credential Manager writes, so UI and brain boot can be verified automatically on Windows CI/PC. |

---

## 2. Audio Specification (Exact Wire Contract)

### What macOS captures & sends
From `app/Sources/FreefallClient/Audio.swift`, `FreefallCore/MediaFrame.swift`, `ClientSession.swift`, `LiveSupport.swift`, and `AppState.swift`:
1. **Format:** **PCM16 signed integer, little-endian, 24,000 Hz, 1 channel (mono)**, converted from mic hardware format via `AVAudioConverter`.
2. **Chunking:** `PCMChunker(chunkMs: 40, sampleRate: 24_000)` -> **960 samples = 1,920 bytes per WebSocket binary frame**. On PTT release (`MicStreamer.stop()`), any trailing partial chunk is flushed before sending `input.audio.end`.
3. **Binary frame header** (13 bytes, big-endian `struct.pack(">BdI", kind, ts, seq)` — matches `protocol/freefall-protocol.v1.json:12-23` and `clients/core/src/media.rs:1-35`):
   - Byte `0`: `kind: u8` — `1` = `screen_frame` (JPEG, client→brain), **`2` = `audio_in` (PCM16 24 kHz mono LE, client→brain)**, **`3` = `voice_out` (PCM16 24 kHz mono LE, brain→client)**.
   - Bytes `1..9`: `ts: f64` (big-endian IEEE-754, monotonic session seconds, finite and `>= 0`).
   - Bytes `9..13`: `seq: u32` (big-endian, incrementing sequence number).
   - Bytes `13..`: raw little-endian PCM16 samples (even byte length required).
4. **Control events:**
   - **Push-to-talk end:** `{"type":"input.audio.end","id":"...","session":"...","ts":...,"data":{"pointer":{"x":<rounded>,"y":<rounded>}}}` — pointer is global physical pixels at key release (Wait: check `protocol/freefall-protocol.v1.json:123-127`! **Important discrepancy caught during audit:** `protocol/freefall-protocol.v1.json:123-127` currently defines `input.audio.end` with `"$ref": "#/$defs/Empty"` (`additionalProperties: false`, `properties: {}`), whereas `ClientSession.swift:382-385` and `src/freefall/server/session.py:504` both send/read `d.get("pointer")`! Flagged as a verification item in Section 6/M4 before touching protocol tests!).
   - **Live start:** `live.start` with `{"provider": <string|null>, "speak": <bool>}` (only `true` enables `voice_out` audio; default `false`). While Live is on, send `kind=2` chunks continuously with **no** `input.audio.end`.
   - **Live stop:** `live.stop` with `{}` and immediately flush audio playback.
5. **Voice playback & barge-in:**
   - Play incoming binary `kind=3` frames (24 kHz mono PCM16 LE) **only** when `speakLive == true && !stopped`.
   - Flush playback queue immediately on: `live.activity` with `interrupted == true`, `live.state` with `on == false`, `live.stop`, `speakLive` toggled off, `double-Esc` (`halt(escape)`).
   - Stop local/OpenAI TTS on: PTT hotkey press, single Esc, double Esc.

### What the Python brain (`src/freefall/audio/` & `server/session.py`) expects
- `session.py:354-377`: unpacks `>BdI`, rejects odd-byte payloads (`invalid PCM16`).
  - If Live is active: passes payload straight to `self.live.feed_audio(payload)`.
  - Otherwise (PTT): appends to `self.audio`, capping at **`24000 * 2 * 120` bytes (120 seconds, `MAX_TALK_S`)**. Past 120 s it clears the buffer, sets `audio_overflow = True`, drops remaining frames, and emits `error` (`code: "audio"`) on `input.audio.end`.
- `session.py:422-438`: on `input.audio.end`, calls `heard_speech(pcm, 24000)` (`utterance.py:29-31`: requires at least one 30 ms window `> -55.0 dBFS` — pure silence is never sent to any STT). Then calls `make_stt(...).transcribe(pcm, 24000)`:
  - `OpenAITranscription` / `DeepSeekTranscription` / `GeminiTranscription`: wraps as 24 kHz mono 16-bit WAV. (`DeepSeek` also caps at 120 s.)
  - `LocalWhisper` (`stt.py:252`): resamples 24 kHz → **16 kHz** internally, sends only to literal `127.0.0.1`/`::1`, no redirects, no proxies, no key.
  - `LocalTranscription` (`local_speech.py:330-332`): resamples 24 kHz → **16 kHz** internally via `numpy.interp`, runs ONNX Runtime on CPU.
  - Then `clean_transcript` strips `[BLANK_AUDIO]`, `(cough)`, etc.; `is_stop` detects whole-utterance stop words (`"stop"`, `"cancel"`, etc.) and halts instead of planning.
- `session.py:495-501`: returns `error` `audio_busy` if still transcribing previous utterance, `audio_empty` if no PCM bytes arrived (short tap).
- `session.py:917-926`: refuses `live.start` (non-fake) when `voice_stays_local(cfg)` is true.

### Exactly what WindowsFall must send
- Binary WebSocket frames encoded with existing `freefall_client_core::media::encode(MediaKind::AudioIn, ts, seq, pcm_bytes)` — **24 kHz, 1 channel (mono), signed 16-bit little-endian PCM**, chunked to **40 ms (1,920 bytes)**, flushing tail chunk on PTT release.
- JSON `input.audio.end` on PTT release (`{}` if strictly matching v1 schema, or `{"pointer": {"x": ..., "y": ...}}` after verifying/reconciling `protocol/freefall-protocol.v1.json` with upstream — see Open Question #4).
- JSON `live.start` (`{"provider": ..., "speak": <bool>}`) / `live.stop` (`{}`), and continuous `kind=2` chunks while Live is active.
- Never start the microphone outside active PTT hold or Live mode. Never send audio before Gate 1 disclosure consent covers the STT/Live recipient.
- Optional metering: RMS dBFS mapped `-50..0 dBFS -> 0..1`, smoothed 40 ms attack / 180 ms release for the companion listening rings.

---

## 3. GUI Stack Comparison & Recommendation

### Comparison Matrix

| Criterion | (a) Tauri 2 + Web UI (over Rust core) | **(b) Native Rust: `windows-rs` / Win32 + Direct2D / DirectWrite / DirectComposition** | (c) C# WinUI 3 + Rust core via FFI |
|---|---|---|---|
| **Transparent click-through always-on-top overlay** | **Poor / fragile.** WebView2 spawns multi-process Chromium windows (`Chrome_WidgetWin_1`). Per-pixel click-through + 60 Hz toggling for pill/card/stroke-band (while box interior stays click-through) fights Chromium compositor and adds input latency & ~150–300 MB RAM overhead. | **Best.** Single-process `WS_EX_LAYERED \| WS_EX_TRANSPARENT \| WS_EX_TOPMOST \| WS_EX_TOOLWINDOW \| WS_EX_NOACTIVATE` HWND backed by DirectComposition + Direct2D premultiplied alpha swap chain. Hardware-accelerated 60 Hz flight, trail, ink, ripples; deterministic hit-test toggling. | **Poor without dropping to Win32.** WinUI 3 `Window` does not natively support transparent click-through layered windows (`WS_EX_LAYERED` + `WS_EX_TRANSPARENT` breaks XAML composition); you still have to build the overlay in Win32/D2D/DComp anyway. |
| **Per-monitor DPI v2** | Good on panels; mixed-DPI WebView2 overlay transitions can briefly rescale/blur. | **Best.** Process already calls `SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)` (`win/mod.rs:24`). Handle `WM_DPICHANGED` directly; DIPs map cleanly to physical pixels (`dpi / 96.0`). | Good on XAML panels; Win32 interop overlay still needs manual DPI math across the FFI boundary. |
| **Multi-monitor** | One WebView2 instance per monitor multiplies memory (~50–100 MB each) and startup lag. | **Best.** One lightweight DComp/D2D overlay HWND per `HMONITOR` (matches macOS `OverlayPanel`/`DrawPanel` per display); rebuilt on `WM_DISPLAYCHANGE`. Negative origins (monitors left/above primary) handled directly in virtual-screen pixels. | Same dual-stack problem as above for per-monitor overlays. |
| **Excluding own overlay from capture** | **Risky.** `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` on top-level Tauri HWND can fail or lag across WebView2's child compositor HWNDs; hard to keep popover hidden while toggling `draw.visible`. | **Best.** Direct 1-line `SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)` per owned HWND (Win10 2004+, so works on Win10 21H2+ and Win11). Popover/settings/companion stay excluded while the separate `DrawPanel` HWNDs toggle `WDA_EXCLUDEFROMCAPTURE` / `WDA_NONE` instantaneously. | Works on Win32 overlay HWNDs, but WinUI 3 main windows require HWND extraction and still duplicate capture-state tracking across C#/Rust. |
| **Dependency policy (exact pins, checksums, `--locked`, `cargo-deny`)** | **Worst fit.** Adds Tauri/wry/tao/webview2-com/tokio + massive transitive crate tree **plus** a separate JS/npm toolchain & lockfile outside `cargo-deny`. Risk of unmaintained/advisory hits in `deny.toml`. | **Best fit.** **Zero new crates required** — `windows = "=0.62.2"` is already pinned and audited in `clients/windows/Cargo.toml`! Just add official Microsoft feature flags (`Direct2D`, `DirectWrite`, `DirectComposition`, `Shell`, `Media_Audio`, `Security_Credentials`, `System_Registry`, `Media_SpeechSynthesis`, etc.). Trivial `--locked` and `cargo-deny` compliance. | **Mixed.** Rust stays small, but adds .NET 8/9 + Windows App SDK NuGet packages, separate lockfile/audit flow, and C ABI FFI safety surface (panics, lifetimes, marshalling). |
| **Binary size & RAM** | ~10–15 MB exe + external/evergreen WebView2 Runtime (150+ MB disk when bundled); ~150–300 MB RAM idle with overlay windows. | **~3–6 MB single native `.exe`** (`lto = true`, `strip = true`), zero external UI runtime; ~15–35 MB RAM idle. (Plus the bundled Python brain, same for all 3 options.) | ~100–150 MB extra if self-contained Windows App SDK (or requires separate runtime install); two runtimes in RAM (.NET + Rust + Python brain). |
| **Installer story (WiX 5 MSI)** | Needs WebView2 bootstrapper check (not guaranteed on stripped/LTSC Win10 21H2), extra files, higher SmartScreen/AV scrutiny on embedded WebView/node-built assets. | **Best.** Drops straight into the existing `build-msi.ps1` + WiX 5 `Freefall.wxs` (renamed to `WindowsFall.wxs`): one `bin\windowsfall.exe` + `brain\`. Zero runtime prerequisites on Win10 21H2+ and Win11. | Complex: bundle/chain Windows App SDK runtime + native Rust DLL + C# host + Python brain; larger MSI and harder path-remap / leak-scan checks. |
| **Reuse of macOS UI design** | Fastest HTML/CSS porting of `PopoverView`, `OnboardingView`, `SettingsView`, `HistoryView`, `AnswerCard`. | **Moderate–high visual parity, higher authoring cost.** Tokens from `Theme.swift` & `OnboardingStyle.swift` (exact hex colors, WCAG AA pairs, radii, spacing, motion springs, `DropShape` geometry, `PracticeStage`) map 1:1 to a small D2D token/widget module (`theme.rs`, `widgets.rs`), while text fields use native Win32 `EDIT` controls (`ES_PASSWORD` for keys, full IME/clipboard/accessibility). More hand-written layout code than CSS/XAML, and custom-drawn widgets need explicit UIA provider stubs for Narrator accessibility. | High parity for XAML panels (Fluent styling looks native on Win11, slightly different from macOS aesthetic); Win10 21H2 lacks Win11 Mica/rounded window chrome. |

### Clear Recommendation

**Use (b): Pure native Rust on `windows-rs` (`=0.62.2`) + Win32 + Direct2D + DirectWrite + DirectComposition.**

**Why:**
1. The hardest, most unique part of WindowsFall (transparent, click-through, per-monitor, DPI-v2, capture-excluded 60 Hz companion and draw overlays + global hooks + WASAPI + Credential Manager) **must be built in Win32/Direct2D/DirectComposition anyway** under options (a) and (c). Picking (b) avoids maintaining two UI stacks, avoids Chromium/WebView2 memory overhead and child-HWND capture-exclusion bugs, and avoids an FFI ABI boundary.
2. It matches the repository's explicit architecture and security posture ([clients/MONOREPO.md](file:///d:/Windows%20Fall/freefall-main/freefall-main/clients/MONOREPO.md#L54-L65): single binary, exact pins, `--locked`, `cargo-deny`, memory safety for input-posting code) with **zero new external Rust crates**.
3. It ships cleanly inside the existing WiX 5 MSI with zero external UI runtime requirements on Windows 10 21H2+ and Windows 11.

**Mitigating (b)'s main weakness (UI authoring & accessibility effort):**
- Define `theme.rs` with the exact light/dark hex tokens, typography, radii, and motion constants from `Theme.swift` and `OnboardingStyle.swift`.
- Build a compact reusable D2D widget layer mirroring `Components.swift` (`DropMark`, `Keycap`, `ModeSegments`, `CanopySwitch`, `ChoiceCard`, `StepGlyph`, `ConfirmPill`).
- Use **real child Win32 `EDIT` controls** (styled cleanly, `ES_PASSWORD` for API keys) for all text inputs so IME, Unicode, copy/paste, screen readers, and password masking work natively with zero reimplementation.
- Build `--shot <view>` early (matching `Shots.swift`) so every panel (Popover, Onboarding steps, Settings tabs, History, Share, Companion states, Draw shapes) can be visually verified off-desktop as PNGs.
- Implement minimal `IRawElementProviderSimple` / UIA name/role/state annotations on interactive custom controls for Windows Narrator parity.
- Keep all UI state machines, onboarding gating, disclosure diffing, task book, memory, model choice, shortcut validation, and draw parsing/geometry **pure OS-neutral Rust** in `clients/core/` with unit tests on any OS.

---

## 4. Complete Rename Plan (`Freefall` / `freefall-windows` / `freefall-fixture`)

Every hit from scanning `clients/windows/`, `Makefile`, `clients/MONOREPO.md`, `clients/README.md`, `clients/Cargo.toml`, `clients/Cargo.lock`, `.github/workflows/`, and `clients/core/`.

**Rule:** Rename WindowsFall product surfaces to **`WindowsFall`** / **`windowsfall`** / **`windowsfall-fixture`** / **`WindowsFall-<version>-x64.msi`** / `%LOCALAPPDATA%\WindowsFall` / `WindowsFall/` Credential Manager prefix. **Keep** shared contracts untouched: Python package `freefall`, `protocol/freefall-protocol.v1.json`, `/v1/session`, brain env vars (`FREEFALL_PYTHON`, `FREEFALL_APP_KEYS`, `OPENAI_API_KEY`, etc.), `clients/core` crate name `freefall-client-core`, macOS app, and `clients/linux/`.

### A. `clients/windows/`

| File & Line(s) | Current text | Decision | Target / Reason |
|---|---|---|---|
| `clients/windows/Cargo.toml:2` | `name = "freefall-windows"` | **Rename** | `name = "windowsfall"` |
| `clients/windows/Cargo.toml:3` | `description = "Freefall client for Windows"` | **Rename** | `"WindowsFall — Windows client for Freefall (unofficial fork)"` (credits upstream) |
| `clients/windows/Cargo.toml:11` | `[[bin]] name = "freefall-windows"` | **Rename** | `name = "windowsfall"` (`windowsfall.exe`) |
| `clients/windows/Cargo.toml:17` | `[[bin]] name = "freefall-fixture"` | **Rename** | `name = "windowsfall-fixture"` |
| `clients/windows/Cargo.toml:21` | `freefall-client-core.workspace = true` | **Keep** | Shared core crate name |
| `clients/windows/src/main.rs:2` | `freefall_windows::main()` | **Rename** | `windowsfall::main()` |
| `clients/windows/src/lib.rs:1` | `//! Freefall client for Windows.` | **Rename** | `//! WindowsFall client for Windows (built on Freefall).` |
| `clients/windows/src/lib.rs:4` | `` `freefall-client-core` `` | **Keep** | Shared core crate name |
| `clients/windows/src/lib.rs:36` | `CLIENT_NAME = "freefall-windows/0.1"` | **Rename** | `"windowsfall/0.1"` (requires `platform_of` update in `clients/core/src/protocol.rs`!) |
| `clients/windows/src/lib.rs:45,47` | `"Freefall is sharing..."` / `"reach Freefall"` | **Rename** | `"WindowsFall is sharing..."` / `"reach WindowsFall"` |
| `clients/windows/src/keys.rs:5` | `of Freefall, file src/freefall/act/windows.py` | **Keep** | Accurate attribution to upstream Python file |
| `clients/windows/src/keys.rs:12,171` | `"Freefall uses it..."` / `"before Freefall types"` | **Rename** | `"WindowsFall"` (user-facing error message + doc comment) |
| `clients/windows/src/keys.rs:162,577` | `freefall_client_core::...` | **Keep** | Shared core crate |
| `clients/windows/src/{background,hooks,uia,winlist}.rs`, `src/win/*.rs` | `use freefall_client_core::...` | **Keep** | Shared core crate |
| `clients/windows/src/winlist.rs:324` | `exe_matches(r"C:\x\freefall-fixture.exe", ...)` | **Rename** | `windowsfall-fixture.exe` |
| `clients/windows/src/bin/fixture.rs:9` | `"freefall-fixture is a Win32 app..."` | **Rename** | `"windowsfall-fixture is a Win32 app..."` |
| `clients/windows/src/bin/fixture.rs:113,126` | `w!("FreefallFixture")` / `w!("Freefall Fixture")` | **Rename** | `w!("WindowsFallFixture")` / `w!("WindowsFall Fixture")` |
| `clients/windows/src/bin/fixture.rs:170-171` | `freefall_windows::hooks::...` | **Rename** | `windowsfall::hooks::...` |
| `clients/windows/src/win/monitor.rs:74` | `.name("freefall-input-monitor".into())` | **Rename** | `"windowsfall-input-monitor"` |
| `clients/windows/tests/brain_platform.rs:5,29-30` | `FREEFALL_PYTHON` | **Keep** | Shared brain/test env var |
| `clients/windows/tests/brain_platform.rs:66` | `freefall_windows::CLIENT_NAME` | **Rename** | `windowsfall::CLIENT_NAME` (and keep `assert_eq!(cfg.platform.as_deref(), Some("windows"))`!) |
| `clients/windows/tests/e2e_windows.rs:9,32-33,68-69,80` | `FREEFALL_WINDOWS_E2E`, `FREEFALL_PYTHON`, `FREEFALL_FAKE_SCRIPT_FILE` | **Keep** | Shared brain/CI env vars (`FREEFALL_FAKE_SCRIPT_FILE` is read by brain) |
| `clients/windows/tests/e2e_windows.rs:27,353-354` | `freefall_windows` | **Rename** | `windowsfall` |
| `clients/windows/tests/e2e_windows.rs:109,113,196,223,381` | `CARGO_BIN_EXE_freefall-fixture` / `"freefall-fixture"` | **Rename** | `CARGO_BIN_EXE_windowsfall-fixture` / `"windowsfall-fixture"` |
| `clients/windows/tests/e2e_windows.rs:252,291` | `"hello from freefall"` | **Rename** | `"hello from windowsfall"` (harmless test fixture string; optional) |
| `clients/windows/packaging/Freefall.wxs` (filename) | `Freefall.wxs` | **Rename** | `WindowsFall.wxs` |
| `Freefall.wxs:2,11,12,17,21,30,33` | `Name="Freefall"`, `Manufacturer="Freefall"`, `ProgramFiles64Folder\Freefall`, `Id="FreefallPath"`, `Title="Freefall"`, Downgrade msg | **Rename + new GUID** | `Name="WindowsFall"`, `Manufacturer="WindowsFall (unofficial, based on Freefall)"`, folder `WindowsFall`, `Id="WindowsFallPath"`, `Title="WindowsFall"`, **NEW `UpgradeCode` GUID** (never reuse upstream `8CE23E8A-...`) and new `PathEntry` GUID (`5B0D6E43-...`) |
| `Freefall.wxs:24` | `freefall-brain.cmd` | **Keep** (or rename) | Keep `freefall-brain.cmd` if treating brain launcher as shared brain contract, or rename to `windowsfall-brain.cmd` — see note below. **Recommend keep** `freefall-brain.cmd`? Actually it's Windows-only inside `packaging/`, so `windowsfall-brain.cmd` is cleaner while still calling `python.exe -B -m freefall.cli serve %*`! (Ask in Open Question #3.) |
| `clients/windows/packaging/build-msi.ps1:3,6,11,42,45,110,111` | `Freefall`, `freefall-windows`, `Freefall-$Version-x64.msi`, `Freefall.wxs` | **Rename** | `WindowsFall`, `windowsfall`, `WindowsFall-$Version-x64.msi`, `WindowsFall.wxs` |
| `build-msi.ps1:41` | `--remap-path-prefix=$Root=freefall` | **Rename** | `=windowsfall` (cosmetic neutral prefix; verify no leak) |
| `build-msi.ps1:64,76,93` | `-m freefall.cli`, `import freefall`, `freefall-*.dist-info` | **Keep** | Shared Python package `freefall` |
| `build-msi.ps1:78,95` | `freefall-brain.cmd` | **Match `.wxs` decision** | Align with `WindowsFall.wxs` |
| `clients/windows/packaging/freefall-brain.cmd:2,3` | `Freefall brain`, `freefall-windows` | **Rename** | `WindowsFall brain (upstream: Freefall)`, `windowsfall` |
| `clients/windows/packaging/freefall-brain.cmd:4` | `-m freefall.cli serve %*` | **Keep** | Shared Python package `freefall` |
| `clients/windows/README.md:1,4,8,10,54,57,60,105` | `Freefall for Windows`, `freefall-windows`, `Freefall-<version>-x64.msi` | **Rename** | `WindowsFall`, `windowsfall`, `WindowsFall-<version>-x64.msi` + explicit upstream credit & unofficial fork disclaimer |
| `clients/windows/README.md:23,83,109,117` | `freefall-linux`, `FREEFALL_WINDOWS_E2E`, `FREEFALL_PY_URL`, `FREEFALL_PY_SHA256` | **Keep** | Linux sibling crate & CI env vars |

### B. `clients/core/`

| File & Line(s) | Current text | Decision | Target / Reason |
|---|---|---|---|
| `clients/core/src/lib.rs:1,5-6` | `Freefall`, `freefall-windows`, `freefall-linux` | **Update** | Mention `windowsfall` (and `freefall-linux`), keep `freefall-client-core` |
| `clients/core/src/protocol.rs:2` | `protocol/freefall-protocol.v1.json` | **Keep** | Shared protocol schema path |
| `clients/core/src/protocol.rs:136-146` | `platform_of`: `"freefall-windows" => Some("windows")` | **Update (critical!)** | Accept **both** `"windowsfall"` and `"freefall-windows"` -> `Some("windows")` (so `platform: "windows"` works for WindowsFall *and* keeps upstream compatibility!), reject `"windowsfall-evil"` / `"freefall-windows-evil"`. |
| `clients/core/src/protocol.rs:454-457` | `platform_of` unit tests | **Update** | Add assertions for `"windowsfall/0.1"` -> `Some("windows")`, `"windowsfall-evil/0.1"` -> `None`, keep existing `"freefall-windows/0.1"` test |
| `clients/core/src/runner.rs:4` | `//! freefall-windows --fake ...` | **Update** | Mention `windowsfall` |
| `clients/core/src/session.rs:25` | `e.g. "freefall-windows/0.1"` | **Update** | `e.g. "windowsfall/0.1"` |
| `clients/core/tests/spec.rs:1,16,20` | `freefall-protocol.v1.json` | **Keep** | Shared schema |
| `clients/core/tests/spec.rs:91` | `client: "freefall-windows/0.1".into()` | **Update** | `"windowsfall/0.1"` (or test both in a small assertion) |
| `clients/core/tests/session_fake.rs:55,65,282,284,293,295,312,316` | `"freefall-test/0.1"`, `"freefall/0.2"`, `"freefall-windows/0.1"` | **Update line 284 only** | Update line 284 to `"windowsfall/0.1"` (and/or add case for `"freefall-windows/0.1"`); keep `"freefall/0.2"` (brain name) and `"freefall-test/0.1"` |

### C. Workspace, `Makefile`, docs, and CI workflows

| File & Line(s) | Current text | Decision | Target / Reason |
|---|---|---|---|
| `clients/Cargo.toml:1,18` | `Freefall`, `freefall-client-core` | **Keep** | Shared workspace; `freefall-client-core` unchanged |
| `clients/Cargo.lock:454,463,466` | `freefall-client-core`, `freefall-linux` | **Keep** | Shared core & Linux crate |
| `clients/Cargo.lock:476,479` | `name = "freefall-windows"` | **Regenerate** | Updates to `name = "windowsfall"` via `cargo` (`--locked` afterwards) |
| `Makefile:1,3,8,11,15,32,38,101,104,116,122,126,128,208` | Brain/macOS/Linux/`FREEFALL_PYTHON` | **Keep** | Do not alter macOS, Linux, or shared Python contract |
| `Makefile:107` | `-p freefall-windows` | **Rename** | `-p windowsfall` |
| `clients/MONOREPO.md:16,51` | `freefall-windows` | **Update** | `windowsfall` (keep `src/freefall/`, `freefall-linux`, `freefall-protocol.v1.json`) |
| `clients/README.md` | `Freefall`, `FREEFALL_PYTHON`, `freefall-linux` | **Keep** | Generic/Linux docs |
| `.github/workflows/ci.yml:118-119,125,159,167,199,278,283,296-297` | `FREEFALL_*`, `freefall-linux`, `Freefall.app` | **Keep** | Shared CI vars, Linux, macOS |
| `.github/workflows/ci.yml:130` | `-p freefall-windows --test e2e_windows` | **Rename** | `-p windowsfall --test e2e_windows` |
| `.github/workflows/release.yml:4-5,74-80,89,94,131,136,144,157-158,197-202,207,226` | macOS/Linux/`FREEFALL_PY_*`/draft release | **Keep** (fork adjusts tag title/asset separately if desired) | Shared workflows |
| `.github/workflows/release.yml:6,165,169` | `Freefall-windows-x64.msi`, `Freefall-$version-x64.msi` | **Rename** | `WindowsFall-$version-x64.msi` (and align upload name `WindowsFall-windows-x64.msi` or `WindowsFall-$version-x64.msi`) |

*(Note: `clients/windows` directory path itself stays `clients/windows/` so upstream diffs/merges stay clean and `clients/Cargo.toml` members stay `["core", "windows", "linux"]`.)*

---

## 5. Windows-Specific Risks & Mitigations

1. **UAC / Elevated windows & Esc-twice hooks:**
   - Windows silently drops `WH_KEYBOARD_LL` and `WH_MOUSE_LL` callbacks targeting an elevated (Administrator) foreground window when WindowsFall runs at Medium integrity. **Esc twice will NOT fire** while Task Manager (admin), elevated Terminal, or an installer dialog has focus.
   - *Mitigation:* Already disclosed in `disclosure()` (`lib.rs:47-48`). Keep this warning prominent in Onboarding, tray tooltip, and live session banner. Detect elevated foreground windows (`OpenProcessToken` + `TokenIntegrityLevel`) and show an amber status badge ("Elevated window focused — Esc twice may not reach WindowsFall"). **Do NOT** run WindowsFall elevated by default (breaks least-privilege and increases blast radius); offer an optional "Why isn't it working on Admin apps?" help note.
2. **UIPI (User Interface Privilege Isolation):**
   - `SendInput` and `PostMessageW` from a Medium-integrity process silently fail (or return partial count / `ERROR_ACCESS_DENIED`) when aimed at a High-integrity window. Similarly `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` works for reading image path/start time on most elevated processes, while UIA writes (`SetValue`/`Invoke`) are blocked by UIPI.
   - *Mitigation:* Surface clear errors ("Cannot act in an administrator window") instead of generic timeouts; verify `SendInput` return count (already done in `keys.rs` + `win/input.rs`) and release held keys cleanly.
3. **DRM / protected windows in capture:**
   - Windows using `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` or `WDA_MONITOR` (Netflix/Widevine/PlayReady DRM, password managers, banking apps, Remote Desktop lock screens) render **solid black** (or blank) in `Windows.Graphics.Capture`.
   - *Mitigation:* Expected OS privacy behavior — never attempt to bypass it. Detect near-100%-black Private-mode frames as a friendly hint ("This window blocks screen capture (protected content)") instead of letting the planner click blindly.
4. **Antivirus / Windows Defender false positives (`SendInput` + `WH_KEYBOARD_LL` + `WH_MOUSE_LL` + bundled Python):**
   - Unsigned binaries combining global keyboard/mouse hooks, `SendInput`, screen capture, and an embedded Python runtime look structurally similar to spyware/RATs to heuristic AV engines (Defender, Malwarebytes, SmartScreen).
   - *Mitigation:* Keep source auditable, build deterministically (`--remap-path-prefix`, reproducible hashes), never pack/obfuscate (`UPX` triggers AV), submit false-positive reports to Microsoft Security Intelligence if flagged, and keep `WH_KEYBOARD_LL`/`WH_MOUSE_LL` strictly listen-only (`CallNextHookEx` always called; never log keys). Code signing strongly reduces heuristics.
5. **SmartScreen & code signing:**
   - Unsigned `WindowsFall-<version>-x64.msi` and `windowsfall.exe` trigger Windows Defender SmartScreen ("Windows protected your PC") and unknown-publisher UAC prompts.
   - *Mitigation:* Document the bypass steps clearly (same honesty as upstream's macOS DMG note). Budget/plan for an **EV/OV Authenticode cert** or **Azure Trusted Signing** (available to individuals/orgs in supported regions) before public release; `update.py`'s `windows-x64` schema already has a `publisher` field ready for `WinVerifyTrust` verification. Until signed, never claim releases are signed or bypass SmartScreen checks.
6. **Yellow capture border of `Windows.Graphics.Capture`:**
   - On Windows 10 21H2 and Windows 11, an active `GraphicsCaptureSession` draws a yellow border around the captured monitor or window.
   - *Mitigation:* **Keep it ON intentionally** as the OS-level privacy indicator (aligns with privacy-first rules and `win/capture.rs:7-9`). Note: `GraphicsCaptureSession::IsBorderRequired` does **not** exist on Win10 21H2 (added in Server 2022 Build 20348 / Win11 Build 22000), so calling it unconditionally would crash on Win10 21H2 anyway. Note that in Private mode with multiple top-level windows of the same app, each window gets its own border — verify on real Windows that it looks acceptable and closes promptly on stop/exit.
7. **Windows 10 (21H2, Build 19044) vs Windows 11 (22000+ / 26300) API differences:**
   - *Available on both Win10 21H2 and Win11:* `Windows.Graphics.Capture` (1903+), `IsCursorCaptureEnabled` (2004+), `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` (2004+), `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2` (1703+), Direct2D/DirectWrite/DirectComposition, WASAPI, Credential Manager, `Shell_NotifyIconW`, WinRT `SpeechSynthesizer`.
   - *Win11-only (must guard with runtime version check + fallback):* `DWMWA_SYSTEMBACKDROP_TYPE` / Mica / Acrylic (Win11 22H2 Build 22621+), `DWMWA_WINDOW_CORNER_PREFERENCE` (Win11 Build 22000+), `IsBorderRequired` (unused anyway). Use solid/alpha surface tint fallback on Win10 21H2 (same design as macOS Reduce Transparency mode).
   - *Virtual displays / VMs / RDP:* `D3D_DRIVER_TYPE_HARDWARE` may fail without GPU; consider `D3D_DRIVER_TYPE_WARP` fallback.
   - *Store / UWP apps:* `ApplicationFrameHost.exe` re-attribution (`winlist::owner`) has never been tested on real Win10/11 yet — test Notepad (Win11 packaged), Calculator, and a classic Win32 app in M1.
8. **ARM64 feasibility:**
   - Rust (`windows-rs`), Win32/D2D/DWrite/DComp, WASAPI, Credential Manager, and WiX 5 (`-arch arm64`) all support `aarch64-pc-windows-msvc` natively!
   - *Blockers to check before committing:* (a) `python-build-standalone` `aarch64-pc-windows-msvc` availability, (b) prebuilt ARM64 Windows wheels for **every** pinned package in `pyproject.toml` (especially `cryptography==51.0.1`, `pydantic-core==2.50.5`, `rpds-py==2026.9.1`, `pillow==13.0.0`, and optional `onnxruntime==1.23.2` for `local-stt`), (c) no ARM64 hardware here to test on real desktop (CI runners `windows-11-arm` exist for compile/test). Plan x64 first; add ARM64 as a separate milestone/CI experiment once wheels are verified.
9. **260-character path limit (`MAX_PATH` / `LNK1104`):**
   - `clients/windows/README.md:25-33` already documents `LNK1104` when `clients\target` pushes build-script paths past 260 chars.
   - *Mitigation:* Always build with `$env:CARGO_TARGET_DIR = "C:\ft"` (or flatten checkout to e.g. `D:\wf`), add an embedded app manifest with `<longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>` (also set `dpiAwareness` = `PerMonitorV2` in manifest alongside runtime call), and check `build-msi.ps1` staging path length.
10. **Other code-level catches found during audit:**
    - `win::init()` calls `CoInitializeEx(None, COINIT_MULTITHREADED)` which fails if re-called on a thread already initialized STA (WinUI/shell/OLE drag-drop/some tray APIs need STA). **Separate UI/STA thread from COM-MTA capture/UIA worker thread** (or treat `RPC_E_CHANGED_MODE` deliberately).
    - `ci.yml:126-128`: `win::init` and `win::backends` currently support only one instance per process (`Monitor::SINK` is a single `OnceLock`). Keep e2e tests one-per-process and design `Monitor` cleanly for GUI lifecycle (start/stop/restart).
    - `keys.rs` `VkKeyScanExW`: test non-US layouts, Shift/AltGr characters, and dead keys on real Windows.
    - `RegisterHotKey` emits no key-up event — use `WH_KEYBOARD_LL` for hold-to-talk release detection.
    - `build-msi.ps1` currently uses `pwsh` syntax; verify it works in Windows PowerShell 5.1 or note `pwsh` requirement.

---

## 6. Ordered Milestones

Each milestone stays on a git branch with small reviewable commits, pinned dependencies (`--locked`, `cargo-deny`), `clippy -D warnings`, `rustfmt`, and updates to `WINDOWSFALL_PROGRESS.md`.

### M0 — Repo, Git & Toolchain Setup
- **Goal:** Establish a clean short-path git repo (from your fork, or `git init` after flattening `freefall-main\freefall-main`), install pinned Rust toolchain (`1.98.1` to match `Makefile`, or approved alternative), `cargo-deny`, `ruff`, and a Python 3.12 `.venv` with `pip install -e ".[dev]"`; verify `C:\ft` as `CARGO_TARGET_DIR`.
- **Files touched:** None in repo code (adds `WINDOWSFALL_PROGRESS.md` if moved to new checkout).
- **How you will test on your Windows PC:** `git status`, `rustc --version`, `cargo test --locked --manifest-path clients/Cargo.toml`, `python -m pytest tests/test_protocol_spec.py`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo deny --locked check`.
- **Risk:** Low. (Toolchain download size ~1–2 GB; verify disk space and whether fork remote exists.)

### M1 — First Real-Windows Bring-Up & Bug Fixes (Headless Client)
- **Goal:** Run the **existing** `src/win/` code, `freefall-fixture`, and `tests/e2e_windows.rs` (one process per test, `FREEFALL_WINDOWS_E2E=1`) for the first time on real Windows 11, including `drive_holds_are_tracked_released_and_kept_on_the_target`. Fix every real Win32 bug found (WGC first-frame wait, WIC JPEG `ImageQuality`, UIA cache request/patterns, Store-app `ApplicationFrameHost` windows, `PostMessageW` focus window, `SendInput`, `VkKeyScanExW`, hook lifecycle, DPI scaling). Also test `--private notepad` manually.
- **Files touched:** `clients/windows/src/win/{capture,jpeg,ax,input,monitor,probe,mod}.rs`, `clients/windows/src/{winlist,uia,background,keys,hooks}.rs`, `clients/windows/src/bin/fixture.rs`, `clients/windows/tests/e2e_windows.rs`, `clients/windows/README.md`.
- **How you will test on your Windows PC:** Run each `e2e_windows` test individually (`--exact --test-threads=1 --nocapture`), verify fixture receives `hello from freefall` and button press, secret never appears, full-screen JPEG saves validly, Esc-twice stops, Drive test holds/releases Shift and refuses off-target click; also run a live dry-run against Notepad with the real brain (`fake:demo`).
- **Risk:** **High.** First time any `src/win/` code has executed on real Windows; expect 2–5 concrete API/COM/threading quirks (especially WGC capture timing, UIA pattern behavior on Win11 Notepad, and `CoInitializeEx` apartment mode).

### M2 — WindowsFall Rename & `platform_of` Compatibility
- **Goal:** Execute the Section 4 rename table across `clients/windows/`, `clients/core/` (`platform_of` accepting `"windowsfall"` + `"freefall-windows"` -> `"windows"`), `Makefile`, `clients/MONOREPO.md`, `.github/workflows/{ci,release}.yml`, `Cargo.lock`. Generate fresh WiX `UpgradeCode` and `PathEntry` GUIDs. Add WindowsFall README section with upstream credit and unofficial-fork notice (no "Skydive" or OpenAI branding).
- **Files touched:** Exact list in Section 4 (`Cargo.toml`, `Cargo.lock`, `lib.rs`, `main.rs`, `keys.rs`, `winlist.rs`, `fixture.rs`, `monitor.rs`, `tests/*`, `packaging/*`, `clients/core/src/{lib,protocol,runner,session}.rs`, `clients/core/tests/{spec,session_fake}.rs`, `Makefile`, `MONOREPO.md`, `ci.yml`, `release.yml`, `clients/windows/README.md`).
- **How you will test on your Windows PC:** `cargo test --locked --workspace` (verify `platform: "windows"` in `spec.rs`, `protocol.rs`, `session_fake.rs`, `brain_platform.rs`), `e2e_windows` with `windowsfall-fixture`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `python -m pytest tests/test_protocol_spec.py`.
- **Risk:** Low. (Only care needed: `Cargo.lock` stays minimal, `freefall-linux` still type-checks, and `platform_of` keeps strict suffix rejection.)

### M3 — Core Parity, Credential Manager, Config & Brain Process Manager
- **Goal:** Port OS-neutral state into `clients/core/` with full fake-based unit tests:
  - `TaskBook`, `Memory` (`memory.json` + secret filter + `memory.set`), `Disclosure.Consent` (recipient diffing, Gate 1), `ModelChoice` + provider catalog, `FrameGate` (256×160 luma + heartbeat), `PointerTolerance` (`sensitive`/`standard`/`assistive` + `flagsChanged`/`mouseDrag`), `FrameHistory` `stale_target`, `ConfirmRequest` countdown state machine, `SessionCreate` (`capture`, `confirmations`), `SessionCreated` (`voice_local`), `InputTextAppend` (`replay`), `answer.insert`, `task.*`, `ax_focus`, `copy`, `safety.*`, `clock.report`, `open` planning.
  - Windows storage & lifecycle in `clients/windows/`: `%LOCALAPPDATA%\WindowsFall\` (atomic writes, restrictive user-only NTFS DACL), **Credential Manager** (`WindowsFall/<ENV_NAME>`), **`BrainProcess`** (bundled/venv Python `-I -B -u`, Job Object `KILL_ON_JOB_CLOSE` + stdin pipe, `CREATE_NO_WINDOW`, `FREEFALL_APP_KEYS`, `FREEFALL_MODELS_DIR=%LOCALAPPDATA%\WindowsFall\models`, redacted `brain.log`, loopback TCP probe), `open "App"` (`ShellExecuteExW`), `copy` PNG clipboard, `ax_focus` read, launch-at-login (`HKCU\...\Run`).
  - Reconcile `input.audio.end` `pointer` field against `protocol/freefall-protocol.v1.json` (only after user approval in Open Question #4).
- **Files touched:** `clients/core/src/{protocol,lines,safety,session,lib}.rs` + new OS-neutral modules (`memory.rs`, `task_book.rs`, `disclosure.rs`, `model_choice.rs`, `frame_gate.rs`, `shortcuts.rs`, `config.rs`), `clients/core/tests/*`, `clients/windows/Cargo.toml` (add `windows` feature flags only — zero new crates), `clients/windows/src/win/{cred,brain,paths,dacl,clipboard,open,autostart}.rs`, `clients/windows/src/win/capture.rs` (integrate `FrameGate` + `WM_DISPLAYCHANGE` + `WARP` fallback).
- **How you will test on your Windows PC:** Unit tests with fakes (`cargo test --locked --workspace`); test saving/reading/deleting dummy key in Windows Credential Manager (`cmdkey /list` shows `WindowsFall/...`, never written to files or logs); start/kill `BrainProcess` and confirm killing `windowsfall.exe` leaves no orphaned `python.exe`; verify `brain.log` redacts a fake secret; verify `open "notepad"` and clipboard PNG copy; verify `HKCU\...\Run` toggle.
- **Risk:** Medium. (NTFS DACL correctness, `JobObject` teardown order, `CoInitializeEx` apartment separation between UI STA and worker MTA, Credential Manager edge cases.)

### M4 — Audio Pipeline, Push-to-Talk Hotkey & Local TTS
- **Goal:** Implement WASAPI mic capture (24 kHz mono PCM16 LE, 40 ms = 1,920-byte chunks, device selector, level meter, tail flush), WASAPI render playback (`kind=3` `voice_out` + optional OpenAI `gpt-4o-mini-tts` HTTP streaming + instant `flush()`), WinRT `SpeechSynthesizer` local TTS (opt-in off by default), **hold-to-talk hotkey** via `WH_KEYBOARD_LL` (key-down AND key-up; default `Ctrl+Space`, fallback `Ctrl+Shift+Space` on multi-layout clash, conflict checks), Live mode wiring (`live.start`/`live.stop`/`live.state`/`live.transcript`/`live.activity`), and single-Esc hook callback (stop TTS + clear draw).
- **Files touched:** `clients/core/src/{audio,session,protocol}.rs`, `clients/windows/Cargo.toml` (add `Win32_Media_Audio`, `Media_SpeechSynthesis`, etc. features — note check whether `OpenAI` cloud TTS needs an HTTP client crate or Python brain helper! Recommend tiny CLI/helper or `winhttp` via `windows-rs` so zero new crates), `clients/windows/src/win/{audio_in,audio_out,tts,monitor}.rs`, `clients/windows/src/hooks.rs`.
- **How you will test on your Windows PC:** Record 3 s via hold-`Ctrl+Space`, release, inspect emitted PCM WAV properties (24 kHz, mono, 16-bit LE) and verify loopback transcription with `fake:search` and optional real key / `whisper-local`; verify mic opens only while held; test barge-in / Esc stops TTS and flushes `voice_out`; test unplugging default mic cleanly reports error; test `Ctrl+Shift+Space` fallback detection.
- **Risk:** Medium–High. (WASAPI shared-mode format negotiation across real headset/Bluetooth mics, `AUTOCONVERTPCM` quirks on some drivers, Bluetooth HFP sample-rate drop, `WH_KEYBOARD_LL` auto-repeat suppression while holding PTT key.)

### M5 — Companion Cursor & Draw Overlay (Direct2D / DirectWrite / DirectComposition)
- **Goal:** Build the signature WindowsFall overlay experience on Win32 + DirectComposition + Direct2D + DirectWrite:
  - Per-monitor `OverlayWindow` (click-through, topmost, `WDA_EXCLUDEFROMCAPTURE`, DPI-v2, rebuilt on `WM_DISPLAYCHANGE`): Drop companion (8 states, 60 Hz Bezier flight, 12-dot trail, ripples, breath, listening rings, thinking shimmer, done burst, error shake, Reduce Motion), speech bubble, `LabelPill`, `ConfirmPill` (countdown ring, hover pause, Cancel/Now, Esc/Return), legacy `ink.draw`, elevated-window indicator badge.
  - Per-monitor `DrawWindow` (ordered below companion, independent `WDA_EXCLUDEFROMCAPTURE` toggle for `draw.visible`): port OS-neutral `Draw` parser, geometry, hit-test, limits (24/8), secret-asking refusal, and `draw.event` into `clients/core`; render all 15 shapes + `clear`, `@id`, `keep`, `straight`, `width`, `speed`, `AnswerCard` (markdown subset, strip links, Copy), right-click erase menu, single-Esc clear, 8 Hz window/element tracking, secure-field rect refusal.
  - `OwnWindows` thread-safe registry + Drive-mode awareness (`takingClicks`).
  - Advertise `draw` (and `draw.visible` when appropriate) capabilities.
- **Files touched:** `clients/core/src/{draw,draw_geometry,lines,protocol,session}.rs` (removing `TODO(draw)` comments for Windows only; keep Linux accurate), `clients/windows/src/win/{overlay,draw_overlay,d2d,own_windows}.rs`, `clients/windows/src/ui/theme.rs` (+ `--overlay-demo` CLI flag).
- **How you will test on your Windows PC:** Run `--overlay-demo` across single and multi-monitor (and mixed DPI 100%/125%/150% if available); verify companion arcs, ripples, states, click-through (can click desktop icons through box interior and empty screen), pill/card clickability, right-click erase menu, single-Esc clears drawings while double-Esc stops session, drawing refused over fixture's password field, `WDA_EXCLUDEFROMCAPTURE` hides overlay in a WGC screenshot while toggling `draw.visible` shows/hides drawings.
- **Risk:** **High.** DirectComposition + premultiplied alpha + dynamic `WS_EX_TRANSPARENT` hit-testing + multi-monitor mixed-DPI + `WM_DPICHANGED` + markdown layout in DirectWrite is the single largest engineering block in the project.

### M6 — Native GUI Shell: Tray, Popover, Share View, Onboarding, Settings, History
- **Goal:** Build the complete desktop app UX in native Rust (`windows-rs` + D2D/DWrite + native `EDIT` controls for text/password inputs + `Shell_NotifyIconW` tray):
  - **Tray icon** (active orange dot, dynamic tooltip, right-click menu: Update, Rollback if needed, Settings, Quit).
  - **Popover** (360×auto DIP, ask field + mic button, `Ctrl+Space` hint, instant examples tooltip, Live toggle, Mode switcher incl. Drive once consented, Answer card + Copy/Insert, running task timeline + Stop, Recent 3, footer, floating command box hotkey fallback).
  - **Share consent window** (480×250, Gate 1 mandatory before first frame/audio, Whole screen vs Private mode app picker).
  - **Onboarding** (720×700, 7 steps incl. sky-band art, Model picker, Gate 1, Windows Permissions check, Voice, Modes, animated `PracticeStage` + live dry-run + login/memory toggles, About credit).
  - **Settings** (700×520, all 7 tabs: General, Voice + local speech model downloader/remover, Models + Credential Manager + ChatGPT plan, Safety + Drive consent + Pointer tolerance, Shortcuts recorder, Privacy + Memory + Permissions, About with MIT/upstream credit & unofficial notice).
  - **History** (780×520, search, Today/Yesterday/Earlier, 6-clock stacked bar chart + wait hatch, Replay in Dry-run, Copy log).
  - **Enable `--mode drive`** (remove headless-only refusal when interactive GUI consent is active, keeping headless refusal intact).
  - Implement `--self-test DIR` and `--shot <view>` for visual/automated verification.
  - Embed app icon (original WindowsFall canopy/drop mark — NO OpenAI/Skydive imagery) + manifest (`PerMonitorV2`, `longPathAware`).
- **Files touched:** `clients/windows/src/ui/{mod,tray,widgets,popover,share,onboarding,settings,history,shortcut_recorder,shots,selftest}.rs`, `clients/windows/src/win/{window,app_loop}.rs`, `clients/windows/build.rs` (manifest + icon via `winres`? Wait — check if `rc.exe` / SDK `mt.exe` can run with zero new crates or pin `embed-resource`), `clients/windows/assets/*`, `clients/core/src/runner.rs` (only if separating CLI vs GUI drive gate).
- **How you will test on your Windows PC:** Render every view with `--shot` (light & dark themes) and visually inspect; run `--self-test` end-to-end against `fake:demo`; manually walk Onboarding → Demo dry-run → switch to Background on Notepad → Drive consent on `windowsfall-fixture` → Guide mode drawing → PTT voice → History 6-clock chart & replay → Settings edits persisted across restart → About box credits upstream and says unofficial. Test on Windows 11 (and Windows 10 21H2 VM if available) at 100%/125%/150% DPI.
- **Risk:** High (scope & polish: text-input focus/IME, keyboard navigation Tab/Esc/Enter, dark/light contrast, Narrator UIA labels, zero stale background threads on quit).

### M7 — Installer, Branding, Auto-Update & Release Readiness
- **Goal:** Ship a clean, reproducible, path-leak-free `WindowsFall-<version>-x64.msi`:
  - Update `WindowsFall.wxs` (unique `UpgradeCode`, `ProgramFiles64Folder\WindowsFall`, `bin\windowsfall.exe`, Start Menu shortcut, optional Desktop shortcut, `LICENSE.txt`, upstream attribution notice, clean uninstall removing registry `Run` entry).
  - Update `build-msi.ps1` (support Windows PowerShell 5.1 & `pwsh`, build GUI binary without console window flash, include icon, check zero build-machine paths, run leak scan, smoke-install test script, optional `-IncludeLocalStt` flag, document SHA-256 verification and optional Authenticode signing hook via env vars — never store certs in repo).
  - **Updater:** Wire opt-in update check / daily notify-only / Ed25519 verify / `WinVerifyTrust` Authenticode check / `msiexec` launch / rollback health tracking — **disabled by default** until fork `FEED_REPO` and WindowsFall Ed25519 public key are configured.
  - Evaluate **ARM64** (`aarch64-pc-windows-msvc` + Python/wheel availability check) as an explicit go/no-go gate.
- **Files touched:** `clients/windows/packaging/{build-msi.ps1,WindowsFall.wxs,freefall-brain.cmd,smoke-test.ps1}`, `clients/windows/src/win/updater.rs`, `clients/core/src/update.rs`, `clients/windows/README.md`, `.github/workflows/{ci,release}.yml`.
- **How you will test on your Windows PC:** Run `build-msi.ps1` with pinned `python-build-standalone` URL + SHA-256; verify zero build-machine paths; install MSI (`msiexec /i ... /l*v install.log`), launch from Start Menu, complete `--self-test`, run a task, uninstall cleanly and verify Program Files & Run key are removed (user data prompt/policy checked). Verify `cargo deny --locked check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo fmt --check`, and protocol tests.
- **Risk:** Medium (WiX 5 UI dialog customization, `python-build-standalone` wheel compatibility, Defender/SmartScreen flags on unsigned MSI, optional ARM64 wheel gaps).

---

## 7. Performance, Resource & Stability Budget (Hard Requirement)

Every milestone (`M0`–`M7` / Step 3 Milestones `1`–`10`) must satisfy these targets. Changes require an explicit reason and user approval — never relax silently.

| Area | Hard target | Plan / enforcement mechanism |
|---|---|---|
| **Idle (no task running)** | `<1%` CPU avg over 5 min; zero capture; zero mic stream; no timers faster than `1 s`; no busy loops; flat memory | Close WGC `GraphicsCaptureSession` + frame pool when idle/paused/consent lost; open WASAPI mic only during PTT hold or Live; use OS event/wait handles (`MsgWaitForMultipleObjectsEx`, `RegisterWaitForSingleObject`, socket poll), never fast polling timers. |
| **Active task** | Change-gated & FPS-capped capture; downscale before encode; only needed monitor/window; stop immediately on end/pause/consent loss | Port 256×160 luma `FrameGate` + `1 s` heartbeat; cap FPS (4 fps active, lower under battery saver/thermal warning); keep `frame::downscale` before WIC JPEG encode; stop capture streams deterministically on task end, pause, Esc-twice, or consent revoke. |
| **Bounded buffers** | All queues/buffers bounded (frames, audio, logs, history, retries); drop oldest when full | Audit & cap `session.rs::{log, said, labels, results}` (currently unbounded `Vec`s — convert to bounded `VecDeque` rings); keep `KEEP_FRAMES = 16`, `KEEP_TABLES = 8`; cap audio buffer (`MAX_TALK_S = 120 s` + bounded PCM ring dropping oldest on consumer lag); cap `history.json` at `200` records. |
| **Retries & crash loops** | Capped exponential backoff + jitter; max 5 brain/client restarts then stop & inform user; Job Object `KILL_ON_JOB_CLOSE` | Use `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` + stdin pipe for the brain process tree (zero orphans even on crash/kill). Restart backoff e.g. `1 s → 2 s → 4 s → 8 s → 16 s` + jitter, stop after 5 consecutive crashes and surface clear error. |
| **Watchdogs & stop path** | Max task run time, max actions/min, max consecutive failures, repeat-action-without-screen-change stop; Esc-twice & tray Stop always responsive | Enforce in `clients/core` (alongside brain limits). Stop flag (`AtomicBool`) + `WH_KEYBOARD_LL`/`WH_MOUSE_LL` + tray Stop signal on dedicated thread, never blocked by capture, UIA, JPEG, audio, or network. |
| **GPU / graphics / handles** | Dirty-only overlay redraws; animations stop when hidden; release D3D/WIC/COM/GDI/HWND/threads on every path | Invalidate/render DComp/D2D overlays only when state changes (no idle 60 Hz redraw); pause timers when hidden/idle; reuse D3D11 staging texture when dimensions match (avoid per-frame churn); verify zero leak drift with Task Manager / PerfMon (`Handle Count`, `Private Bytes`, `GDI Objects`, `User Objects`). |
| **Disk & logging** | Size-capped + age-capped log rotation; zero screen/audio/key content; delete temp frames; no write-in-loop | Rotate `%LOCALAPPDATA%\WindowsFall\logs\brain.log` & client logs (e.g. `5 MB` × `3` files, `7`-day retention) with user-only NTFS DACL and secret redaction. Never persist raw frames/audio; delete any temp files immediately via RAII guard. |
| **Power & thermal safety** | Never prevent sleep/display-off unless a task runs; respect battery saver (`GetSystemPowerStatus`); thermal guard (`>60%` CPU for `>60 s` without active heavy task → warn, lower FPS, notify user); never raise thread/process priority above normal; never alter power plans | Read `SYSTEM_POWER_STATUS::SystemStatusFlag` (Battery Saver) to lower capture FPS. Track process CPU (`GetProcessTimes`) on a slow `≥5 s` idle/background check; warn + throttle if sustained `>60%` for `>60 s`. No `SetPriorityClass` above `NORMAL_PRIORITY_CLASS`, no `SetThreadPriority` above normal, no power-plan changes. |
| **Least privilege** | Never overclock, change power plans, touch registry outside own keys (`HKCU\...\Run` for opt-in launch-at-login), or run elevated | Medium integrity only. Never require admin. |
| **Off-UI cancellation** | Heavy work (JPEG encode, UIA tree walks, audio, network) off UI thread with cancellation; UIA walk has both node limit and wall-clock time limit | Keep `MAX_NODES = 3000`, `MAX_DEPTH = 40` in `win/ax.rs` and add an explicit wall-clock deadline (e.g. `1500 ms` per walk) + cancellation check between windows/subtrees; move JPEG/capture/UIA/audio off UI STA thread. |
| **Supply chain & trust** | Exact pins + checksums, `cargo deny` + `cargo audit` clean; no runtime code download except signed+SHA-256 update; reproducible MSI from this repo | Zero unpinned deps, `Cargo.lock` committed, `--locked` everywhere. Add `cargo audit` check alongside `cargo deny` in local/CI checks. |
| **Safe testing** | Run risky tests (drive mode, stress, soak) in a Windows VM or Windows Sandbox first — not on main PC with real data | Document Windows Sandbox (`.wsb`) / Hyper-V VM checklist before running drive-mode, stress, or soak verification. |

### Immediate code-level budget gaps already spotted in existing `src/win/` & `clients/core/`
- `clients/core/src/session.rs:76-79`: `log`, `said`, `labels`, and `results` are unbounded `Vec`s — must become bounded ring buffers before long-running GUI sessions.
- `clients/windows/src/win/capture.rs:98-102`: allocates a new D3D11 staging texture on every `read()`; cache/reuse when `(width, height, format)` is unchanged, and stop/drop `Stream` whenever a task ends/pauses/loses consent. Also has a `10 ms` sleep loop during `FIRST_FRAME_WAIT` (bounded to 2 s — prefer `FrameArrived` event later).
- `clients/windows/src/win/capture.rs` has no `FrameGate` change-gating or FPS cap yet (currently relies on caller cadence; `runner.rs` calls every `1 s`).
- `clients/windows/src/win/ax.rs:48-49`: bounds `MAX_NODES = 3000` and `MAX_DEPTH = 40`, but has **no wall-clock time limit** or cancellation token yet.
- `clients/windows/src/frame.rs:16`: `MAX_WIDTH = 1920` (vs macOS `1280` — lower cap cuts encode/bandwidth cost if quality permits).
- No log rotation, thermal CPU monitor, battery-saver check, `Job Object` teardown, or restart cap yet (all slated for Milestone 2 / M3+).
- No `cargo audit` check in CI yet (only `cargo-deny` exists in `Makefile:230`).

---

## 8. Open Questions (Please Answer Before M0)

1. **Repo & Git setup:** Should I initialize a local `git` repo after flattening `d:\Windows Fall\freefall-main\freefall-main` to a short path (e.g. `D:\windowsfall`), or will you clone your GitHub fork there first? Please share your fork URL if you want it referenced in docs/About/updater.
2. **Toolchain install:** May I install `git`, `rustup` (pinned toolchain `1.98.1` to match `Makefile`, or latest stable if `1.98.1` is unavailable), `cargo-deny`, `ruff`, and a repo-local Python 3.12 `.venv` (with `CARGO_TARGET_DIR=C:\ft`)?
3. **Rename edge cases:**
   - OK to keep `"freefall-windows"` as a legacy alias in `clients/core/src/protocol.rs::platform_of` alongside `"windowsfall"` (both returning `Some("windows")`)?
   - Rename `clients/windows/packaging/freefall-brain.cmd` to `windowsfall-brain.cmd`, or keep `freefall-brain.cmd`?
   - Keep directory path `clients/windows/` (recommended for clean upstream merges) rather than renaming the folder?
4. **Protocol discrepancy on `input.audio.end`:** `protocol/freefall-protocol.v1.json:123-127` defines `input.audio.end` as `Empty` (`additionalProperties: false`, `{}`), yet `ClientSession.swift:382-385` and `src/freefall/server/session.py:504` send/read `{"pointer": {"x": ..., "y": ...}}`. Should WindowsFall send `{}` to stay strictly schema-valid until upstream fixes the schema, or update the protocol schema (breaking the "do not break `protocol/`" rule)?
5. **GUI stack confirmation:** Do you approve **(b) Pure native Rust (`windows-rs` + Win32 + Direct2D/DirectWrite/DirectComposition)** with zero new Rust crates, or do you prefer one of the trade-offs?
6. **Optional extras scope:**
   - Include **ARM64** wheel audit & build in M7, or defer ARM64 until x64 v0.1 ships?
   - Bundle `local-stt` (`onnxruntime` ~121 MB extra) in the default MSI, or make it an optional flag/download?
   - Support **OpenAI cloud TTS** (optional, off by default; requires HTTPS client via `WinHTTP` or brain CLI helper), or start with WinRT local TTS + Live `voice_out` first?
   - App data: leave `src/freefall/` untouched and pass `FREEFALL_MODELS_DIR=%LOCALAPPDATA%\WindowsFall\models` from WindowsFall (recommended), and keep `~/.freefall/app-notes.json` out of scope until upstream adds UI for it?
   - Default mode in the GUI app: `background` (matching macOS app) with `dry-run` as onboarding first try and CLI default?

---

## 9. Upstream `v0.2.0` Sync Review (2026-12-16, read-only)

> WindowsFall is an unofficial Windows edition of Freefall by walidboulanouar (MIT licensed).

- **Divergence:** base `7709dd5` → `upstream/main` (`v0.2.0` / `3008523`) has **11 commits** (`216` files, `+21,689 / -1,617`); our `windowsfall` branch (`a2f234d`) has **20 commits** (not 17).
- **Tags fetched:** `v0.1.0`, `v0.2.0`.
- **Upstream Windows preview (`clients/windows/`):** Still **headless CLI only** (zero GUI, zero tray, zero Credential Manager, zero Job Object brain supervisor, zero PTT, zero mic/TTS, zero overlays, zero Drive consent). Added PSF-signed embeddable CPython MSI (`build-msi.ps1`, `scripts/brain-lock-windows.txt`, `Freefall.wxs` Start menu entry + `WixUI_Minimal` + `ARPURLINFOABOUT`/`ARPHELPLINK`, `freefall.cmd`, `check-msi.ps1`), plus backend fixes in `frame.rs` (+179), `uia.rs` (+98), `keys.rs` (+88), `win/capture.rs` (+60), `winlist.rs` (+47), `background.rs` (+31), `win/input.rs` (+14 `let_go`), `win/ax.rs` (+7 `background`).
- **Upstream Rust refactor:** Extracted `clients/protocol/` (`platform_of` still only maps `"freefall-windows"` — would need our `"windowsfall"` alias!) and added `clients/brain/{gate,lines,pycompat}` (Rust safety gate, draw/command parser, parity tests).
- **Protocol compatibility:** `protocol/freefall-protocol.v1.json` changes (`routines` capability, `background_focus` error, `routine_only`, `captured`, `layer`, `ax_only`, `target`/`frame_seq`/`withdrawn`, `routine`) are **all additive/optional** on existing messages; `clients/core/src/protocol.rs` has no `deny_unknown_fields`.
- **M5–M13 overlap:** M5–M12 = **none** in upstream `clients/windows/` (though `clients/brain/lines/src/draw.rs` helps M8, and `open_links.py` helps `open`). M13 = **substantial** (unsigned PSF-signed embeddable Python MSI + Start menu + `check-msi.ps1`).
- **Dry-run merge (`git merge-tree --write-tree --name-only HEAD upstream/main`):** **`11` conflicts** (`release.yml`, `clients/Cargo.lock`, `MONOREPO.md`, `clients/core/src/lib.rs`, `clients/core/src/session.rs`, `clients/core/tests/session_fake.rs`, `clients/windows/README.md`, `Freefall.wxs` modify/delete, `build-msi.ps1`, `freefall-brain.cmd` modify/delete, `clients/windows/src/uia.rs`). Zero conflicts in our new `secrets.rs`, `settings.rs`, `brain.rs`, `ptt.rs`, `keys_cli.rs`, `win/{secrets,storage,brain,tray}.rs`, `hooks.rs`, `win/monitor.rs`.
- **Three sync options (no choice made — awaiting user):**
  1. **Keep base `7709dd5`, merge later:** all **20/20** commits survive untouched; zero churn before M5–M9; misses `v0.2.0` brain/MSI/UIA fixes until later (larger conflict surface later).
  2. **Rebase `windowsfall` onto `upstream/main` now:** **~18–20/20** commits survive conceptually (re-resolving the **11** conflicted files, moving our `platform_of` edit into `clients/protocol/src/lib.rs`, preserving `WindowsFall.wxs`/`windowsfall-brain.cmd`); cleanest long-term history + immediate `v0.2.0` fixes (`brain-lock-windows.txt`, `check-msi.ps1`, `draw.rs`, `capture`/`uia`/`keys` fixes); requires force-pushing `origin/windowsfall` and full re-test.
  3. **Adopt upstream `v0.2.0` Windows tree + cherry-pick our gaps:** drops the rename/doc commits and replaces them cleanly on top of `v0.2.0`, keeping ~**10–12/20** feature commits (audit fixes, M2 CredMan/Settings, M3 Job Object/Tray, M4 PTT/Tolerance); fastest way to pick up `v0.2.0` MSI/backend work, but discards commit history continuity and still needs re-applying rename + `platform_of`.

### Windows-Specific Risks & Mitigations (Restated)
| Risk | Plan |
|---|---|
| **Elevated (UAC) windows & Esc hook** | UIPI blocks non-elevated `WH_KEYBOARD_LL` input targeting admin windows. Warn user in disclosure + Settings, keep tray `Stop` working, never elevate WindowsFall. |
| **UIPI** | Medium-integrity `SendInput`/`PostMessageW` silently fails against elevated targets; detect and surface clear error instead of retrying blindly. |
| **Protected / DRM windows in capture** | `Windows.Graphics.Capture` returns black pixels for DRM content; detect empty/all-black Private-mode frames and warn instead of acting blindly. |
| **Antivirus false positives (`SendInput` / hooks)** | Transparent MIT source, reproducible builds, exact dependency pins (`cargo deny` clean), code signing when budget permits, document VirusTotal/submission steps in M13. |
| **SmartScreen for unsigned MSI** | Document unsigned status clearly; plan OV/EV or Azure Trusted Signing in M13; ship SHA-256 checksums on releases. |
| **Yellow capture border** | Show border truthfully whenever capturing; investigate Win11 `IsBorderRequired = false` only as opt-in while preserving visible indicator. |
| **ARM64** | Core & `windows-rs` support `aarch64-pc-windows-msvc`, but `onnxruntime==1.23.2` / `pywin32` / embeddable Python ARM64 wheel availability must be audited before promising ARM64 builds (defer ARM64 until x64 passes acceptance). |

---

## 10. Cobalt Theme Rules & Theme-Acceptance Gate (M7–M12)

All WindowsFall UI surfaces must draw exclusively from `clients/core/src/theme.rs` + `clients/windows/src/win/theme.rs` (enforced in CI by `clients/windows/tests/theme_guard.rs`). Candidate A (Cobalt): `primary = #1D4ED8` light / `#60A5FA` dark; `done` = primary blue + check glyph (not green); `paused` = calm slate + pause bars (not amber); `confirm` = indigo (`#4338CA` / `#A5B4FC`); `warning` (`#92400E` / `#FBBF24`) **only** for rare safety notices (e.g. elevated UAC warning), never in chrome/tray/companion/icon; `error` = red + `!`. High Contrast (`SPI_GETHIGHCONTRAST` + `GetSysColor`) and Reduce Motion (`SPI_GETCLIENTAREAANIMATION`) are always honoured; zero animation when hidden. Original motif: falling cursor arrow + dot trail (never upstream droplet, never paper plane, never four squares).

Every row below requires real-window screenshots in **Light, Dark, and High-Contrast** via `--shot` or `--self-test` using an isolated temp config (**no Credential Manager writes**) before marking done:

| # | UI Surface | Theme Acceptance Requirement | Milestone | Status |
|---|---|---|---|---|
| T1 | **Companion cursor** | Body, trail, ripple, listening rings, thinking shimmer, working flight, paused (slate bars), error shake (`!`), done check (primary blue); distinct shape + colour; static under Reduce Motion. | M7 | **NOT RUN** |
| T2 | **Draw overlay** | Default ink is Cobalt primary blue; protocol-supplied model colours honoured and clamped via `clamp_draw_color` (`>= 3.0:1`); zero animation when hidden. | M8 | **NOT RUN** |
| T3 | **Confirmation pill** | Indigo (`confirm`) countdown ring, Cancel, Now, Esc/Return focus ring (`>= 3.0:1`). | M10 | **NOT RUN** |
| T4 | **Popover** | Ask field, shortcut hint, mode switch, status line, task timeline, Stop button, Settings gear — Cobalt tokens in L/D/HC. | M9 | **NOT RUN** |
| T5 | **Onboarding** | 6 or 7 steps (per Swift sync decision), provider chips, Demo link, Gate 1 disclosure, dry run first — all `theme` tokens, WCAG AA `>= 4.5:1`. | M9 | **NOT RUN** |
| T6 | **Settings tabs** | All 7 tabs, real Win32 `EDIT` (`ES_PASSWORD`) inputs styled/framed with focus ring, UAC `warning` notice only where safety-relevant. | M9 | **NOT RUN** |
| T7 | **History chart** | Blue series + slate gridlines, readable axis labels in L/D/HC (no amber/orange series). | M11 | **NOT RUN** |
| T8 | **Answer card** | Clean white/navy surface, Cobalt accent border, copy action, `text` / `text_muted` WCAG AA. | M9 | **NOT RUN** |
| T9 | **Speech bubble** | Type-on transcript/say bubble with Cobalt accent and HC border fallback. | M7/M9 | **NOT RUN** |
| T10 | **Label pill** | Companion status dot/glyph + text + Stop button; never relies on colour alone. | M7 | **NOT RUN** |
| T11 | **About box** | Falling-cursor mark, Cobalt theme, verbatim MIT copyright & `"unofficial Windows edition of Freefall by walidboulanouar"` credit. | M9/M13 | **NOT RUN** |
| T12 | **Update prompt** | Opt-in Cobalt dialog showing SHA-256 / signature verification state, no silent admin install. | M12 | **NOT RUN** |
