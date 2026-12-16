# WindowsFall Progress Handoff

> Read this file first before continuing work. Update it at the end of every task.

- **Last updated:** 2026-12-16
- **Repo root:** `D:\wf` (fork `https://github.com/theenikhilofficial/freefall.git`, upstream `https://github.com/walidboulanouar/freefall.git`)
- **Active branch:** `windowsfall` (branched from `main` at `7709dd5`, tracking `origin/windowsfall`, re-authored to `237396861+theenikhilofficial@users.noreply.github.com`)
- **Current milestone:** **Item B + Live PTT Voice Loop (`f8bb1ac`) built & gated in `C:\wftest\WindowsFall`; ready for user live test** — `ff5d74f` (`clients/core` STT resolver + `run_audio_with_output`), `f8bb1ac` (`clients/windows` live `Ctrl+Space` PTT capture/upload + auto `gemini:<model>` / `whisper:small` STT + Status Card feedback). Full gate green (`64` core + `18` `session_fake` + `3` `spec` + `6` `brain_e2e` + `27` linux + `71` windowsfall + `1` `brain_platform` + `5` `e2e_windows` + `2` `theme_guard`, `cargo deny ok`, `10` protocol `pytest`). Portable build `C:\wftest\WindowsFall-portable-x64.zip` (`106,655,322` B, SHA-256 `583960729B748B4F788BCF7A84BD1E3D4CC9F2E36E5DBEFCB3F3B028CB0CCC8B`, leak scan `10,401` files = `0` hits). **Waiting for user to Quit old `D:\wf\dist\WindowsFall\windowsfall.exe` (`PID 36368`) and run `C:\wftest\WindowsFall\windowsfall.exe`.**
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

## Critical audit fixes committed (Step 4, Item 1 top 4)
1. **`ec9f1e8`** — `fix(windows): bound low-level hook event queue` (`clients/windows/src/hooks.rs`, `src/win/monitor.rs`): replaced unbounded `mpsc::channel()` with `EventQueue` (`MAX_QUEUE_LEN = 256`, drop oldest), reset `LOST` on `start()`, joined hook thread on `Drop`. Regression test: `hooks::tests::event_queue_is_bounded_and_drops_oldest`. Verified `fmt`, `clippy -D warnings`, 42/42 unit, real-Windows hook e2e (`0.61s`).
2. **`17b2506`** — `fix(windows): detect Esc twice in hook thread with atomics and stop event` (`clients/windows/Cargo.toml` added `Win32_Security` feature gate on already-pinned `windows = "=0.62.2"` for `CreateEventW`, `hooks.rs`, `win/monitor.rs`, `tests/e2e_windows.rs`): lock-free `AtomicKillSwitch` evaluated inside the hook callback + manual-reset `StopEvent` (`SetEvent` immediately on Esc twice or hook loss) + `Monitor::is_stopped()` / `wait_for_stop()` / `stop_event()` + queue-overflow fail-safe in `drain()`. Regression tests: `atomic_kill_switch_ignores_agent_esc_and_triggers_on_user_double_esc`, `atomic_kill_switch_survives_event_queue_flood`, plus real-Windows `StopEvent` assertions in `e2e_windows.rs`. Verified `fmt`, `clippy -D warnings`, 44/44 unit, real-Windows hook e2e (`0.41s`). *(First attempt hit `Interrupt` events from active desktop mouse movement; re-run on quiet desktop passed.)*
3. **`b99c056`** — `fix(windows): add deadline, cancellation, and UIA2 timeouts to tree walk` (`clients/windows/src/uia.rs`, `src/win/ax.rs`): `MAX_WALK_MS = 1_500`, `MAX_VALUE_READS = 150`, `check_walk()` fail-closed check before every window/child/value read, `IUIAutomation2` `TransactionTimeout = 1000 ms` + `ConnectionTimeout = 1000 ms`, `set_cancel()`/`cancel_handle()` clearing `store`/`last` on error. Regression tests: `uia::tests::walk_limit_stops_on_deadline_or_cancellation`, real-Windows `win::ax::tests::cancelled_walk_fails_closed_immediately`. Verified `fmt`, `clippy -D warnings`, 46/46 unit, real-Windows `private_background_session_types_and_presses_through_ui_automation` (`1.61s`).
4. **`1be195e`** — `fix(core): bound session log, said, labels, and results rings` (`clients/core/src/session.rs`, `tests/session_fake.rs`): converted `log`, `said`, `labels`, `results` from unbounded `Vec` to bounded `VecDeque` rings (`MAX_LOG_ENTRIES = 256`, `MAX_SAID_ENTRIES = 64`, `MAX_LABEL_ENTRIES = 64`, `MAX_RESULTS = 512`, drop oldest). Regression test: `session_rings_are_bounded_and_drop_oldest`. Verified full workspace with `FREEFALL_PYTHON=D:\wf\.venv\Scripts\python.exe`: `fmt`, `clippy --workspace --all-targets -D warnings`, and `120/120` tests (`22` core unit + `6` `brain_e2e` + `16` `session_fake` + `3` `spec` + `26` linux unit + `46` windows unit + `1` `brain_platform`).

## Milestone 1 — WindowsFall rename (COMPLETE & VERIFIED)
- **Renamed product surfaces (shared contracts preserved):**
  - Crate & binary: `freefall-windows` → `windowsfall` (`windowsfall.exe`, `CLIENT_NAME = "windowsfall/0.1"`), description crediting upstream Freefall (unofficial fork).
  - Fixture binary: `freefall-fixture` → `windowsfall-fixture` (`WindowsFallFixture` / `WindowsFall Fixture`).
  - Thread & text updates: `windowsfall-input-monitor`, `lib.rs` disclosure, `keys.rs` doc/error (line 5 upstream attribution kept), `winlist.rs` test, `tests/brain_platform.rs`, `tests/e2e_windows.rs` (kept `FREEFALL_WINDOWS_E2E`, `FREEFALL_PYTHON`, `FREEFALL_FAKE_SCRIPT_FILE`).
  - Core compatibility: `clients/core/src/protocol.rs` `platform_of` maps **both** `"windowsfall"` and legacy `"freefall-windows"` → `Some("windows")`, rejecting `"windowsfall-evil"` and `"freefall-windows-evil"`; `tests/session_fake.rs` tests both send `platform: "windows"`; `tests/spec.rs`, `src/{lib,runner,session}.rs` docs updated.
  - Packaging: `Freefall.wxs` → `WindowsFall.wxs` (fresh `UpgradeCode="36415D47-23DB-4980-9F9F-B4240D700DE3"`, fresh `PathEntry` `Guid="55B25F62-8AAF-4C70-BE81-6C5F1FA08502"`, `Name="WindowsFall"`, `Manufacturer="WindowsFall (unofficial, based on Freefall)"`, `WindowsFallPath`); `freefall-brain.cmd` → `windowsfall-brain.cmd` (kept `-m freefall.cli serve %*`); `build-msi.ps1` (`WindowsFall-$Version-x64.msi`, `--remap-path-prefix=$Root=windowsfall`).
  - Docs/CI/Makefile: `clients/windows/README.md` (with upstream credit/disclaimer), `Makefile:107`, `clients/MONOREPO.md`, `.github/workflows/ci.yml:130`, `.github/workflows/release.yml:6,165,169`.
  - `clients/Cargo.lock`: updated solely to rename `freefall-windows` → `windowsfall` (zero unrelated dependency bumps).
  - Created `WINDOWSFALL_ACCEPTANCE.md` with all 10 scenarios honestly marked `NOT RUN` (partial prior evidence noted).
- **Verified on real Windows 11:**
  - Stray-reference scan clean (remaining hits strictly legacy `platform_of` tests, `clients/linux/`, and shared `FREEFALL_*` env vars).
  - `cargo fmt --manifest-path clients/Cargo.toml --all -- --check`: PASS.
  - `cargo clippy --locked --manifest-path clients/Cargo.toml --workspace --all-targets -- -D warnings`: PASS.
  - `cargo test --locked --manifest-path clients/Cargo.toml` (`FREEFALL_PYTHON=D:\wf\.venv\Scripts\python.exe`): PASS (`22` core unit + `6` `brain_e2e` + `16` `session_fake` + `3` `spec` + `26` linux unit + `46` windows unit + `1` `brain_platform` = `120/120` tests; note `session_fake` + `windowsfall` re-verified after `cargo fmt`).
  - `D:\wf\.venv\Scripts\python.exe -m pytest -p no:cacheprovider tests/test_protocol_spec.py`: PASS (`10/10` in `0.87s`).
  - `cargo build --locked --release --manifest-path clients/Cargo.toml -p windowsfall`: PASS (`windowsfall.exe` = `1,014,784` bytes, `windowsfall-fixture.exe` = `126,464` bytes).
  - `e2e_windows` (`FREEFALL_WINDOWS_E2E=1`, one test per process, against `windowsfall-fixture`): **4/4 PASS** (`full_screen_capture_sends_the_primary_display` `0.24s` `1920x1080`, `private_background_session_types_and_presses_through_ui_automation` `1.19s`, `drive_holds_are_tracked_released_and_kept_on_the_target` `0.16s`, `the_hooks_see_the_users_escape_twice_and_ignore_the_agents` `0.43s` — passed on quiet desktop after initial run caught active mouse `Interrupt` events).
  - Live `windowsfall.exe --fake --text "show me a dry run"` against loopback `fake:demo` brain: PASS (`CLIENT_EXIT=0`, `ELAPSED_MS=130`, `5/5 ok=true`).
- **Measured process snapshot (M1 headless one-shot CLI — no daemon/tray yet):**
  - During `windowsfall.exe --fake --text "show me a dry run"` at `t=2ms`: `PrivateBytes=1,486,848` (~1.42 MB), `WorkingSet=7,708,672` (~7.35 MB), `Handles=115`, `Threads=5`, `CpuSec=0.0156`, exited cleanly in `130 ms`.
  - Persistent 5-minute idle CPU/handle/thread measurement does **not** apply yet because M1 is a one-shot CLI with no background tray/daemon; persistent idle measurement begins in **M3**.
  - Capture and microphone when idle: N/A in M1 (no persistent process; microphone capture doesn't exist until M5; capture stops when the CLI run exits).
- **Not run / missing tools:**
  - `cargo deny`: **`cargo-deny 0.22.3`** installed later (see M2 below).
  - MSI build/install (`build-msi.ps1` / `WindowsFall.wxs`) not executed yet (scheduled for M13).
  - Linux-target compile/e2e not run on Windows (only `freefall-linux` unit tests ran).
  - Real cloud/Ollama model run, second monitor (`\\.\DISPLAY5`), elevated/UAC foreground Esc-twice, non-US keyboard layout `VkKeyScanExW`, Drive mode via `runner.rs`, and Step 4 soak/failure-injection remain unverified.

## Milestone 2 — Credential Manager + `settings.json`/config (COMPLETE & VERIFIED)
- **Toolchain added:** `cargo-deny 0.22.3` installed via `cargo install cargo-deny --locked` (not in `winget`). With `C:\Program Files\Git\cmd` on `PATH`: `cargo deny --manifest-path clients/Cargo.toml check` → **`advisories ok, bans ok, licenses ok, sources ok`** (`DENY_RC=0`). Zero policy edits needed.
- **Push status:** Resolved using the GitHub `noreply` email (`237396861+theenikhilofficial@users.noreply.github.com`); all commits after `7709dd5` re-authored and pushed to `origin/windowsfall` (never `upstream`).
- **Changes (zero new crates; only 3 official feature flags on pinned `windows = "=0.62.2"`):**
  - `clients/core/src/secrets.rs`: `KEY_PREFIX = "WindowsFall/"`, `KNOWN_KEY_NAMES`, `validate_key_name`, `credential_target`, `SecretValue` (redacted `Debug`, no `Display`/`Serialize`/`Clone`, volatile zero on `Drop`), `KeyStore` trait, `FakeKeyStore` (zeroes on `Drop`, names-only `Debug`), `child_environment` (`FREEFALL_APP_KEYS` names only, `FREEFALL_EXIT_WITH_APP=1`, `PYTHONUNBUFFERED=1`), pure-Rust `redact` (explicit secrets `>= 8` chars + `Bearer`/`Basic`/`sk-`/`AIza`/query params), `looks_like_secret_value`.
  - `clients/core/src/session.rs`: `push_log` routes every `Client::log` entry through `secrets::redact`; regression test `session_log_redacts_secret_shapes_in_brain_errors_and_confirms`.
  - `clients/core/src/settings.rs`: versioned `Settings` (`schema_version = 1`, safe defaults: `Demo`, `dry-run`, `speak_replies = false`, `disclosure_accepted = false`, loopback `brain_url`), unknown non-secret fields preserved in `extra`, recursive rejection of key-like field names (`api_key`, `apiKey`, `secret`, `token`, `password`, `credential`, `OPENAI_API_KEY`, etc. — allowing `hotkey`, `keyboard_layout`, `ptt_shortcut`) and secret-shaped values without echoing values in errors or `Debug`, `write_atomic` (unique `create_new` sibling temp + `sync_all` + `rename` + cleanup on error).
  - `clients/windows/Cargo.toml`: added `Win32_Security_Authorization`, `Win32_Security_Credentials`, `Win32_System_Console` on pinned `windows = "=0.62.2"`.
  - `clients/windows/src/win/secrets.rs`: `CredentialStore` (`CredWriteW`/`CredReadW`/`CredDeleteW`/`CredEnumerateW` under `WindowsFall/<NAME>`, `CRED_PERSIST_LOCAL_MACHINE`, 2560-byte cap, volatile buffer wipe) + `read_secret_stdin` (disables `ENABLE_ECHO_INPUT` on interactive consoles with `EchoGuard` restore).
  - `clients/windows/src/win/storage.rs`: `data_dir()` / `settings_path()` (`%LOCALAPPDATA%\WindowsFall\settings.json`) and `ensure_private_dir()` applying protected current-user-only NTFS DACL (`D:P(A;OICI;FA;;;<USER_SID>)`).
  - `clients/windows/src/keys_cli.rs` + `clients/windows/src/lib.rs`: `windowsfall keys set|status|delete [NAME]` (refuses key in argv, reads stdin without echo, prints only `saved`/`present`/`absent`/`deleted`).
- **Tests touching real Credential Manager / filesystem (none touch mouse, keyboard hooks, or screen):**
  - `win::secrets::tests::real_credential_manager_round_trips_throwaway_target_and_deletes_it` (creates and deletes `WindowsFall/TEST_<pid>_<nanos>`).
  - `win::storage::tests::ensure_private_dir_sets_protected_current_user_only_dacl` (creates and deletes `%TEMP%\windowsfall-dacl-test-*`, verifies `D:P`, current SID present, no `WD`/`BU`).
  - `windowsfall.exe keys set|status|delete TEST_CLI_<pid>` smoke test (piped stdin, deleted in `finally`, `LEAK_DETECTED=FALSE`).
- **Verified on real Windows 11:**
  - `cargo fmt --manifest-path clients/Cargo.toml --all -- --check`: PASS.
  - `cargo clippy --locked --manifest-path clients/Cargo.toml --workspace --all-targets -- -D warnings`: PASS.
  - `cargo test --locked --manifest-path clients/Cargo.toml` (`FREEFALL_PYTHON=D:\wf\.venv\Scripts\python.exe`): **134/134 PASS** (`32` core unit + `6` `brain_e2e` + `17` `session_fake` + `3` `spec` + `26` linux unit + `49` windows unit incl. real CredMan & DACL + `1` `brain_platform`; `e2e_windows` skipped without `FREEFALL_WINDOWS_E2E=1`).
  - `cargo deny --manifest-path clients/Cargo.toml check`: PASS (`advisories ok, bans ok, licenses ok, sources ok`).
  - `D:\wf\.venv\Scripts\python.exe -m pytest -p no:cacheprovider tests/test_protocol_spec.py`: **10/10 PASS** (`0.48s`).
  - Release build: PASS (`C:\ft\release\windowsfall.exe` = `1,043,968` bytes).
  - Real `windowsfall.exe keys` smoke test: `set` (`0`), argv refusal (`2`), `status <name>` (`present`), `status` (all 5 known keys `absent`), `delete` (`deleted`), `status <name>` (`absent`), `LEAK_DETECTED=FALSE`.
- **Measured process snapshot (M2 one-shot CLI — no daemon/tray yet):**
  - `windowsfall.exe keys status`: `Exit=0`, `ElapsedMs=18`, `PrivBytes=1,306,624` (~1.25 MB), `WS=6,205,440` (~5.92 MB), `Handles=86`, `Threads=4`, `CpuSec=0.0156`.
  - Persistent 5-minute idle measurement starts in **M3** (tray + brain manager). Capture/mic when idle: N/A (not running).
- **Not run in M2:** `e2e_windows` (unchanged capture/UIA/hooks/input code; skipped until user requests desktop test with mouse still), `build-msi.ps1` (M13), real brain launch with CredMan key (M3).

## Milestone 3 — Brain process manager + tray icon (COMPLETE & VERIFIED)
- **Git push blocker resolved (Option B):**
  - Local safety branch `backup-before-reauthor` created (not pushed).
  - Repo `user.email` set to `237396861+theenikhilofficial@users.noreply.github.com` (`user.name` kept `theenikhilofficial`).
  - Re-authored all 13 commits after upstream `7709dd5`; `git diff backup-before-reauthor HEAD` was empty; pushed to `origin/windowsfall` (`07aa5dc`, never `upstream`).
  - Removed the personal email note from `WINDOWSFALL_PROGRESS.md` in `fffa04d` (pushed); `git grep -n -i "gmail"` now shows only upstream Gmail-app hits in `src/freefall/safety/gate.py` and `tests/test_app_notes.py`.
- **Changes (zero new crates; 3 official feature flags on pinned `windows = "=0.62.2"`):**
  - `clients/core/src/brain.rs`: `PROVIDERS` catalog + `brain_spec`, `loopback_host_port`, `discover_python` (bundled `<install>\brain\python\python.exe` first, then `.venv\Scripts\python.exe` walking `cwd` and `exe_dir` ancestors, flags `-I -B -u -m freefall.cli serve ...`, zero keys on argv, never falls back to `PATH`), `explain_startup_failure`, `RestartPolicy` (`1s` base, `30s` cap, `±20%` jitter, `max_restarts = 5`, `60s` stable reset) + `supervise_loop` with `Clock`/`SupervisedChild` fakes, `LogRotator` (`2 MiB`, `3` files, `7 day` age cap, redacted), `TrayState` (`Idle`/`Listening`/`Thinking`/`Acting`/`Paused`, 127-char redacted tooltip).
  - `clients/windows/Cargo.toml`: added `Win32_System_Diagnostics_ToolHelp`, `Win32_System_JobObjects`, `Win32_UI_Shell`.
  - `clients/windows/src/win/brain.rs`: `JobObject` (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`), `CREATE_NO_WINDOW`, `is_port_listening` (leaves external process alone without pushing keys), `CredentialStore` read of `KNOWN_KEY_NAMES` passed strictly via `child_environment`, stdin exit-with-app pipe, redacted rotating `%LOCALAPPDATA%\WindowsFall\logs\brain.log` (protected user-only DACL), `BrainSupervisor` background restart thread.
  - `clients/windows/src/win/tray.rs`: `SingleInstance` (`Local\WindowsFall.SingleInstance` mutex), 5 procedural 16×16 ARGB state `HICON`s drawn in code (`CreateDIBSection` + `CreateIconIndirect`, no downloads), hidden window + `Shell_NotifyIconW` on dedicated thread with **zero `SetTimer` polling**, right-click menu (`Stop`, `Quit`, disabled state header), full handle cleanup on every path.
  - `clients/windows/src/lib.rs`: `windowsfall tray` (and `--tray`) wiring `SingleInstance`, `Settings`, `Monitor` (Esc-twice hook thread), `TrayHandle`, and `BrainSupervisor`. Blocks on `StopEvent` / `Condvar` (`1 s` max wait, no spin after Esc-twice).
- **Verified on real Windows 11:**
  - `cargo fmt --manifest-path clients/Cargo.toml --all -- --check`: PASS.
  - `cargo clippy --locked --manifest-path clients/Cargo.toml --workspace --all-targets -- -D warnings`: PASS (fixed `while let` in `win/tray.rs` and `cwd`-ancestor walk in `discover_python`).
  - `cargo test --locked --manifest-path clients/Cargo.toml` (`FREEFALL_PYTHON=D:\wf\.venv\Scripts\python.exe`): **143/143 PASS** (`37` core unit + `6` `brain_e2e` + `17` `session_fake` + `3` `spec` + `26` linux unit + `53` windows unit incl. `single_instance`, `tray_starts_updates_states_dispatches_stop_and_cleans_up`, `port_already_in_use_returns_external_without_killing_it`, and `brain_starts_with_secret_redacted_and_stop_works_even_when_suspended` in `1.02s` + `1` `brain_platform`).
  - `cargo deny --manifest-path clients/Cargo.toml check`: PASS (`advisories ok, bans ok, licenses ok, sources ok`).
  - `D:\wf\.venv\Scripts\python.exe -m pytest -p no:cacheprovider tests/test_protocol_spec.py`: **10/10 PASS** (`0.50s`).
  - Release build: PASS (`C:\ft\release\windowsfall.exe` = `1,356,800` bytes).
  - Single-instance check: second `windowsfall.exe tray` exited `rc=1` with `WindowsFall is already running.`.
  - Job Object kill-on-close check: force-killing `windowsfall.exe` (`Stop-Process -Force`) terminated **all 3** child/grandchild processes (venv stub `python.exe` + `conhost.exe` + real interpreter `python.exe`): `TREE_TOTAL_TRACKED=3`, `SURVIVING_AFTER_KILL=0`, `PORT_BUSY=False`.
  - `brain.log` directory DACL verified: `D:PAI(A;OICI;FA;;;S-1-5-21-2784079124-3240199963-2366040090-1001)` (protected, current user SID only).
- **Measured idle resources (5 minutes, `300.15 s`, `24` logical CPUs, real Windows 11):**
  - `windowsfall.exe tray` (`PID 6208`):
    - Start: `PrivBytes=2,588,672` (~2.47 MB), `WS=13,328,384`, `Handles=217`, `Threads=10`, `CpuSec=0.015625`
    - Mid (150 s): `PrivBytes=2,490,368`, `WS=13,295,616`, `Handles=216`, `Threads=7`, `CpuSec=0.0625`
    - End (300 s): `PrivBytes=2,523,136` (~2.41 MB), `WS=13,500,416`, `Handles=215`, `Threads=8`, `CpuSec=0.078125`
    - Average CPU over `300.15 s`: **`0.0009%`** (`0.0625 s` delta) — well under `< 1%`.
  - Direct child venv stub (`D:\wf\.venv\Scripts\python.exe`, `PID 31440`):
    - Start: `PrivBytes=888,832`, `WS=4,489,216`, `Handles=63`, `Threads=3`, `CpuSec=0`
    - End (300 s): `PrivBytes=892,928`, `WS=4,571,136`, `Handles=63`, `Threads=3`, `CpuSec=0` (`0%` delta)
  - Separate 1 s snapshot of grandchild real interpreter (`python.exe`, `PID 21832`): `PrivBytes=27,557,888` (~26.28 MB), `WS=37,896,192` (~36.14 MB), `Handles=181`, `Threads=6` (300 s CPU delta of grandchild was not separately tracked during the first run).
  - Capture / microphone when idle: **`IDLE_CHECK_CAPTURE_MIC_MODS=NONE`** (no `Graphics.Capture`, `Windows.Media`, `mmdevapi`, or `AudioSes` modules loaded in `windowsfall.exe`).
- **Not run in M3:** live desktop Esc-twice hook test while brain is suspended (held back until user confirms mouse is still), Drive-mode takeover, `build-msi.ps1` (M13).

## Milestone 4 — Push-to-talk + single-Esc + `PointerTolerance` (IMPLEMENTED; live hook proof pending quiet desktop)
- **Pre-M4 checks on `285c719`:** `git branch -D backup-before-reauthor` done; `cargo deny check` ok; `clippy -D warnings` ok; `143/143` workspace tests ok; `10/10` protocol pytest ok.
- **Differences noted vs `Safety.swift`:**
  - `Safety.swift` carries `flagsChanged`, `mouseDrag`, and `x`/`y` directly on `ObservedInput`; `clients/core/src/safety.rs` keeps `UserEvent` fields unchanged (avoiding edits to `clients/linux/`) and adds `observe_at(e, pos, agent_busy)` + `last_user_input()` / `idle_for(now)`. On Windows `WH_KEYBOARD_LL` delivers modifiers as `KeyDown`/`KeyUp` and drags as `MouseMove`.
  - `PointerTolerance` values match `Safety.swift` identically: `Sensitive` (`2` / `0.25s` / `0px`), `Standard` default (`3` / `0.25s` / `0px`), `Assistive` (`3` / `0.5s` / `48px` straight-line, count-only fallback without coords), `effective(Mode::Background) == Standard`.
- **Changes (zero new crates; 1 official feature flag `Win32_System_Registry` on pinned `windows = "=0.62.2"`):**
  - `clients/core/src/ptt.rs`: `PttBinding` (`Ctrl+Space` default, `Ctrl+Shift+Space` fallback, requires modifier or `F1`–`F12`), explicit swallow policy (modifiers & unrelated keys/typing/`Ctrl+C`/`Ctrl+V` ALWAYS pass through; only matching trigger key chord and its auto-repeats/release are swallowed), `PttStateMachine` (ignores `EVENT_TAG`, ignores repeat, handles modifier-first release, focus loss, `60 s` stuck-key timeout), `check_ptt_conflicts` (`HKCU\Keyboard Layout\Toggle` + CJK IME fallback), `SingleEscHandler` stubs (`clear_drawings`, `stop_speech`).
  - `clients/core/src/safety.rs` & `settings.rs`: `PointerTolerance`, `observe_at`, `pointer_tolerance` setting (default `standard`), `ptt_shortcut` validated via `PttBinding::parse`.
  - `clients/windows/src/hooks.rs`: lock-free, allocation-free `AtomicPttDetector` (`PTT_FLAG_DOWN`/`UP`/`TIMEOUT`/`FOCUS_LOST`).
  - `clients/windows/src/win/monitor.rs`: `detect_ptt_conflicts` (`RegGetValueW` + `GetKeyboardLayoutList`), `start_with_ptt`, zero-alloc / `try_lock()` non-blocking hook callbacks with `MAX_CALLBACK_NS` timing, atomic `SINGLE_ESC_COUNT` handled off-thread, auto-reset `wake_event`, off-thread `poll_ptt()` enforcing `60 s` timeout and foreground-window focus-loss release.
  - `clients/windows/src/lib.rs`: `windowsfall tray` runs conflict check, enables PTT, flips tray state to `Listening` while held (no audio yet — M5), runs single-Esc stub off-thread.
  - `clients/windows/tests/e2e_windows.rs`: added `ptt_and_double_esc_work_while_brain_is_suspended` (gated behind `FREEFALL_WINDOWS_E2E=1`; **not run yet** until user confirms mouse/keyboard are still).
- **Verified on real Windows 11:**
  - `cargo fmt --check`: PASS.
  - `cargo clippy --locked --workspace --all-targets -- -D warnings`: PASS (fixed 1 `if_same_then_else` in `win/monitor.rs`).
  - `cargo test --locked` (`FREEFALL_PYTHON`): **150/150 PASS** (`42` core unit + `6` `brain_e2e` + `17` `session_fake` + `3` `spec` + `26` linux unit + `55` windows unit incl. `detect_ptt_conflicts_reads_windows_state` → `effective=Ctrl+Space fell_back=false warnings=[]` + `1` `brain_platform`).
  - `cargo deny --manifest-path clients/Cargo.toml check`: PASS (`advisories ok, bans ok, licenses ok, sources ok`).
  - `pytest tests/test_protocol_spec.py`: **10/10 PASS** (`1.03s`).
  - Release build: `C:\ft\release\windowsfall.exe` = `1,381,888` bytes.
- **Measured 5-minute idle table (`300.15 s`, `24` logical CPUs, tray + PTT `Ctrl+Space` + brain up):**
  - `windowsfall.exe tray` (`PID 16720`): `PrivBytes` `2,633,728` → `2,592,768` → `2,600,960`; `WS` `14,188,544` → `14,123,008` → `14,254,080`; `Handles` `218` → `217` → `216`; `Threads` `10` → `9` → `9`; `CpuSec` `0.0625` → `0.390625` → `0.640625` (**avg `0.008%`**).
  - Direct child `.venv\Scripts\python.exe` stub (`PID 6516`): `PrivBytes` `884,736` → `888,832` → `892,928`; `Handles/Threads` `63/3` flat; **avg `0%`**.
  - Grandchild real `python.exe` brain (`PID 4740`): `PrivBytes` `26,992,640` → `26,955,776` → `26,927,104`; `WS` `37,462,016` → `37,421,056` → `37,531,648`; `Handles` `181` → `181` → `180`; `Threads` `6` → `5` → `4`; `CpuSec` `0.234375` flat (**avg `0%`**).
  - `IDLE_CAPTURE_MIC_MODS=NONE`, `CLEANUP_PORT_BUSY=False`.
- **Pending user quiet-desktop window:** run `FREEFALL_WINDOWS_E2E=1` `ptt_and_double_esc_work_while_brain_is_suspended` to measure `max_callback_ns`, verify PTT down/up + tagged-key ignore + Esc-twice kill with suspended brain (Scenario 6).

## Optional phase (gated — NOT started)
- **Gate:** Do **not** start until all 10 scenarios in `WINDOWSFALL_ACCEPTANCE.md` are marked **PASS** **and** the user explicitly says `"start optional phase"`.
- **Scope (WindowsFall-only extra, not macOS parity):**
  - Client-side double finger-snap (or clap) DSP transient detector in the mic stream (no model, no network); off by default, opt-in in Settings and onboarding, mic indicator always visible while listening.
  - Triggers only a push-to-talk style listening turn (and optionally one user-chosen allowed instant command such as `"open <app>"`); never bypasses the safety gate, mode, or confirmations, and never acts on model output by itself.
  - Limits: tunable sensitivity, cooldown, max triggers per minute, no audio stored, idle CPU <= 1% (measured), plus a self-test playing recorded snaps and background noise (music, typing, speech) to report real false-trigger rate.
  - Do not change `protocol/`. Do not build camera, hand-gesture, head-marking, or game-playing features; write a short RFC in `docs/` covering camera frames, consent, privacy, and model cost, then stop.

## Prompt C (gated — NOT started)
- **Gate:** Do **not** start until the user decides the upstream `v0.2.0` sync option (1, 2, or 3).
- **Scope:**
  - **Part A (Blue theme, WindowsFall UI only):** Single OS-neutral theme module (hex/RGB literals forbidden outside theme via grep); light & dark blue palette with computed WCAG AA ratios (`4.5:1` text, `3:1` large text/icons), high-contrast (`SPI_GETHIGHCONTRAST`) + Reduce Motion; show palette table and wait for OK before applying; recolour procedural tray icons + original WindowsFall app icon & companion shape (never copy upstream logo/droplet/assets; never use upstream competitor name or OpenAI branding); add theme acceptance rows to M7–M10.
  - **Part B ("Is it really free" audit):** Repo-wide search for license keys/activation/trials/paywalls/entitlement/telemetry/analytics/upstream update feeds (report every hit with file:line, do not remove third-party terms); draft "Cost and free options" README section with verified current free-tier facts; confirm M12 updater targets user's fork + signing key and stays opt-in.
  - **Part C (QA campaign → `WINDOWSFALL_QA_REPORT.md`):** Repeatable harness + table/JSON output; text + `--voice-file` (live mic BLOCKED until M5), English + `hi`/`te` if supported; instant-command matrix, `open`-app matrix, action matrix by app type, safety/privacy/recovery checks, 10-minute resource check; Drive/stress/multi-app strictly in Windows Sandbox/VM, never send real email, announce hook tests before running. Report first; fix only after approval.

## Prompt T — Full project QA report (COMPLETE; zero product code modified)
- **Full report:** [WINDOWSFALL_QA_REPORT.md](file:///D:/wf/WINDOWSFALL_QA_REPORT.md) + repeatable harness [clients/windows/scripts/qa_windows.ps1](file:///D:/wf/clients/windows/scripts/qa_windows.ps1) (writes gitignored `.scratch/qa/qa_results.{json,md}`).
- **Layer 1 on `2568abd`:** `cargo fmt --check` PASS, `clippy --workspace --all-targets -D warnings` PASS, `cargo test --locked` (`FREEFALL_PYTHON`) **150/150 PASS** (`5` `e2e_windows` returned early without `FREEFALL_WINDOWS_E2E=1`), `cargo deny check` PASS, `tests/test_protocol_spec.py` **10/10 PASS**, release build PASS (`windowsfall.exe` `1,381,888` B, `windowsfall-fixture.exe` `126,464` B). Full brain `pytest -p no:cacheprovider -q -rs`: **`1,497` total (`1,406` passed, `86` skipped, `5` failed)** — all 5 failures are in `tests/test_install_script.py` calling POSIX `sh` on Windows.
- **Layer 2/3 harness (`qa_windows.ps1`):** **`PASS=23 FAIL=0 BLOCKED=20`** (`A`: 1/0/3, `B`: 13/0/0 emitting `control` never `cmd`, `C`: 0/0/17 blocked at `session.rs:487` no `ShellExecuteExW`, `E`: 2/0/0 secret grep 0 hits + Guide mode refusal, `F`: 4/0/0 single instance + idle DLLs `NONE` + Job Object kill-on-close `3→0` + port-in-use left external alive, `G`: 3/0/0 garbage output + kill brain mid-task `20 ms` `rc=1` + missing Private target). Note `A-02` also revealed Python `mss` captured secondary `display 5` (`1366×768 @1x`) instead of primary `display 1`.
- **10-minute idle soak (`600.12 s`, `24` logical CPUs, port `18776`):** `windowsfall.exe tray` (`PID 11420`) avg **`0.0001%`** CPU (`Priv` `2,584,576→2,514,944` B, `H` `218→216`, `T` `10→8`); stub (`PID 7312`) avg **`0%`** (`Priv` `872,448→847,872` B, `H` `63`, `T` `3→2`); brain grandchild (`PID 30788`) avg **`0%`** (`Priv` `27,365,376→27,287,552` B, `H` `181→180`, `T` `6→4`); `CLEANUP_PORT_BUSY=False`.
- **Static review (`Layer 3H`):** documented unbounded/blocking/panic hotspots (`win/input.rs:140,252`, `win/brain.rs:327,333,377,409,415`, `win/capture.rs:99,161,188,284,296,381`, `frame.rs:16`, `win/probe.rs:105,126`, `core/transport.rs:83`, `linux/{monitor,x11}.rs`) and missing `// SAFETY:` comments (`win/monitor.rs:223`, `win/secrets.rs:197,199`, `win/tray.rs:328,497`, `win/storage.rs:167-186`, `tests/e2e_windows.rs:491`).
- **Host note:** Windows 11 Home Single Language `10.0.26300` has **no Windows Sandbox**; `msedge.exe`/`chrome.exe` are in `App Paths` (not `PATH`); `en-IN` layout & `code.cmd`/`ms-teams.exe` present; `firefox`/`winword`/`excel` missing; `.venv` lacks `sounddevice`/`onnxruntime`/`onnx_asr`/`numpy`.

## Quiet-desktop E2E + P0 Safety Fixes (COMPLETE & VERIFIED)
- **Quiet-desktop E2E (`FREEFALL_WINDOWS_E2E=1`, one test per process, before P0 edits):**
  - `private_background_session_types_and_presses_through_ui_automation`: **PASS** (`2.20s`)
  - `full_screen_capture_sends_the_primary_display`: **PASS** (`0.25s`, `display 1 is [0.0, 0.0, 1920.0, 1080.0]`, `frame 1920x1080`)
  - `the_hooks_see_the_users_escape_twice_and_ignore_the_agents`: **FAIL** (`0.31s`, `e2e_windows.rs:361` — saw `[Ignore x6, Interrupt x13]` from residual mouse movement; `assert!(!monitor.is_stopped())` on line 356 **passed**, confirming tagged Esc did not trip the kill switch)
  - `drive_holds_are_tracked_released_and_kept_on_the_target`: **PASS** (`0.15s`)
  - `ptt_and_double_esc_work_while_brain_is_suspended`: **PASS** (`1.25s`) — **`m4 hook proof: signal_ms=81 total_brain_stop_ms=83 max_callback_ns=22600 (22.600 us)`**
- **5 approved P0 safety commits (zero edits to `src/freefall/`, `protocol/`, or `app/`):**
  1. **`43d3142`** — `fix(windows): wake input waits immediately on stop_event and release held keys` (`keys.rs` `drive_cancellable`, `win/input.rs` `wait_cancellable` via `StopEvent`, `win/monitor.rs` `new_for_test`, `win/mod.rs` `backends_with_stop`, `lib.rs` starts `Monitor` before `backends_with_stop`). Tests: `drive_cancellable_stops_on_interrupt_and_releases_held_keys`, `wait_cancellable_wakes_immediately_on_stop_event`.
  2. **`bd139fb`** — `fix(windows,core): cap brain log lines and window lists, handle spawn errors` (`core/brain.rs` `MAX_LOG_LINE_BYTES = 16 KiB` + `read_bounded_line`, `win/brain.rs` bounded reader + `Result`/error status replacing `.expect()` spawns, `winlist.rs` `MAX_TOP_LEVEL_WINDOWS = 4096` / `MAX_CHILD_WINDOWS = 1024` + `push_capped`, `win/probe.rs` `Collector`). Tests: `read_bounded_line_truncates_huge_lines_and_keeps_following_line`, `push_capped_stops_at_limit`.
  3. **`a3b4044`** — `fix(core): bound WS frame size and read deadline, send Close on drop` (`core/transport.rs` `MAX_MESSAGE_BYTES`/`MAX_FRAME_BYTES = 8 MiB`, overall `deadline` around ping/pong loop, `Drop` sends Close frame with `250 ms` write timeout). Tests: `ws_drop_sends_close_frame`, `ws_rejects_oversized_frame`, `ws_recv_deadline_bounds_ping_flood`.
  4. **`57eec23`** — `fix(linux): bound input monitor queue and preserve stop signal under flood` (`linux/monitor.rs` bounded `MAX_QUEUE_LEN = 256` drop-oldest `SignalSender` with latched `stop_pending`, `linux/x11.rs` and `linux/portal_dbus.rs` updated to `monitor::SignalSender`). Test: `queue_is_bounded_drops_oldest_and_preserves_stop` (`27/27` Linux tests pass).
  5. **`4cf5a33`** — `docs(windows): add missing SAFETY comments on unsafe blocks` (`win/monitor.rs`, `win/secrets.rs`, `win/tray.rs`, `win/storage.rs`, `tests/e2e_windows.rs`).
- **Full verification gate on `4cf5a33`:**
  - `cargo fmt --check`: PASS (`FMT_RC=0`)
  - `cargo clippy --locked --workspace --all-targets -- -D warnings`: PASS (`CLIPPY_RC=0`)
  - `cargo test --locked` (`FREEFALL_PYTHON=D:\wf\.venv\Scripts\python.exe`): **`158/158` PASS** (`46` core unit + `6` `brain_e2e` + `17` `session_fake` + `3` `spec` + `27` linux unit + `58` windows unit + `1` `brain_platform`; `5` `e2e_windows` returned early without `FREEFALL_WINDOWS_E2E=1`)
  - `cargo deny check`: PASS (`advisories ok, bans ok, licenses ok, sources ok`)
  - `pytest tests/test_protocol_spec.py`: **10/10 PASS** (`0.75s`)

## First P1 item (NOT built yet — awaiting sync decision)
- **`ShellExecuteExW` `open` launcher (WindowsFall):** deferred until the upstream `v0.2.0` sync option is decided (upstream may already ship `open_links.py` / Windows `open` support).
  - **Key Windows finding to follow when building:** on this PC, `msedge.exe` and `chrome.exe` are **not on `PATH`**; they resolve through the `App Paths` registry keys (`HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\<name>` and `HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\<name>`). The launcher must:
    1. Look up `HKCU` and `HKLM` `App Paths` for the executable name,
    2. Fall back to `ShellExecuteExW` with the name, and
    3. Fail gracefully with a plain error (no hang, no crash) for apps that are not installed.

## Upstream issue drafts (NOT filed)
1. **`input.audio.end` schema vs runtime mismatch (`pointer` field)**
   - **Title:** `protocol: input.audio.end schema forbids pointer field that macOS client and brain send/read`
   - **Details:** `protocol/freefall-protocol.v1.json:123-127` defines `input.audio.end` with `"$ref": "#/$defs/Empty"` (`additionalProperties: false`, `properties: {}`), whereas `app/Sources/FreefallClient/ClientSession.swift:382-385` sends `{"pointer": {"x": ..., "y": ...}}` and `src/freefall/server/session.py:504` reads `d.get("pointer")`. Please confirm whether `v1` should allow an optional `pointer` field or whether new clients should omit it.
2. **Missing WebSocket Close frame on disconnect in Rust `WsTransport`**
   - **Title:** `clients/core: WsTransport drops TCP socket without sending WebSocket Close frame`
   - **Details:** On exit, `clients/core/src/transport.rs` dropped `WebSocket<TcpStream>` without calling `close(None)` + `flush()`, causing Python `websockets` to log `ConnectionClosedError: no close frame received or sent`. *(Fixed locally in WindowsFall fork commit `a3b4044` with a `Drop` impl + `250 ms` write timeout + loopback unit test.)*
3. **Python `mss` capture picks secondary display instead of primary on Windows**
   - **Title:** `capture(windows): mss defaults to secondary display (5) instead of primary display (1) on multi-monitor Windows`
   - **Environment:** Windows 11 Home Single Language `10.0.26300` (x64); `\\.\DISPLAY1` primary `1920×1080` physical (**125% DPI**), `\\.\DISPLAY5` secondary `1366×768` (**100% DPI**).
   - **Repro:**
     ```powershell
     .venv\Scripts\python.exe -m freefall.cli run --voice-file qa-open-notepad.wav --provider fake:demo --dry-run
     ```
   - **Observed output:**
     ```text
     [  0.000] freefall 0.1.0 | mode=dry-run (nothing is injected) | session 20261216-152339-f386a9
     [  0.016] capture: mss display 5 1366x768 px @1x, <= 1280 px, 4 fps max, change-gated
     ```
   - **Expected:** Capture should default to the primary monitor (`\\.\DISPLAY1`, `1920×1080`), matching `windowsfall` (`EnumDisplayMonitors` sorts `MONITORINFOF_PRIMARY` first). Note: `\\.\DISPLAY1` also uses 125% scaling while `\\.\DISPLAY5` is 100%, so any monitor-index assumption between `mss` and Win32 should be checked.
4. **`local_speech.py` ignores `FREEFALL_SPEECH_LANGUAGE` for `whisper:small` and `whisper:turbo`**
   - **Title:** `audio: local_speech.py omits language hint for whisper:small and whisper:turbo`
   - **Details:** `src/freefall/audio/local_speech.py:132,158,322` defines `languages=()` for `whisper:small` and `whisper:turbo`, so `self.options = {}` and `FREEFALL_SPEECH_LANGUAGE` / `--stt-language` is silently ignored for Whisper models, even though `onnx_asr`'s `WhisperHf.recognize_batch` accepts `language="te"` (or any Whisper code). Passing an optional preferred language when `FREEFALL_SPEECH_LANGUAGE` is set (and falling back to auto-detect when unset) would avoid mis-detection on non-English commands.

## Hook E2E Root-Cause Check (Item 0 — NO M4 regression)
- Re-ran `the_hooks_see_the_users_escape_twice_and_ignore_the_agents` twice on HEAD: both failed at `e2e_windows.rs:361` with `[Ignore x4, Interrupt x4, Ignore x2, Interrupt x20+]` (real hardware mouse-motion stream arriving during the 300 ms window; `assert!(!monitor.is_stopped())` on line 356 passed).
- Compared against detached worktree at M3 (`285c719`): `M3_RC=0` (`0.47s`).
- Ran 10 s raw `WH_MOUSE_LL`/`WH_KEYBOARD_LL` probe: **0** phantom mouse events (only the 8 injected Esc events from the concurrent `285c719` run).
- Re-ran HEAD immediately afterwards: **`HEAD_RC=0` (`0.41s`)**.
- **Root cause:** `CLOCK.get_or_init(Instant::now)` is intact at `win/monitor.rs:270`; **no M4 regression**. Line 361 uses `Standard` tolerance (3 moves = `Interrupt`, any distance) over `Monitor::drain()`, making the test sensitive to any micro-motion during the 300 ms wait. Proposed tolerance-aware diff NOT committed yet (awaiting approval).

## Prompt Blue — Cobalt Blue & White Theme (COMPLETE & VERIFIED)
- **Approved decisions:** Candidate A (**Cobalt `#1D4ED8` light / `#60A5FA` dark**); `done` = primary blue + check glyph (not green); `paused` = calm slate + pause bars (not amber); `confirm` = deep indigo (`#4338CA` / `#A5B4FC`); `warning` (`#92400E` / `#FBBF24`) strictly reserved for rare safety notices (e.g. elevated UAC window warning); `error` = red + `!`. Original motif: **falling cursor arrow with a short dot trail** (no paper plane, no four squares, no droplet, zero `"Skydive"` wording).
- **Commits:**
  - `b6e1bbf` — `clients/core/src/theme.rs` (tokens, WCAG 2.1 checker, `clamp_draw_color`, `CompanionState`/`StateGlyph`, `Radius`/`Space`/`TypeScale`/`Shadow`/`Motion`), `clients/windows/src/win/theme.rs` (`SPI_GETHIGHCONTRAST` + live `GetSysColor`, `SPI_GETCLIENTAREAANIMATION`), `clients/windows/tests/theme_guard.rs` (confirmed failing on old `win/tray.rs:98-102` before Step 3, then passing).
  - `550820b` — `clients/windows/src/tray_art.rs` (supersampled pure-Rust renderer from `Palette` tokens + PNG/ICO/BMP encoders, zero new crates), `win/tray.rs` redrawn from tokens (`16×16`/`32×32`, `SM_CXSMICON`), [docs/windowsfall-tray-contact-sheet.png](file:///D:/wf/docs/windowsfall-tray-contact-sheet.png) (8 states × L/D/HC at `32×32` + `16×16`), [clients/windows/packaging/assets/windowsfall.ico](file:///D:/wf/clients/windows/packaging/assets/windowsfall.ico) (all 7 32-bit sizes: `16, 24, 32, 48, 64, 128, 256`), `banner.bmp` (`493×58`), `dialog.bmp` (`493×312`), `license.rtf` (MIT verbatim + credit), `WindowsFall.wxs` (`ARPPRODUCTICON` + Start menu shortcut; `<ui:WixUI>` noted for M13), `build-msi.ps1`, [docs/windowsfall-readme-banner.svg](file:///D:/wf/docs/windowsfall-readme-banner.svg), `clients/windows/README.md`.
  - `8b936ce` — 12 Theme Acceptance rows (`T1`–`T12`) added to `WINDOWSFALL_PLAN.md` §10 and `WINDOWSFALL_ACCEPTANCE.md` (real L/D/HC `--shot`/`--self-test` screenshots required before marking done).
- **Zero edits** to `app/`, `src/freefall/`, or `protocol/`. `SKYDIVE_HITS=0` across all new/edited files.

## Upstream Sync Decision (LOCKED: Option 1)
- **Chosen:** **Option 1** — keep base `7709dd5`, merge later (zero churn before M5–M6; all commits stay intact).
- **Mandatory checkpoints:** re-run the upstream sync review **before M7** and **before M13**.
- **Verified upstream `open` check:** `git diff 7709dd5 upstream/main -- clients/windows clients/core` contains **zero** Windows `open` / `ShellExecute` launcher (only Python `src/freefall/open_links.py` and macOS `app/Sources/FreefallCore/OpenTarget.swift`).

## Input-Device Check (Hook E2E follow-up)
- Active HID mouse devices: `HID\GXTP5100&COL01\5&52A7AED&0&0000` (Goodix precision **touchpad**) and `HID\VID_32C2&PID_0066&MI_01&COL01\7&2002D5A1&0&0000` (external **mouse**).
- Suspect remote/recording/mouse/macro processes: **none** running.
- **10 s raw hook probe with no hand contact:** **0** phantom/injected mouse events (only the 8 real `SendInput` Esc events from `285c719`, flagged `injected`, `flags=0x10`/`0x90`).
- **Resolved (`0fc7146`):** Single-pass partition diff committed (`e2e_windows.rs:361`) — asserts exactly 2 tagged Esc downs, every tagged event yields `Decision::Ignore`, no `Decision::KillAll` from tagged input alone, untagged real mouse motion may `Interrupt` without failing; separate untagged Esc-twice `KillAll` assertion kept. Re-ran **3/3 PASS** one per process (`0.41s`, `0.41s`, `0.41s`). `"E2E DONE, you may move"` printed to user.

## Safe `open` Launcher & Policy Hardening (COMPLETE — first P1 item)
- **Commits:**
  - `be1a9bd` — `clients/core/src/open.rs` (initial allowed schemes `https`/`http`/`mailto`/`ms-settings`, alias table, `KnownFolder`, `OpenSources`).
  - `685aefb` — `clients/windows/src/win/open.rs` (`HKCU`/`HKLM` `App Paths`, Start Menu `.lnk` bounded walk, `shell:AppsFolder` AUMID enumeration, `SHGetKnownFolderPath`, `ShellExecuteExW` with `SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI`, never `cmd.exe`/`PowerShell`/`runas`, `SW_SHOWNOACTIVATE` in Background mode, `ApplicationFrameHost` re-attribution via `probe::owner_of`, `3 s` total cap), `win/mod.rs`, `windowsfall open <name|url> --mode ...` CLI.
  - `fd68ae3` — `fix(core): uniformly gate terminals and validate open shortcut/App Paths targets`:
    - **Uniform terminal policy** (read-only check of `src/freefall/safety/gate.py`: `gate.py` lists `open` in `CHECK_VERBS` via risk model + keyword heuristic and hard-denies dangerous shell *text*, without banning `open "Terminal"` outright; because M10's confirmation pill does not exist yet, v1 uniformly refuses all 11 terminal/shell names/stems — `windows terminal`, `terminal`, `wt`, `windowsterminal`, `powershell`, `pwsh`, `cmd`, `command prompt`, `wsl`, `bash`, `ssh` — with `open_needs_confirm:` and removed `wt.exe` from `ALIASES`).
    - **Target validation (`validate_target_path`)** for user-writable Start Menu `.lnk` and `App Paths` entries: refuses any non-empty arguments, `..`, UNC paths, non-`.exe` targets, 10 refused target extensions (`.bat`, `.cmd`, `.ps1`, `.vbs`, `.js`, `.hta`, `.wsf`, `.msi`, `.scr`, `.com`; raw input adds `.exe`, `.lnk` = 12), any terminal/shell stem, and any path outside trusted install roots (`%ProgramFiles%`, `%ProgramFiles(x86)%`, `%SystemRoot%`, `%ProgramFiles%\WindowsApps`, `%LOCALAPPDATA%\Programs`, `%LOCALAPPDATA%\Microsoft\WindowsApps`). Malicious fake Start Menu tests (`Evil Cmd` `cmd.exe /c whoami`, `Evil Bat` `run.bat`, `Temp Dropper` `%TEMP%\dropper.exe`) all refused (`open_refused:` / `open_needs_confirm:`).
    - **Win11 packaged `Paint` root cause & fix:** `App Paths\mspaint.exe` points inside `C:\Program Files\WindowsApps\Microsoft.Paint_*\PaintApp\mspaint.exe`; `resolve_target` now prefers Store AUMID activation (`shell:AppsFolder\<AUMID>`) for `WindowsApps` entries.
    - **`Settings` / single-instance root cause & fix:** `wait_for_window_change` accepts (1) a new visible HWND, (2) a previously hidden/cloaked HWND becoming visible, or (3) a foreground switch to a matching window.
  - `0f5c274` — `fix(windows): resolve .lnk targets, handle packaged Paint/Settings, check mailto handler` (`clients/windows/Cargo.toml` added `Win32_Storage_FileSystem` on pinned `windows = "=0.62.2"` for `IShellLinkW::GetPath`, `win/open.rs`): resolves `.lnk` target + args via `IShellLinkW::GetPath`/`GetArguments` + `IPersistFile`, splits `App Paths` `REG_SZ` args, filters `visible_windows` to `visible && !iconic && !cloaked`, checks `mailto:` registration via `HKCU\...\UrlAssociations\mailto\UserChoice` (`ProgId`) and `HKCR\mailto\shell\open\command` (returning immediate `no_mail_handler: set a default mail app in Settings > Apps > Default apps` if absent — note: live `no_mail_handler` path not triggered on this PC because Win11 New Outlook `AppXbx2ce4vcxjdhff3d1ms66qqzk12zn827` is registered).
- **Real `Task Manager.lnk` catch:** `C:\ProgramData\Microsoft\Windows\Start Menu\Programs\System Tools\Task Manager.lnk` carries `Args='/7'`; our hardened validator refused it (`C-09 BLOCKED`, `open_refused: shortcut or App Paths entry carries arguments`).
- **Background `focus_moved` note:** In the earlier interactive run (`685aefb`), Notepad, Calculator, and File Explorer returned `focus_moved=Some(true)` even with `SW_SHOWNOACTIVATE` (those apps call `SetForegroundWindow` on startup, so they can pull focus away from typing elsewhere), while Edge, Chrome, and `https://` stayed `focus_moved=Some(false)`. In the follow-up `qa_windows.ps1` run on `0f5c274`, all launched apps reported `focus_moved=Some(false)` (Windows's foreground lock prevented background focus stealing in that run, though `SW_SHOWNOACTIVATE` cannot guarantee every app respects it).
- **Full verification gate on `0f5c274`:** `FMT_RC=0`, `CLIPPY_RC=0`, **`171/171`** workspace tests (`53` core + `6` `brain_e2e` + `17` `session_fake` + `3` `spec` + `27` linux + `62` windows [`2` ignored: `export_brand_assets`, `real_windows_open_matrix`] + `1` `brain_platform` + `2` `theme_guard`; `5` `e2e_windows` skipped without `FREEFALL_WINDOWS_E2E=1`), `DENY_RC=0` (`advisories ok, bans ok, licenses ok, sources ok`), `PROTO_RC=0` (`10 passed in 0.97s`).
- **Live `qa_windows.ps1 -LiveOpen -SkipTray` (closing only newly opened `hwnd`s):** `QA_SUMMARY: PASS=35 FAIL=0 BLOCKED=8` — Group C **`16 PASS / 0 FAIL / 1 BLOCKED`**: `C-01` Notepad `972 ms`, `C-02` Calculator `850 ms`, `C-03` File Explorer `507 ms`, `C-04` Downloads `445 ms`, `C-05` Paint `1188 ms`, `C-06` Settings `893 ms`, `C-07` PowerShell `27 ms` (`open_needs_confirm:`), `C-08` Windows Terminal `21 ms` (`open_needs_confirm:`), `C-09` Task Manager `BLOCKED` `879 ms` (`open_refused: shortcut or App Paths entry carries arguments`), `C-10` Edge `507 ms`, `C-11` Chrome `577 ms`, `C-12` Firefox `908 ms` (`open_not_found:`), `C-13` Word `810 ms` (`open_not_found:`), `C-14` Excel `791 ms` (`open_not_found:`), `C-15` `https://example.com` `722 ms`, `C-16` `mailto:qa-test@example.com` `1781 ms`, `C-17` `NoSuchAppXYZ123` `445 ms` (`open_not_found:`).
- Earlier negative checks (`685aefb`): `file:`, `javascript:`, `data:`, `\\server\share`, `script.bat`, `notepad --new-window`, `mailto:...?attachment=secret` refused (`rc=1`); `--mode dry-run` returns `ok via=dry-run`; `--mode guide` returns `bad_command: guide mode never acts`.

## Milestone 5 — Microphone, PTT audio path & local speech (IN PROGRESS — awaiting download & real-mic `"go"`)
- **Commits (zero new crates; 3 official `windows = "=0.62.2"` features: `Win32_Devices_FunctionDiscovery`, `Win32_Media_Audio`, `Win32_UI_Shell_PropertiesSystem`):**
  - `d0643fa` — `clients/core/src/audio.rs` (24 kHz mono PCM16 LE, 40 ms / 960-sample / 1,920-byte `PcmChunker`, pure-Rust `resample_mono_i16` + `f32`/`i16`/`i32` mono downmix, 64-chunk bounded `AudioQueue` drop-oldest, `rms_dbfs` + Swift-scale `normalized_level`, `AudioError` incl. `E_ACCESSDENIED` → `ms-settings:privacy-microphone`, `WavSource` fake mic, `validate_stt_spec`, `stt_stays_local`, `disclosure_summary`, `check_audio_consent`), `settings.rs` (`audio_device`, `stt`, `disclosure_providers`), `session.rs` (`send_audio` kind `2`, `end_audio` w/ rounded `pointer`), `brain.rs` (`append_audio_args`), `tests/session_fake.rs`.
  - `5ae8136` — replaced `is_multiple_of` with `% != 0` for MSRV `1.85.0`.
  - `c7838f2` — `clients/windows/src/win/audio.rs` (`list_input_devices`, `map_hresult` using official `windows` HRESULT constants so `theme_guard.rs` stays clean, lazy `WasapiCapture`: shared-mode `AUTOCONVERTPCM | SRC_DEFAULT_QUALITY | EVENTCALLBACK` w/ mix-format + pure-Rust fallback, `WaitForMultipleObjects` event loop, COM/thread teardown on stop/`Drop`, zero disk/log audio, `#[ignore]` 3 s real-mic test), `consent_cli.rs` (`windowsfall consent show|accept|revoke`), `audio_cli.rs` (`stream_audio_turn` + 50-cycle fake-device test), `win/brain.rs` (`--stt`, `--stt-language`, `FREEFALL_MODELS_DIR=%LOCALAPPDATA%\WindowsFall\models` child-env only), `lib.rs` (`windowsfall audio devices|send-wav`, lazy PTT open/close w/ consent gate in `tray`).
- **Protocol mismatch check (zero edits to `protocol/`):** `protocol/freefall-protocol.v1.json:123-127` defines `input.audio.end` as `Empty`, while `ClientSession.swift:382-385` sends `{"pointer": {"x": ..., "y": ...}}` and `session.py:504` reads `d.get("pointer")`. Neither `tests/test_protocol_spec.py` nor `clients/core/tests/spec.rs` forbids `pointer` on `input.audio.end`.
- **Verified on real Windows 11 (zero downloads, zero mic open, zero hooks):**
  - `cargo fmt --check`: `FMT_RC=0`; `clippy --workspace --all-targets -D warnings`: `CLIPPY_RC=0`.
  - `cargo test --locked` (`FREEFALL_PYTHON=D:\wf\.venv\Scripts\python.exe`): **`181/181` PASS** (`59` core + `6` `brain_e2e` + `18` `session_fake` + `3` `spec` + `27` linux + `65` windows [`3` ignored: `export_brand_assets`, `real_windows_open_matrix`, `real_mic_three_seconds_streams_frames_and_moves_meter`] + `1` `brain_platform` + `2` `theme_guard`).
  - `cargo deny check`: `advisories ok, bans ok, licenses ok, sources ok` (`DENY_RC=0`).
  - `pytest tests/test_protocol_spec.py`: **`10 passed in 0.82s`** (`PROTO_RC=0`).
  - Release build: `C:\ft\release\windowsfall.exe` = **`1,623,552`** bytes (prior to the 5-line `capture_once` update; rebuilt cleanly in `task-1494`).
  - `windowsfall.exe audio devices` (read-only): `* Microphone Array (Realtek(R) Audio)` (`DEVICES_RC=0`).
  - Consent CLI on temp `--settings`: unaccepted `audio send-wav` refused (`NO_CONSENT_RC=1`, `consent_required:`); `show`/`accept`/`revoke` clean.
  - Real Python brain WAV pipeline (`Microsoft David Desktop` SAPI `"scroll down"` → `WavSource` → `Client::send_audio` → `input.audio.end` w/ `--x 500 --y 400` → `--stt "fake:scroll down"`):
    `session=s_cff21ab34fe24841af549db08a8f8ce7 connect_ms=6.2 chunks=42 bytes=80366 peak_dbfs=-13.8 send_ms=1.0 end_to_end_ms=49.7`
    `result cmd_id=c_000000000001 ok=true observed=Some(Object {"planned": Array [String("mouse_move 500.5 400.5"), String("scroll 0 360")], "via": String("dry-run")}) err=None` (`PIPELINE_RC=0`).
- **Verified on real Windows 11 (M5 live results):**
  - `local-stt` installed (`onnxruntime 1.23.2`, `onnx_asr 0.13.0`, `numpy 2.5.5`); `whisper:small` downloaded (`ready`, 5 files, `250,150,420` B, SHA-256 verified) under `%LOCALAPPDATA%\WindowsFall\models`.
  - Offline English SAPI → `whisper:small` pipeline: `'scroll down'`→`'Scroll down.'` (`6181.7 ms` cold), `'next tab'`→`'Next tab.'` (`1803.2 ms`), `'open notepad and type hello'`→`'Open Notepad and type "Hello".'` (`2102.8 ms`); full WS pipeline `end_to_end_ms=5583.0` planned `mouse_move 500.5 400.5` + `scroll 0 360`.
  - `real_mic_three_seconds_streams_frames_and_moves_meter`: **PASS** (`72` chunks, `138,240` B, `-97.9..-33.6 dBFS`, `dropped=0`).
  - `real_mic_fifty_cycles_no_leak` (`10→30→60`): **PASS** (`handles 175→178→178`, `priv_bytes 2,015,232→2,105,344→2,105,344`, `threads 6→6→6` — **0 delta** from cycle 30→60).
  - `windowsfall.exe tray` idle DLL check: **PASS** (`MIC_OR_CAPTURE_DLLS=NONE`, `AFTER_STOP_STRAY_BRAIN=0`).
  - Telugu 7 s mic check: inconclusive (`max_db=-59.3` dBFS near silence; forced `te` hallucinated loop `15.1 s`, `auto` → `<|nocaptions|>` `15.3 s`).
- **Pending (paused for EXE-first priority):**
  - Telugu 7 s retry (after raising mic input volume in Windows Sound settings).
  - 5-minute idle + 20-PTT-cycle measurement.
  - M6 (spoken replies), M7 (companion overlay — sync review first), M8 (draw overlay).

## Item A — Portable GUI EXE, Clean Bundle & Distribution Plan (COMPLETE & VERIFIED)
- **Commits:**
  - `b0e6043` — split `windowsfall.exe` (PE subsystem `2` GUI, no console window, no-args = tray, `1,628,672` B, `username_leak=False`) + `windowsfall-cli.exe` (PE subsystem `3` console, `1,628,672` B), added `clients/windows/packaging/build-portable.ps1`, verified `C:\wftest\WindowsFall\` standalone run (`MainHWND=0`, bundled `C:\wftest\WindowsFall\brain\python\python.exe`, `SECOND_LAUNCH_EXIT=1`, CLI dry-run `5/5 ok=true`, `0` stray processes on stop).
  - `55f9ef7` — startup error logging to `%LOCALAPPDATA%\WindowsFall\brain.log` + modal `MessageBoxW` in GUI mode (`C:\wftest-nobrain` `NOBRAIN_POPUP=True EXIT=1`, unit test `missing_python_logs_redacted_error_to_file`).
  - `365811d` — generated `THIRD-PARTY-NOTICES.txt` (CPython + 47 bundled `.dist-info` packages) inside `dist\WindowsFall\` and zip.
  - `1ffac83` — aligned `docs/WINDOWSFALL_DISTRIBUTION_PLAN.md` MSI filename (`WindowsFall-windows-x64.msi`) and marked `"not verified by me"` for SignPath unofficial fork & Microsoft India individual sign-up.
  - `45a0ca9` — scanned whole `dist\WindowsFall\` bundle for `$env:USERNAME`, `$HOME`, `$env:USERPROFILE`, repo/cargo/base-python paths (`10,401 files scanned, 0 hits`), `DENY_RC=0`, `PROTO_RC=0` (`10 passed in 1.60s`), `dist\WindowsFall-portable-x64.zip` = `106,410,996` B, SHA-256 `F571CC35AAF5E27B375E52E141DEEFBFDEC85F18E0CD46F79830ECBE894B499F`. *(Note: in `task-1724`, `single_instance_rejects_second_holder_and_releases_on_drop` returned 1 fail strictly because user's live `windowsfall` PID `34776`/`47548` held `Local\WindowsFall.SingleInstance`; all other `65/66` `windowsfall` tests passed.)*
- **Model catalog & local Ollama check (verified on this PC):**
  - `app/` uses the 8-provider table in `BrainLaunch.swift` (`OpenRouter`, `OpenAI`, `Anthropic`, `Gemini`, `DeepSeek`, `Local`, `ChatGPT plan`, `Demo`), plus `freefall models --provider openrouter|vercel --vision --tools --json` (read-only public catalog, no key sent) + loopback Ollama check (`127.0.0.1:11434/api/tags`).
  - **Ollama on this PC right now:** `ollama.exe` not found at `PATH` or `%LOCALAPPDATA%\Programs\Ollama\ollama.exe`, and `http://127.0.0.1:11434/api/tags` timed out (no Ollama server running). One `qwen3:4b` manifest exists on disk (text-only, not vision); **no vision Ollama model is installed or benchmarked on this PC**.

## Item B — M9-mini Native Cobalt UI Window (Built & Gated; Awaiting Live `C:\wftest` Check)
- **Commits:**
  - `45db62a` — tray `Open WindowsFall` menu + left-click/dbl-click activation (`win::tray::start_with_open`) and isolated `SingleInstance::acquire_named` for tests (`single_instance_rejects_second_holder_and_releases_on_drop` passes even when desktop app is active).
  - `55b6dae` — OS-neutral UI state & validation in `clients/core/src/ui.rs` (`MODE_PRACTICE_LABEL`, `MODE_BACKGROUND_LABEL`, `DRIVE_DISABLED_NOTE`, `CREDIT_FOOTER`, `GEMINI_KEY_HELP`, `low_mic_warning(-55.0)`, `StatusCardState`, `validate_ui_run`, `classify_key_test_output`, `parse_ollama_tags_json`, `parse_catalog_models_json`).
  - `10c401d` — `win::theme::colorref`, `win::probe::list_selectable_apps` (excludes self + elevated/protected processes), `win::brain::{test_provider_key, fetch_catalog_models, query_ollama_models}`.
  - `c121897` — native Win32 Cobalt UI window (`clients/windows/src/win/window.rs`, zero colour literals verified by `theme_guard.rs`), wired to `win::monitor::Monitor::clear_stop`, `TrayHandle::start_with_open`, `BrainSupervisor`, Credential Manager Save/Delete/Test, catalog/Ollama refresh, Consent Accept/Revoke, Practice/Background Target App picker, single-line Enter-to-send Command box, Status Card, Stop/Quit, `[X]`-hides-to-tray.
- **Live Gemini & voice diagnosis (2026-12-16, no secret printed):**
  - Stored Credential Manager key (`WindowsFall/GEMINI_API_KEY`, 53 B) verified **working** with bundled Python: `doctor --ping --ping-spec gemini:gemini-3.1-flash-lite` → `ok first token 995 ms, reply 'ok'`; full-screen dry-run `"describe what is on screen right now"` → `CLI_RC=0`, `say: The screen shows the Google AI Studio API Keys page...`; `"open notepad and type hello"` → `CLI_RC=0`, `7/7 ok=true`; `GeminiTranscription('gemini:gemini-3.1-flash-lite')` on 24 kHz SAPI PCM → `'Open Notepad and type hello.'`.
  - Why voice commands previously did not respond: (1) old build (`PID 36368`) still drained/discarded mic chunks while `Ctrl+Space` was held (`Item C` was not wired yet); (2) empty `settings.stt` defaulted to OpenAI STT (`MissingSTTKey`) instead of reusing Gemini (`gemini:<model>`) or local `whisper:small`.
- **Live PTT Voice Fix (`ff5d74f`, `f8bb1ac`):**
  - `ff5d74f` (`clients/core`): `ui::resolve_effective_stt` (explicit STT → `whisper-local` → `gemini:<model>` → `whisper:small` when installed), `runner::run_audio_with_output`, and immediate surfacing of `audio`/`audio_empty`/`audio_busy` errors in `wait_for_task`.
  - `f8bb1ac` (`clients/windows`): `BoundedAudioBuffer` (`audio_cli.rs`, zeroed on drop), `probe::cursor_pos`, `UiCommand::ModeChanged`, and live `Ctrl+Space` voice turn capture → screen capture → `run_audio_with_output` → Status Card (`Listening...` → `Understanding...` → `Finished` + `low_mic_warning(-55.0)`).
- **Updated portable bundle (`C:\wftest\WindowsFall\`):** `106,655,322` B zip, SHA-256 `583960729B748B4F788BCF7A84BD1E3D4CC9F2E36E5DBEFCB3F3B028CB0CCC8B`, leak scan `10,401` files = `0` hits (`D:\wf\dist\WindowsFall` was locked by running `PID 36368`).
- **Next step:** Ask user to Quit `PID 36368`, test `C:\wftest\WindowsFall\windowsfall.exe` (both typed and `Ctrl+Space` voice commands), refresh `D:\wf\dist\WindowsFall\` once unlocked, write `docs/WINDOWSFALL_FIRST_RUN_TE.md`, then pause for **Early M13 MSI (sync review first)**.
- **Mandatory sync checkpoints preserved:** Re-run upstream `v0.2.0+` sync review **before Early M13** and **before M7**. Do **not** start M6 or M13 yet.
