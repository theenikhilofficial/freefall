# WindowsFall Progress Handoff

> Read this file first before continuing work. Update it at the end of every task.

- **Last updated:** 2026-12-16
- **Repo root:** `D:\wf` (fork `https://github.com/theenikhilofficial/freefall.git`, upstream `https://github.com/walidboulanouar/freefall.git`)
- **Active branch:** `windowsfall` (branched from `main` at `7709dd5`)
- **Current milestone:** **Step 2 PASSED** (original names `freefall-windows` / `freefall-fixture`) → moving to **4 critical audit fixes** from `WINDOWSFALL_AUDIT.md`, then Step 3 Milestone 1 rename.
- **Toolchain verified on this PC (Windows 11 Home Single Language `10.0.26300`, x64):**
  - `git version 2.56.1.windows.2` (`C:\Program Files\Git\cmd\git.exe`)
  - `rustup 1.29.3`, `rustc 1.100.1`, `cargo 1.100.1`, `clippy 0.1.100`, `rustfmt 1.11.0-stable` (`stable-x86_64-pc-windows-msvc`; no `rust-toolchain` file in repo, satisfies `>= 1.85`)
  - Visual Studio Community 2022 `17.14.37906.3` (`Workload.NativeDesktop`, `VC.Tools.x86.x64` MSVC `14.44.35207`, `Windows11SDK.26100` `10.0.26100.0`, `cl.exe` `19.44.35230`)
  - `Python 3.12.10` (`D:\wf\.venv` created with `pip install -e ".[dev]"`)
  - Displays: `\\.\DISPLAY1` primary `(0,0)` `1920×1080` physical (**125% DPI**; unaware query showed `1536×864`) + `\\.\DISPLAY5` `(1920,0)` `1366×768` (**100% DPI**) — mixed-DPI multi-monitor
  - Build output dir: `CARGO_TARGET_DIR=C:\ft`

## Decisions locked
- **GUI stack (final):** **(b) Pure native Rust** (`windows = "=0.62.2"` + Win32 + Direct2D / DirectWrite / DirectComposition, native Win32 `EDIT` controls with `ES_PASSWORD` for text/key inputs, small widget layer mirroring `Theme.swift`/`Components.swift`, `--shot` verification). Built in stages: **tray + simple settings first → overlay → full onboarding**. Do not start GUI work yet.
- **License & branding:** Keep `LICENSE` verbatim (`Copyright (c) 2026 Freefall contributors`). Credit upstream `walidboulanouar/freefall` in README, About box, and installer; unofficial fork. Never use "Skydive" or OpenAI branding.
- **Shared contracts preserved:** Do not rename Python package `freefall`, `protocol/freefall-protocol.v1.json`, `/v1/session`, brain env vars, `freefall-client-core`, `clients/linux/`, or `app/`.
- **`platform_of`:** in Milestone 1, must map both `"freefall-windows"` and `"windowsfall"` to `Some("windows")`, with tests for both.
- **`freefall-brain.cmd`:** confirmed zero references in `src/freefall/`, `app/`, `tests/`, `clients/core/`, `clients/linux/`, `protocol/`, or `.github/`; rename to `windowsfall-brain.cmd` in Milestone 1.
- **`input.audio.end` `pointer` mismatch:** treat `protocol/freefall-protocol.v1.json` and the Python brain as source of truth; do not edit `protocol/`. Upstream issue drafted.
- **Performance, resource & stability budget:** hard requirement (`WINDOWSFALL_PLAN.md` §7).

## What was verified on real Windows (Step 2 — ALL PASSED, zero code fixes needed!)
- **2a. `cargo test --locked --manifest-path clients/Cargo.toml` (`CARGO_TARGET_DIR=C:\ft`):** PASS (`EXIT_CODE=0`)
  - `freefall-client-core`: 22 unit + 6 `brain_e2e` (skipped without `FREEFALL_PYTHON`, then re-run below) + 15 `session_fake` + 3 `spec`
  - `freefall-linux`: 26 unit
  - `freefall-windows`: 41 unit (including both real-Windows `win::probe` tests)
- **2b. `cargo build --locked --release --manifest-path clients/Cargo.toml -p freefall-windows`:** PASS (`EXIT_CODE=0`)
  - `C:\ft\release\freefall-windows.exe` = `1,019,904` bytes (~0.97 MB)
  - `C:\ft\release\freefall-fixture.exe` = `126,464` bytes (~123 KB)
- **2c. Real Python brain + `--fake` dry-run + real-brain Rust tests:** PASS
  - `D:\wf\.venv\Scripts\python.exe -m freefall.cli serve --provider fake:demo --decider local` + `C:\ft\release\freefall-windows.exe --fake --text "show me a dry run"` → 5/5 commands `ok=true`, `say: This is a dry run...`, `CLIENT_EXIT=0`
  - `FREEFALL_PYTHON=D:\wf\.venv\Scripts\python.exe`: `brain_e2e.rs` **6/6 passed** (`1.88s`), `brain_platform.rs` **1/1 passed** (`0.28s`, brain plans `ctrl` for `platform: "windows"`)
- **2d. `e2e_windows` (`FREEFALL_WINDOWS_E2E=1`, one test per process):** ALL 4/4 PASSED
  - `full_screen_capture_sends_the_primary_display` (`0.23s`): display 1 `[0.0, 0.0, 1920.0, 1080.0]`, JPEG `1920x1080`
  - `private_background_session_types_and_presses_through_ui_automation` (`1.99s`): typed `"hello from freefall"` via `ax-value`, pressed button via `ax-press`, fixture saw press, password secret never appeared in any tree
  - `the_hooks_see_the_users_escape_twice_and_ignore_the_agents` (`0.61s`): tagged agent Esc ignored, untagged Esc twice → `Decision::KillAll`
  - `drive_holds_are_tracked_released_and_kept_on_the_target` (`0.14s`): Shift held & released, off-target click refused (`off_target_window`)
- **2e. Real Win11 packaged Notepad (`11.2609.11.0`):**
  - Full-screen dry-run (`fake:demo`): PASS (`5/5 ok=true`, `EXIT=0`)
  - `--private notepad` dry-run (`fake:demo`): PASS (`5/5 ok=true`, `EXIT=0`)
  - Read-only probe: verified `platform: "windows"`, `region: [62, 152, 1442, 749]` (`scale: 1.0`, physical pixels), 32 UIA elements
  - Real background mode (scripted loopback server): pressed `Add New Tab` (`via: "ax-press"`, `ok: true`) to open a fresh blank `Untitled` tab without touching restored `opencode.ps1`, typed `"hello from freefall"` into `Text editor` (`role=document`, `via: "ax-value"`, `ok: true`), UIA status bar changed `0 characters` → `19 characters`, cursor unchanged `(686, 366)` → `(686, 366)` (`MOVED: False`), `CLIENT_RC=0`

## Real-Windows behaviors observed (Step 2)
- **Per-monitor DPI v2 works:** Primary `1920×1080` at 125% scaling reports `[0.0, 0.0, 1920.0, 1080.0]` physical pixels to `freefall-windows` (vs `1536×864` to unaware queries).
- **Win11 packaged Notepad (`11.2609.11.0`):** restores previous tabs on launch (`opencode.ps1` was untouched/unmodified); `Text editor` exposes `role=document` and supports `ValuePattern.SetValue` (`ax-value`) natively without moving the cursor.
- **Minor transport catch:** `WsTransport` drops the TCP socket on exit without sending a WebSocket Close frame (Python `websockets` logs `ConnectionClosedError: no close frame received or sent`).
- **Still unverified on real Windows:** secondary monitor (`\\.\DISPLAY5`, 100% DPI) capture, elevated/UAC foreground window Esc-twice behavior, non-US keyboard layout `VkKeyScanExW`, real-model (cloud or Ollama) dry-run, MSI build/install (`build-msi.ps1`), `--mode drive` end-to-end through `runner.rs` (intentionally refused today), and Step 4 soak/measurement/failure-injection suites.

## Next step
Fix the **4 critical findings from `WINDOWSFALL_AUDIT.md`**, one commit each with regression tests (+ full workspace `cargo test --locked` with `FREEFALL_PYTHON` after `clients/core` changes):
1. Bounded hook queue in `clients/windows/src/win/monitor.rs`
2. Esc-twice detected inside hook thread with atomics + stop event
3. UIA walk wall-clock deadline + cancellation + `IUIAutomation2` timeouts in `clients/windows/src/win/ax.rs`
4. Bounded session `log`/`said`/`labels`/`results` rings in `clients/core/src/session.rs`
Then Step 3 Milestone 1 (WindowsFall rename).
