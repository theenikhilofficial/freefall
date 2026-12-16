# WindowsFall QA Report (Prompt T — Full Project Test)

> WindowsFall is an unofficial Windows edition of Freefall by walidboulanouar (MIT licensed). Original `LICENSE` (`Copyright (c) 2026 Freefall contributors`) is preserved verbatim.

- **Date:** 2026-12-16
- **Repo / branch / commit tested:** `D:\wf` / `windowsfall` / `23a8b07` (zero product code modified; only [qa_windows.ps1](file:///D:/wf/clients/windows/scripts/qa_windows.ps1), this report, and [WINDOWSFALL_PROGRESS.md](file:///D:/wf/WINDOWSFALL_PROGRESS.md) were added/updated)
- **Host:** Microsoft Windows 11 Home Single Language `10.0.26300` (Build `26300`, x64, 24 logical CPUs)
  - Displays: `\\.\DISPLAY1` primary `1920×1080` physical (**125% DPI**), `\\.\DISPLAY5` `1366×768` (**100% DPI**)
  - Keyboard layouts: `en-US`, `en-IN` (`0409:00004009,4009:00004009`)
  - TTS voices: `Microsoft David Desktop (en-US)`, `Microsoft Zira Desktop (en-US)` (English only)
  - Windows Sandbox: **unavailable** (Windows 11 Home edition does not ship Sandbox; `Get-WindowsOptionalFeature` also requires elevation, which was not used)
  - Installed apps probed: `notepad.exe`, `calc.exe`, `explorer.exe`, `mspaint.exe`, `wt.exe`, `powershell.exe`, `taskmgr.exe`, `code.cmd` (VS Code / Electron), `msedge.exe` (`App Paths`), `chrome.exe` (`App Paths`), `ms-teams.exe` (`WindowsApps`); missing: `firefox.exe`, `winword.exe`, `excel.exe`, `Teams.exe`
  - `.venv` packages: `websockets: True`, `mcp: True`, `win32api: True`, `mss: True`; `sounddevice: False`, `onnxruntime: False`, `onnx_asr: False`, `numpy: False`
- **Build under test:** `C:\ft\release\windowsfall.exe` (`1,381,888` bytes), `C:\ft\release\windowsfall-fixture.exe` (`126,464` bytes)
- **Hook-test rule:** No keyboard/mouse hook E2E tests (`FREEFALL_WINDOWS_E2E=1`) were run during this pass so the user's active desktop was not disturbed. All 5 `e2e_windows` tests are listed under "Still unverified" below and ready to run on a quiet desktop.

---

## 1. Totals: `PASS` / `FAIL` / `BLOCKED`

### By Layer

| Layer | Suite | PASS | FAIL | BLOCKED / Skipped | Notes |
|---|---|---:|---:|---:|---|
| **Layer 1** | `cargo fmt --check` | 1 | 0 | 0 | `FMT_RC=0` |
| **Layer 1** | `cargo clippy --locked --workspace --all-targets -- -D warnings` | 1 | 0 | 0 | `CLIPPY_RC=0` (`1.81s`) |
| **Layer 1** | `cargo test --locked` (`FREEFALL_PYTHON=D:\wf\.venv\Scripts\python.exe`) | 150 | 0 | 5 | `42` core unit, `6` `brain_e2e`, `17` `session_fake`, `3` `spec`, `26` linux unit, `55` windows unit, `1` `brain_platform`. `5` `e2e_windows` hook/SendInput tests returned early without `FREEFALL_WINDOWS_E2E=1`. |
| **Layer 1** | `cargo deny check` | 1 | 0 | 0 | `advisories ok, bans ok, licenses ok, sources ok` |
| **Layer 1** | Protocol pytest (`tests/test_protocol_spec.py`) | 10 | 0 | 0 | `10 passed in 1.33s` |
| **Layer 1** | Full brain pytest (`pytest -p no:cacheprovider -q -rs`) | 1,406 | 5 | 86 | `1,497` total (`BRAIN_PY_RC=1`); all 5 failures are in `tests/test_install_script.py` calling POSIX `sh` on Windows. |
| **Layer 1** | Release build (`windowsfall`, `windowsfall-fixture`) | 1 | 0 | 0 | `RELEASE_RC=0` (`0.74s`) |
| **Layer 1** | `make test` macOS-independent equivalents | 0 | 0 | 1 | `make` and Swift/macOS `app/scripts/test.sh` do not run on Windows; Python + Rust equivalents covered above (`test-brain`, `test-clients`, Python + Rust legs of `test-protocol`). |
| **Layer 2/3** | Automated QA harness ([qa_windows.ps1](file:///D:/wf/clients/windows/scripts/qa_windows.ps1)) | 23 | 0 | 20 | Output saved to `.scratch/qa/qa_results.{json,md}` (gitignored). |
| **Layer 3F** | 10-minute idle soak (`600.12 s`, 3-process tree) | 1 | 0 | 0 | Flat memory, handles, threads; avg CPU `0.0001%` / `0%` / `0%`. |
| **Layer 3H** | Static review (`clients/` bounds + `unsafe` audit) | 0 | 0 | 0 | Informational findings listed in §3H and ranked in §4. |

### Layer 3 Harness Totals by Scenario Group

| Group | Description | PASS | FAIL | BLOCKED |
|---|---|---:|---:|---:|
| **A** | Input channels (text, en-US WAV, hi/te WAV, live mic) | 1 | 0 | 3 |
| **B** | Instant commands matrix (`platform="windows"`, no model/key) | 13 | 0 | 0 |
| **C** | `open` commands matrix (apps, folders, URL, `mailto:`, missing app) | 0 | 0 | 17 |
| **D** | Actions per app type (Win32, WinUI/UWP, browser, Explorer, dialog, Electron, UAC, DRM, 2nd monitor, `en-IN`) | — | — | — |
| **E** | Modes & safety (`E-01` secret disk grep, `E-02` Guide mode refusal) | 2 | 0 | 0 |
| **F** | Process safety (`F-01` single instance, `F-02` idle DLLs, `F-03` Job Object kill, `F-04` external port) | 4 | 0 | 0 |
| **G** | Recovery (`G-01` garbage output, `G-02` kill brain mid-task, `G-03` missing Private target) | 3 | 0 | 0 |
| **Harness Total** | `qa_windows.ps1` | **23** | **0** | **20** |

> Group **D** live app-interaction checks were **not** run in the automated harness because Windows 11 Home has no Windows Sandbox/VM snapshot available and live `SendInput`/hook tests require a quiet desktop. See Group D status table below.

---

## 2. What Works Today / What Does Not (Plain English)

**What works today:**
WindowsFall already has a solid, low-resource headless engine and system tray shell. On this Windows 11 PC, the client builds cleanly with zero warnings, passes all 150 non-interactive Rust tests and all 10 protocol conformance tests, and keeps API keys locked inside Windows Credential Manager (never in `settings.json`, logs, or command-line arguments). Starting `windowsfall.exe tray` enforces a single running instance, leaves any program already listening on the brain port untouched, loads zero screen-capture or microphone DLLs while idle, and kills the entire Python brain process tree instantly via a Windows Job Object if WindowsFall crashes or is force-killed. Over a 10-minute idle soak, the tray process averaged `0.0001%` CPU with flat memory and handles, while both Python child processes averaged `0%`. Typed commands work through the brain (`dry-run` plans safely in `38 ms`), invalid model output is cleanly refused instead of crashing, killing the brain mid-task exits the client in `20 ms` with an error rather than hanging, Guide mode refuses every acting command, and the brain's instant-command planner emits Windows `control` shortcuts (never macOS `cmd`) in under `0.1 ms`.

**What does not work yet (missing features vs macOS):**
WindowsFall cannot yet be used end-to-end by voice or clicked through as a desktop app. From [WINDOWSFALL_ACCEPTANCE.md](file:///D:/wf/WINDOWSFALL_ACCEPTANCE.md), only **Scenario 9** (no orphan brain on kill) is fully `PASS`. There is **no live microphone capture or speech-to-text** (M5), **no spoken replies** (M6), **no `open` launcher** for apps, folders, URLs, or `mailto:` links (`clients/core/src/session.rs:487` refuses them outside dry-run), **no companion cursor or drawing overlay** (M7–M8; `point` in Guide mode is a `noop`), **no popover, onboarding, disclosure dialog, settings window, or confirmation pill** (M9–M10), **no Drive mode** (`--mode drive` is intentionally refused until M10 consent exists), **no history / task book / launch at login** (M11), **no signed opt-in updater** (M12), and **no bundled MSI installer or Windows CI** (M13). Local on-device speech (`onnxruntime`, `onnx-asr`, `sounddevice`) is not installed in `.venv` and not yet in the Windows lockfile.

---

## 3. Detailed Results

### Layer 2/3 Harness Table (`qa_windows.ps1`)

| ID | Group | Channel | Mode | Command | Status | Latency ms | Actual | Evidence |
|---|---|---|---|---|---|---:|---|---|
| A-01 | A | text | dry-run | `show me a dry run` | **PASS** | 38 | `rc=0, ok=5` | `session s_8842f28f... with freefall/0.2`, 5× `ok=true` |
| A-02 | A | voice-file (en-US) | dry-run | `open Notepad` (SAPI WAV) | **BLOCKED** | 2,692 | `rc=3` | VAD detected 1 utterance; `openai:gpt-4o-mini-transcribe` failed `(no API key)`. Also revealed Python `mss` captured **secondary display 5** (`1366×768 @1x`)! |
| A-03 | A | voice-file (`hi`/`te`) | dry-run | non-English WAV | **BLOCKED** | 0 | only `en-US` SAPI voices installed | `David`/`Zira` `en-US` only; no `onnxruntime`/`whisper-local` in `.venv` |
| A-04 | A | live-mic | dry-run | PTT `Ctrl+Space` speech | **BLOCKED** | 0 | not implemented | Scheduled for M5 (WASAPI mic capture) |
| B-01 | B | instant (brain) | dry-run | `scroll up 2` | **PASS** | 0.073 | `scroll 500 500 0 -240` | `freefall.instant.match/plan`, `platform="windows"` |
| B-02 | B | instant (brain) | dry-run | `scroll down 3` | **PASS** | 0.012 | `scroll 500 500 0 360` | same |
| B-03 | B | instant (brain) | dry-run | `scroll down a bit` | **PASS** | 0.009 | `scroll 500 500 0 120` | same |
| B-04 | B | instant (brain) | dry-run | `next tab` | **PASS** | 0.008 | `press control+tab` | no `cmd` |
| B-05 | B | instant (brain) | dry-run | `previous tab` | **PASS** | 0.007 | `press control+shift+tab` | no `cmd` |
| B-06 | B | instant (brain) | dry-run | `zoom in` | **PASS** | 0.006 | `press control+=` | no `cmd` |
| B-07 | B | instant (brain) | dry-run | `zoom out` | **PASS** | 0.006 | `press control+-` | no `cmd` |
| B-08 | B | instant (brain) | dry-run | `press ctrl+t` | **PASS** | 0.088 | `press control+t` | no `cmd` |
| B-09 | B | instant (brain) | dry-run | `press return` | **PASS** | 0.012 | `press return` | no `cmd` |
| B-10 | B | instant (brain) | dry-run | `click` | **PASS** | 0.007 | `click 500 500` | same |
| B-11 | B | instant (brain) | dry-run | `type hello` | **PASS** | 0.008 | `type "hello"` | same |
| B-12 | B | instant (brain) | dry-run | `again` | **PASS** | 0.011 | `scroll 500 500 0 120` | repeats previous scroll |
| B-13 | B | instant (brain) | dry-run | `a little more` | **PASS** | 0.010 | `scroll 500 500 0 60` | half previous scroll |
| C-01 | C | text | dry-run+bg | `open "Notepad"` | **BLOCKED** | 1.9 | `dry-run=planned; bg=bad_command: this client cannot open apps or folders yet` | `clients/core/src/session.rs:487` (no `ShellExecuteExW` yet) |
| C-02..C-17 | C | text | dry-run+bg | `Calculator`, `File Explorer`, `Downloads`, `Paint`, `Settings`, `PowerShell`, `Windows Terminal`, `Task Manager`, `Microsoft Edge`, `Chrome`, `Firefox`, `Word`, `Excel`, `https://example.com`, `mailto:qa-test@example.com`, `NoSuchAppXYZ123` | **BLOCKED** | 1.9 each | `dry-run=planned; bg=off_target_app` | Same root cause: `open` unimplemented (`session.rs:487`); Private target gate rejects non-Notepad targets first. Note dry-run also accepts `NoSuchAppXYZ123` as `planned` (does not check existence). |
| E-01 | E | security | disk-grep | grep logs/settings for `sk-`/`AIza` | **PASS** | 0 | `hits=0` | Scanned `D:\wf\.scratch\qa` and `%LOCALAPPDATA%\WindowsFall` |
| E-02 | E | text | guide | `click 100 100` + `open "Notepad"` + `point 200 200 "here"` | **PASS** | 34.2 | `click`/`open` refused (`bad_command: guide mode never acts`); `point` = `noop` | `clients/core/src/safety.rs:246` |
| F-01 | F | process | tray | second `windowsfall.exe tray` | **PASS** | 12 | `rc=1` | `WindowsFall is already running.` |
| F-02 | F | process | tray-idle | loaded DLL check | **PASS** | 0 | `NONE` | Zero `Graphics.Capture`, `Windows.Media`, `mmdevapi`, `AudioSes` modules |
| F-03 | F | process | tray | `Stop-Process -Force` | **PASS** | 330 | `tracked=3, surviving=0, port_busy=False` | Job Object `KILL_ON_JOB_CLOSE` killed venv stub + `conhost.exe` + grandchild `python.exe` |
| F-04 | F | process | tray | port already in use (`18778`) | **PASS** | 900 | `listening=True, children=0, running=True` | External listener stayed alive; no brain spawned (`ExternalRunning` in `win/brain.rs`) |
| G-01 | G | text | dry-run | `not_a_real_verb 999` + `click bogus` | **PASS** | 35.2 | `bad1=bad_command: unknown verb not_a_real_verb; bad2=bad_command: not a number` | No crash, `rc=0` |
| G-02 | G | text | dry-run | kill live brain mid-task | **PASS** | 20 | `ready=TASK_RUNNING, exited=True, rc=1` | `error: IO error: An existing connection was forcibly closed by the remote host. (os error 10054)` |
| G-03 | G | text | private | `--private NoSuchAppXYZ123` | **PASS** | 12 | `rc=1` | Fails closed with plain error (`no visible window of an app named "NoSuchAppXYZ123"; start it first`) |

> Note on `A-02` exact output:
> `capture: mss display 5 1366x768 px @1x, <= 1280 px, 4 fps max, change-gated`
> `speech-to-text failed: openai:gpt-4o-mini-transcribe could not transcribe 1 utterance (no API key); check the speech-to-text service, its key and the network. Nothing to do`

### Group D Status (App Types & Platform Conditions)

| Condition | Status | Evidence / Reason |
|---|---|---|
| Win32 / WinUI-UWP Notepad (`11.2609.11.0`) | Prior Step 2 PASS (not re-run in Prompt T) | Dry-run + Background `ax-press`/`ax-value`, cursor unchanged (`WINDOWSFALL_PROGRESS.md`). Re-run deferred until quiet desktop / Sandbox. |
| Calculator (WinUI/UWP), Paint, Explorer, file dialogs | **BLOCKED / Unverified** | No `open` launcher yet; no Windows Sandbox on Win11 Home for unattended multi-app clicking. |
| Browser (`msedge.exe`, `chrome.exe` in `App Paths`; `firefox.exe` missing) | **BLOCKED / Unverified** | Same; note both Edge & Chrome are **not on `PATH`**, so future `open` must check `App Paths` / Start Menu, not just `PATH`. |
| Electron (`code.cmd` installed; `ms-teams.exe` in `WindowsApps`) | **BLOCKED / Unverified** | Weak UIA expected; not tested live without Sandbox/approval. |
| Office (`winword.exe`, `excel.exe`) | **BLOCKED** | Not installed on this PC. |
| Elevated / UAC foreground (`taskmgr.exe` installed) | **Unverified** | Expected: non-elevated hooks/input cannot act on elevated window; disclosure warns user. Requires manual quiet-desktop check. |
| Games / DRM / protected windows | **Unverified** | Expected: blank/black frames; no crash/blind clicking. |
| Second monitor (`\\.\DISPLAY5`, `1366×768 @100%`) | **Partial finding** | Rust `windowsfall.exe` secondary monitor capture not tested yet; Python `freefall.cli run` `mss` unexpectedly chose **display 5** instead of primary display 1 (`A-02`). |
| Non-US keyboard layout (`en-IN` installed) | **Unverified** | `VkKeyScanExW` behavior under `en-IN` not yet tested live. |

### Layer 3F — 10-Minute Idle Soak (`600.12 s`, `24` logical CPUs, port `18776`)

| Process | Start (`0 s`) | Mid (`300 s`) | End (`600 s`) | Avg CPU % |
|---|---|---|---|---:|
| `windowsfall.exe tray` (`PID 11420`) | `Priv=2,584,576` B, `WS=13,283,328` B, `H=218`, `T=10`, `Cpu=0.046875s` | `Priv=2,551,808` B, `WS=13,434,880` B, `H=216`, `T=9`, `Cpu=0.0625s` | `Priv=2,514,944` B, `WS=13,430,784` B, `H=216`, `T=8`, `Cpu=0.0625s` | **0.0001%** |
| `.venv\Scripts\python.exe` stub (`PID 7312`) | `Priv=872,448` B, `WS=4,403,200` B, `H=63`, `T=3`, `Cpu=0s` | `Priv=884,736` B, `WS=4,476,928` B, `H=63`, `T=3`, `Cpu=0s` | `Priv=847,872` B, `WS=4,452,352` B, `H=63`, `T=2`, `Cpu=0s` | **0%** |
| Grandchild `python.exe` brain (`PID 30788`) | `Priv=27,365,376` B, `WS=37,756,928` B, `H=181`, `T=6`, `Cpu=0.125s` | `Priv=27,291,648` B, `WS=37,113,856` B, `H=180`, `T=4`, `Cpu=0.125s` | `Priv=27,287,552` B, `WS=37,109,760` B, `H=180`, `T=4`, `Cpu=0.125s` | **0%** |

Post-soak cleanup: `CLEANUP_PORT_BUSY=False`. Memory, handles, and threads stayed flat or decreased across the full 10 minutes.

### Layer 3H — Static Review (`clients/` non-test production code)

#### Unbounded Loops / Allocations / Blocking / Panics

| File & Line | Finding | Risk | Proposed Fix |
|---|---|---|---|
| `clients/core/src/transport.rs:83` | `loop` reading WS frames with no overall wall-clock deadline; drops TCP on exit without sending WS Close frame; uses tungstenite default `64 MiB` max message/frame size. | Slow-ping stall, noisy Python `ConnectionClosedError` logs, large memory spike on rogue frame. | Add explicit `max_message_size`/`max_frame_size`, wall-clock deadline on ping loop, and send WS Close on clean shutdown. |
| `clients/windows/src/win/capture.rs:99` | Creates and destroys a D3D11 staging texture on every frame readback (`CreateTexture2D`). | Unnecessary GPU/driver churn and latency at active capture FPS. | Cache staging texture per `(width, height, format)` and recreate only on resize. |
| `clients/windows/src/win/capture.rs:161,188` | First-frame wait polls `TryGetNextFrame` every `10 ms` (`sleep`). | Minor active-capture CPU waste; no frame-arrived event wait. | Hook `FrameArrived` event + `WaitForSingleObject`/condvar with `FIRST_FRAME_WAIT` deadline. |
| `clients/windows/src/win/capture.rs:284,296` | `self.streams.get_mut(...).unwrap()` after `contains_key`/`insert`. | Panic invariant instead of typed `Err`. | Use `HashMap::entry` or `.ok_or("capture: stream missing")?`. |
| `clients/windows/src/win/capture.rs:381` | `.clone()` of full window `Bgra` buffer per window in Private compositing. | High transient RAM allocation on multi-window 4K apps. | Borrow from `streams` after reading or composite straight into the destination buffer. |
| `clients/windows/src/frame.rs:16` | `MAX_WIDTH: u32 = 1920` (macOS/brain caps at `1280`). | ~2.25× larger JPEG frames and higher bandwidth/model cost than macOS. | Lower to `1280` (or share constant in `clients/core`). |
| `clients/windows/src/win/brain.rs:327` | `BufReader::new(reader).lines()` has no max line length cap. | Runaway stdout line from a broken child process can grow memory without bound. | Read with bounded line reader (e.g. cap at `16 KiB` per line, truncate & mark). |
| `clients/windows/src/win/brain.rs:333,415` | `.expect("spawn brain log reader")` / `.expect("spawn brain supervisor")`. | Panics on thread-creation failure instead of surfacing error to tray/UI. | Return `Result<..., String>` and transition supervisor to `Error`. |
| `clients/windows/src/win/brain.rs:377,409` | `thread::sleep(Duration::from_secs(1))` / `250 ms` wait loops. | Slow wake on quit/stop (up to `1 s` lag). | Replace with `Condvar::wait_timeout` signaled by `stop()`. |
| `clients/windows/src/win/input.rs:140,252` | Uninterruptible `thread::sleep(Duration::from_millis(ms))` in `Msg::Sleep` and `keys::drive`. | Stop/Esc-twice can wait out a long `wait` command before unwinding. | Sleep in short slices checking `stop_event` (or pass cancellable sleeper). |
| `clients/windows/src/win/probe.rs:105,126` | `EnumWindows` / `EnumChildWindows` push into unbounded `Vec<HWND>`. | Minor on normal desktops; pathological window count has no ceiling. | Cap collection (e.g. `4096` top-level, `1024` children) and stop returning `BOOL(0)`. |
| `clients/windows/src/lib.rs:240` | `ExternalRunning` updates tooltip only (no stderr log when CLI/tray runs). | Silent behavior in headless/scripted launches. | Log one info line to stderr (and show in M9 popover). |
| `clients/windows/src/lib.rs:266` | Main tray wait loop wakes every `1 s` even when nothing changed (bounded, low cost: `0.0001%` CPU). | Negligible today; cleaner if purely event-driven. | Keep `1 s` cap or block indefinitely until `wake_event` / `stop_event` (wait handles already exist). |
| `clients/linux/src/monitor.rs:134` | `drain()` loops unbounded over `mpsc::Receiver` (shared workspace crate). | Event flood can stall a pump tick. | Switch to bounded queue / drain cap matching Windows `EventQueue`. |
| `clients/linux/src/x11.rs:784` | `tx.send(...)` uses unbounded `mpsc` channel. | Unbounded memory growth if consumer stalls. | Use `sync_channel` with drop-oldest policy. |

#### `unsafe` Blocks Missing Adjacent `SAFETY:` Comments

*(Note: `win/capture.rs:210`, `win/probe.rs:95`, `win/monitor.rs:154`, and `win/monitor.rs:178` were checked manually and DO have `// SAFETY:` comments inside their bodies — no false positives listed below.)*

| File & Line | Context | Risk | Proposed Fix |
|---|---|---|---|
| `clients/windows/src/win/monitor.rs:223` | `GetKeyboardLayoutList(Some(&mut list))` (second call) | Doc/audit gap (length capped at `64`, safe). | Add `// SAFETY:` comment above line 223. |
| `clients/windows/src/win/secrets.rs:197,199` | `GetConsoleMode` / `SetConsoleMode` (only line 194 has `// SAFETY:`) | Doc/audit gap. | Add explicit `// SAFETY:` comments (or wrap inside one documented block). |
| `clients/windows/src/win/tray.rs:328` | `DestroyIcon` cleanup loop on icon-creation failure | Doc/audit gap. | Add `// SAFETY:` explaining `icons[..idx]` are valid owned `HICON`s. |
| `clients/windows/src/win/storage.rs:167,178,179,186` | Test-only DACL SDDL inspect (`ConvertSecurityDescriptor...`, `to_string`, `LocalFree`) | Doc/audit gap in tests. | Add `// SAFETY:` comments. |
| `clients/windows/src/win/tray.rs:497` | Test-only `PostMessageW` | Doc/audit gap in tests. | Add `// SAFETY:` comment. |
| `clients/windows/tests/e2e_windows.rs:491` | Test-only `CreateToolhelp32Snapshot` / `SuspendThread` | Doc/audit gap in tests. | Add `// SAFETY:` comment. |

---

## 4. Every `FAIL` With Root Cause Class

| Suite / Test | Root Cause Class | Evidence & Explanation |
|---|---|---|
| `tests/test_install_script.py::test_missing_release_fails` | **test problem** (upstream) | `FileNotFoundError: [WinError 2]` calling `["sh", "D:\\wf\\docs\\install.sh"]` (`steps/786/output.txt:135,265`). POSIX `sh` is not on Windows `PATH`; test lacks a Windows skip guard. |
| `tests/test_install_script.py::test_linux_good_hash_installs_the_appimage` | **test problem** (upstream) | Same (`sh` not found on Windows; `steps/786/output.txt:282,412`). |
| `tests/test_install_script.py::test_linux_bad_hash_installs_nothing` | **test problem** (upstream) | Same (`sh` not found on Windows; `steps/786/output.txt:429,559`). |
| `tests/test_install_script.py::test_linux_other_arch_is_refused` | **test problem** (upstream) | Same (`sh` not found on Windows; `steps/786/output.txt:574,704`). |
| `tests/test_install_script.py::test_windows_prints_the_msi_link` | **test problem** (upstream) | Same (`sh` not found on Windows; `steps/786/output.txt:719,849`). |

*(Total `FAIL`: **5**, all upstream POSIX shell-script tests; **0** failures in Rust workspace tests, protocol spec tests, or the 43-row Windows QA harness.)*

Also noteworthy from the **86 skipped** Python tests (`steps/786/output.txt:853-891`): most are tagged `issue #63` (ChatGPT provider `os.getuid`, POSIX `0700`/`0600` ACL checks, `/tmp` hardcoding, `Path.home()` ignoring `HOME`, macOS `cmd+delete`/`cmd+=` expectations, Windows `EventLoop` loopback socket pair tripping the no-network guard, and `test_windows_control.py:69`).

---

## 5. Ranked Fix List (No Fixes Applied Yet)

| Priority | Item | Effort | Target Milestone |
|---|---|---|---|
| **P0 (Safety)** | Make `win/input.rs:140,252` sleep cancellable via `stop_event` so Esc-twice interrupts multi-second `wait` immediately. | Small | Before M10 (Drive) |
| **P0 (Safety)** | Cap `win/brain.rs:327` log reader line length (`16 KiB`), cap `win/probe.rs:105,126` window enumeration, and replace `.expect()` spawns (`win/brain.rs:333,415`) with recoverable errors. | Small | M5 / pre-release |
| **P0 (Safety)** | Bound `clients/core/src/transport.rs:83` WS message/frame size + ping-loop deadline, and send a WS Close frame on clean disconnect. | Small | M5 |
| **P0 (Safety)** | Fix `clients/linux/src/{monitor,x11}.rs` unbounded `mpsc` queue & `drain()` (shared workspace hygiene). | Small | Upstream sync / M13 |
| **P0 (Safety)** | Add missing `// SAFETY:` comments in `win/monitor.rs:223`, `win/secrets.rs:197,199`, `win/tray.rs:328,497`, `win/storage.rs:167-186`, `tests/e2e_windows.rs:491`. | Small | M5 |
| **P1 (Core)** | Implement Windows `open` via `ShellExecuteExW` (`App Paths` / Start Menu resolution, safe scheme allow-list, dry-run/Private gate) — fixes `C-01..C-17`. | Medium | M9 / Sync (`open_links.py`) |
| **P1 (Core)** | WASAPI mic capture (`24 kHz` mono PCM16, `40 ms` chunks, bounded buffers) + local Whisper on `127.0.0.1` + Windows `local-stt` wheel audit — unblocks `A-02..A-04`. | Large | M5 |
| **P1 (Core)** | Spoken replies (WinRT `SpeechSynthesizer`, off by default, instant flush on PTT/Esc). | Medium | M6 |
| **P1 (Core)** | Per-monitor transparent click-through overlays (`WDA_EXCLUDEFROMCAPTURE`) + draw overlay & `draw.event` feedback (`TODO(draw)`). | Large | M7–M8 |
| **P1 (Core)** | Popover, 7-step (or synced 3-step) Onboarding w/ consent gate, Settings (7 tabs), real `EDIT` controls, `open` catalog read from brain. | Large | M9 |
| **P1 (Core)** | Drive mode consent + confirmation pill + takeover pause (`TODO(drive)` in `runner.rs`). | Large | M10 |
| **P1 (Core)** | Fix Python brain `mss` default monitor selection (`A-02` picked secondary display 5 instead of primary display 1). | Small | Upstream issue / sync |
| **P2 (Polish)** | Lower `frame::MAX_WIDTH` from `1920` to `1280` (matching macOS/brain) + cache D3D11 staging texture + `FrameArrived` event wait + remove private-mode `.clone()`. | Medium | M7 / Step 4 |
| **P2 (Polish)** | Replace `win/brain.rs:377,409` sleeps with `Condvar::wait_timeout`, remove `.unwrap()` at `win/capture.rs:284,296`, log `ExternalRunning` to stderr. | Small | M5 |
| **P2 (Polish)** | Skip `tests/test_install_script.py` on Windows when `sh` is absent (upstream PR/issue). | Small | Upstream sync / M13 |
| **P2 (Polish)** | History, task book, memory, launch at login, signed opt-in updater, bundled CPython MSI + Windows CI (`build-msi.ps1`). | Large | M11–M13 |

---

## 6. Still Unverified (and Why)

1. **All 5 `FREEFALL_WINDOWS_E2E=1` real-Windows hook/input tests** in `clients/windows/tests/e2e_windows.rs` (require user to keep mouse & keyboard still):
   - `private_background_session_types_and_presses_through_ui_automation`
   - `full_screen_capture_sends_the_primary_display`
   - `the_hooks_see_the_users_escape_twice_and_ignore_the_agents`
   - `drive_holds_are_tracked_released_and_kept_on_the_target`
   - `ptt_and_double_esc_work_while_brain_is_suspended` (added in M4; also measures `max_callback_ns` and records Scenario 6 evidence)
2. **Group D multi-app live actions** (Calculator, Paint, Explorer, file dialogs, Edge, Chrome, VS Code/Electron, Teams): Windows 11 Home has no Windows Sandbox; not run against real desktop apps without explicit approval / VM snapshot.
3. **UAC / elevated foreground window (`Task Manager`) & Esc-twice** — requires manual quiet-desktop check.
4. **Games / DRM / protected windows** — not tested.
5. **Secondary monitor (`\\.\DISPLAY5`, `100%` DPI) capture in Rust `windowsfall.exe`** — only primary `DISPLAY1` (`125%` DPI) verified so far.
6. **Non-US keyboard layout (`en-IN`) `VkKeyScanExW`** — not tested live.
7. **Real cloud provider or local Ollama model run** — no API key configured in CredMan; Ollama not probed.
8. **Live microphone, Hindi/Telugu STT, ONNX Runtime Windows x64/ARM64 wheels** — M5 not built; `.venv` lacks `sounddevice`/`onnxruntime`/`onnx_asr`/`numpy`.
9. **Network drop, screen lock/unlock, sleep/resume, display unplug/replug recovery** — not exercised in this automated pass.
10. **Active-task 10-minute CPU/GPU/handle soak & 8-hour idle soak** — deferred until Step 4 with a VM/Sandbox.
11. **Fresh MSI install/uninstall (`WindowsFall.wxs`) & ARM64 build** — M13 not built yet.
