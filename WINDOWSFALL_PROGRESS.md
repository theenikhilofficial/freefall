# WindowsFall Progress Handoff

> Read this file first before continuing work. Update it at the end of every task.

- **Last updated:** 2026-12-16
- **Repo root:** `D:\wf` (fork `https://github.com/theenikhilofficial/freefall.git`, upstream `https://github.com/walidboulanouar/freefall.git`)
- **Active branch:** `windowsfall` (branched from `main` at `7709dd5`, tracking `origin/windowsfall`, re-authored to `237396861+theenikhilofficial@users.noreply.github.com`)
- **Current milestone:** **M3 (Brain process manager + tray icon) COMPLETE & VERIFIED** → ready for **M4 (Push-to-talk hotkey + Esc-twice integration)** on user `"next"`.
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
  - Re-authored all 13 commits after upstream `7709dd5`; `git diff backup-before-reauthor HEAD` was empty; pushed to `origin/windowsfall` (`0d8d2c7`, never `upstream`).
  - Removed the personal email note from `WINDOWSFALL_PROGRESS.md` in `a80239c` (pushed); `git grep -n -i "gmail"` now shows only upstream Gmail-app hits in `src/freefall/safety/gate.py` and `tests/test_app_notes.py`.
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

## Optional phase (gated — NOT started)
- **Gate:** Do **not** start until all 10 scenarios in `WINDOWSFALL_ACCEPTANCE.md` are marked **PASS** **and** the user explicitly says `"start optional phase"`.
- **Scope (WindowsFall-only extra, not macOS parity):**
  - Client-side double finger-snap (or clap) DSP transient detector in the mic stream (no model, no network); off by default, opt-in in Settings and onboarding, mic indicator always visible while listening.
  - Triggers only a push-to-talk style listening turn (and optionally one user-chosen allowed instant command such as `"open <app>"`); never bypasses the safety gate, mode, or confirmations, and never acts on model output by itself.
  - Limits: tunable sensitivity, cooldown, max triggers per minute, no audio stored, idle CPU <= 1% (measured), plus a self-test playing recorded snaps and background noise (music, typing, speech) to report real false-trigger rate.
  - Do not change `protocol/`. Do not build camera, hand-gesture, head-marking, or game-playing features; write a short RFC in `docs/` covering camera frames, consent, privacy, and model cost, then stop.

## Next step
Wait for user `"next"` to start **Milestone 4 (Push-to-talk hotkey + single-Esc / `PointerTolerance`)**:
- Hold-to-talk press + release inside `WH_KEYBOARD_LL` (since `RegisterHotKey` emits no key-up), configurable (default `Ctrl+Space`), IME and `HKCU\Keyboard Layout\Toggle` conflict checks.
- Single-Esc callback + `PointerTolerance` (`sensitive`/`standard`/`assistive`, 48 px minTravel) in `clients/core/src/safety.rs`.
- Optional before M4: run live desktop Esc-twice test while brain is suspended once user keeps mouse still, and delete local `backup-before-reauthor` when satisfied.
